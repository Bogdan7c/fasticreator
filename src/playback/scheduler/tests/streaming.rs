//! S15 functional routing: source session -> deadlines/seek -> recording consumer.
//! Recording не подменяет GPU submit, который проверяют последующие этапы.
mod faults;
mod seek_edges;
use super::*;
use crate::{
    media::FrameOrigin,
    playback::{
        adapter::lifecycle::FrameReturn,
        clock::PresentationDeadline,
        streaming::*,
        time::{FrameCoverage, ProjectTime},
    },
};
impl PresentationPayload for u64 {
    fn origin(&self) -> FrameOrigin {
        FrameOrigin::Simulated
    }
}
#[derive(Default)]
struct Recording {
    frames: Vec<(FrameMetadata, u64)>,
}
impl PresentationConsumer<u64> for Recording {
    fn present(&mut self, frame: &PresentedFrame<u64>) {
        self.frames.push((frame.metadata, frame.payload));
    }
}
type Playback = StreamingPlayback<Factories, TimeSource>;
struct Producer {
    source: SourceIdentity,
    epoch: SeekEpoch,
    sequence: IdentitySequence<FrameSequence>,
    control: Rc<RefCell<Control>>,
}
impl Producer {
    fn frame(&mut self, value: u64, start: f64, end: f64) {
        self.frame_ticks(value, secs(start), secs(end));
    }
    fn frame_ticks(&mut self, value: u64, start: Time, end: Time) {
        let mut control = self.control.borrow_mut();
        control.track_frame_leases = true;
        control.leases += 1;
        control.events.push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source: self.source,
                seek: self.epoch,
            },
            body: EventBody::Frame(StreamFrame {
                sequence: self.sequence.issue().unwrap(),
                timestamp: FrameTimestamp::Known(SourceTime::new(start)),
                coverage: Some(
                    FrameCoverage::new(SourceTime::new(start), SourceTime::new(end)).unwrap(),
                ),
                payload: value,
            }),
        }));
    }
    fn latest_seek(&mut self) -> crate::playback::seek::SeekTarget {
        let target = self
            .control
            .borrow()
            .commands
            .iter()
            .rev()
            .find_map(|c| match c.command {
                PlaybackCommand::Seek { target, .. } => Some(target),
                _ => None,
            })
            .expect("exact seek command");
        self.epoch = SeekEpoch::Seek(target.key);
        target
    }
    fn ack(&self) {
        let mut c = self.control.borrow_mut();
        let command = c
            .commands
            .iter()
            .rev()
            .find(|command| {
                matches!(
                    command.command,
                    PlaybackCommand::Transport {
                        action: ExactMediaTransportAction::SetPlaybackIntent {
                            intent: PlaybackIntent::StartPlaying
                        },
                        ..
                    }
                )
            })
            .expect("Play command")
            .id;
        c.events.push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source: self.source,
                seek: self.epoch,
            },
            body: EventBody::Ack {
                command,
                outcome: CommandOutcome::Transport(
                    player_core::ExactMediaTransportOutcome::Applied {
                        media_instance_id: self.source.media,
                    },
                ),
            },
        }));
    }
}
fn running() -> (Playback, TimeSource, Producer, FakeAudioOutput, Recording) {
    let (project, first, _) = project();
    let (mut scheduler, time, controls, mut audio) = setup(&project, 2);
    drive(&mut scheduler, &mut audio);
    let source = scheduler.schedule().unwrap().visual[0].source.unwrap();
    let control = controls.borrow()[&first].clone();
    control.borrow_mut().paused = true; // Producer отвечает только на команды теста.
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    root.play(&mut audio).unwrap();
    let mut recording = Recording::default();
    root.turn(&mut audio, &mut recording).unwrap();
    (
        root,
        time,
        Producer {
            source,
            epoch: SeekEpoch::Initial,
            sequence: IdentitySequence::default(),
            control,
        },
        audio,
        recording,
    )
}
fn clean(events: &[PresentationEvent<u64>]) {
    assert!(
        !events.iter().any(|event| matches!(
            event,
            PresentationEvent::Error(_)
                | PresentationEvent::Returned {
                    outcome: FrameReturn::Returned(Err(_)) | FrameReturn::UnknownOwner(_),
                    ..
                }
        )),
        "all release routes must remain valid"
    );
}
#[test]
fn several_distinct_frames_after_play_ack_reach_same_session_consumer() {
    let (mut root, time, mut producer, mut audio, mut recording) = running();
    producer.ack();
    for (ms, value) in [(0, 11), (50, 22), (100, 33)] {
        time.0.store(ms, Ordering::Relaxed);
        producer.frame(value, 3. + ms as f64 / 1000., 3.1 + ms as f64 / 1000.);
        clean(&root.turn(&mut audio, &mut recording).unwrap().presentation);
    }
    assert_eq!(
        recording.frames.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [11, 22, 33]
    );
    assert!(
        recording.frames.iter().all(
            |(m, _)| m.identity.source == producer.source && m.origin == FrameOrigin::Simulated
        )
    );
    assert_eq!(producer.control.borrow().discarded, [11, 22]);
    clean(&root.clear());
    assert_eq!(producer.control.borrow().leases, 0);
}
#[test]
fn slow_producer_survives_many_ui_turns_without_per_tick_seek() {
    let (mut root, time, mut producer, mut audio, mut recording) = running();
    for ms in 0..80 {
        time.0.store(ms, Ordering::Relaxed);
        root.turn(&mut audio, &mut recording).unwrap();
    }
    producer.frame(7, 3.06, 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(recording.frames[0].1, 7);
    assert!(
        !producer
            .control
            .borrow()
            .commands
            .iter()
            .any(|c| matches!(c.command, PlaybackCommand::Seek { .. }))
    );
}
#[test]
fn future_frame_waits_for_clock_deadline_and_later_future_does_not_starve_it() {
    let (mut root, time, mut producer, mut audio, mut recording) = running();
    producer.frame(1, 3.1, 3.2);
    producer.frame(2, 3.2, 3.3);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(recording.frames.is_empty());
    assert_eq!(
        turn.deadline,
        Some(PresentationDeadline::After(Duration::from_millis(100)))
    );
    assert_eq!(producer.control.borrow().discarded, [2]);
    time.0.store(100, Ordering::Relaxed);
    root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(recording.frames[0].1, 1);
}
#[test]
fn expired_coverage_is_dropped_at_half_open_end_then_current_frame_renders() {
    let (mut root, time, mut producer, mut audio, mut recording) = running();
    time.0.store(100, Ordering::Relaxed);
    producer.frame(1, 3., 3.1);
    producer.frame(2, 3.1, 3.2);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(turn.presentation.iter().any(|e| matches!(
        e,
        PresentationEvent::Dropped {
            reason: DropReason::Late,
            ..
        }
    )));
    assert_eq!(recording.frames.len(), 1);
    assert_eq!(recording.frames[0].1, 2);
}
#[test]
fn paused_seek_full_blocks_old_surface_update_and_latest_target_retries() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    root.pause(&mut audio).unwrap();
    producer.control.borrow_mut().seek_full = true;
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    root.seek(ProjectTime::new(secs(0.4)), &mut audio).unwrap();
    producer
        .control
        .borrow_mut()
        .events
        .push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source: producer.source,
                seek: producer.epoch,
            },
            body: EventBody::SeekRefused(crate::playback::seek::SeekRefusal::Cancelled),
        })); // Old admitted epoch не отменяет latest intent, который пока Full.
    producer.frame(9, 3.4, 3.5); // Old admitted stream covers new time, still stale.
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::PendingSeek(_)));
    assert_eq!(turn.retained[0].actual_source, SourceTime::new(secs(3.)));
    assert_eq!(recording.frames.len(), 1);
    let commands = producer.control.borrow().commands.len();
    for _ in 0..20 {
        root.turn(&mut audio, &mut recording).unwrap();
    }
    assert_eq!(producer.control.borrow().commands.len(), commands);
    producer.control.borrow_mut().seek_full = false;
    root.notify_capacity_available();
    for _ in 0..4 {
        root.turn(&mut audio, &mut recording).unwrap();
    }
    assert_eq!(producer.latest_seek().project, ProjectTime::new(secs(0.4)));
    producer.frame(2, 3.4, 3.5);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Retained(_)));
    assert_eq!(recording.frames.last().unwrap().1, 2);
    assert_eq!(producer.control.borrow().discarded, [9, 1]);
}
#[test]
fn fractional_paused_seek_preserves_actual_pts_trim_speed_and_project_position() {
    let frame_ticks = crate::model::time::TICKS_PER_SECOND * 1001 / 30000;
    let mut project = Project::new(ProjectSettings::default());
    let media = project
        .add_source(MediaSourceSpec::new(
            "fractional",
            MediaStreams {
                video: true,
                audio: false,
            },
            secs(40.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "video");
    let clip = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "trim",
                media,
                MediaKind::Video,
                interval(2., 5.),
                Time::from_ticks(100 * frame_ticks),
                Speed::from_multiplier(1.5).unwrap(),
            ),
        )
        .unwrap();
    let (mut scheduler, _, controls, mut audio) = setup(&project, 2);
    scheduler
        .seek_position(ProjectTime::new(secs(2.)), &mut audio)
        .unwrap();
    drive(&mut scheduler, &mut audio);
    let source = scheduler.schedule().unwrap().visual[0].source.unwrap();
    let control = controls.borrow()[&clip].clone();
    control.borrow_mut().paused = true;
    let mut producer = Producer {
        source,
        epoch: SeekEpoch::Initial,
        sequence: IdentitySequence::default(),
        control,
    };
    let mapping =
        PlaybackPlan::snapshot(&project).unwrap().visual().tracks()[0].clips()[0].time_mapping();
    let actual = SourceTime::new(Time::from_ticks(107 * frame_ticks));
    let requested = mapping
        .project_at(SourceTime::new(Time::from_ticks(
            107 * frame_ticks + frame_ticks / 2,
        )))
        .unwrap();
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    let mut recording = Recording::default();
    root.seek(requested, &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    producer.frame_ticks(42, actual.time(), Time::from_ticks(108 * frame_ticks));
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(turn.clock.position, requested);
    assert_eq!(recording.frames[0].0.actual_source, actual);
    assert_eq!(
        recording.frames[0].0.shown_project,
        mapping.project_at(actual).unwrap()
    );
    assert_ne!(recording.frames[0].0.shown_project, requested);
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Retained(_)));
}
#[test]
fn disconnect_ends_seek_and_release_error_is_visible_without_second_return() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    producer.control.borrow_mut().seek_disconnected = true;
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.3)), &mut audio).unwrap();
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Failed));
    producer.control.borrow_mut().discard_failure = true;
    let events = root.clear();
    assert!(matches!(
        &events[0],
        PresentationEvent::Returned {
            outcome: FrameReturn::Returned(Err(_)),
            ..
        }
    ));
    assert!(root.clear().is_empty());
    assert_eq!(producer.control.borrow().discarded, [1]);
}
#[test]
fn seek_refusal_is_terminal_but_stale_refusal_does_not_cancel_new_seek() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    let old = producer.epoch;
    root.seek(ProjectTime::new(secs(0.4)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    for epoch in [old, producer.epoch] {
        producer
            .control
            .borrow_mut()
            .events
            .push_back(PollEvent::Event(PlaybackEvent {
                identity: StreamIdentity {
                    source: producer.source,
                    seek: epoch,
                },
                body: EventBody::SeekRefused(crate::playback::seek::SeekRefusal::EndOfStream),
            }));
        let turn = root.turn(&mut audio, &mut recording).unwrap();
        assert!(if epoch == old {
            matches!(turn.surfaces[0].1, SurfaceState::PendingSeek(_))
        } else {
            matches!(turn.surfaces[0].1, SurfaceState::Failed)
        });
    }
}
#[test]
fn unknown_pts_does_not_complete_seek_and_no_frame_is_distinct_from_pending() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    assert!(matches!(
        root.turn(&mut audio, &mut recording).unwrap().surfaces[0].1,
        SurfaceState::NoFrame
    ));
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    producer.frame(1, 3.2, 3.3);
    if let PollEvent::Event(PlaybackEvent {
        body: EventBody::Frame(frame),
        ..
    }) = producer.control.borrow_mut().events.back_mut().unwrap()
    {
        frame.timestamp = FrameTimestamp::Unknown;
    }
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::PendingSeek(_)));
    assert!(recording.frames.is_empty());
    assert_eq!(producer.control.borrow().discarded, [1]);
}
#[test]
fn invalid_seek_does_not_modify_last_frame_or_shared_position() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    assert!(root.seek(ProjectTime::new(secs(-1.)), &mut audio).is_err());
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(turn.clock.position, ProjectTime::new(Time::ZERO));
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Retained(_)));
    assert!(producer.control.borrow().discarded.is_empty());
}
#[test]
fn last_frame_survives_project_eof_then_clear_returns_to_retiring_owner_once() {
    let (mut root, time, mut producer, mut audio, mut recording) = running();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    producer.frame(2, 3.8, 3.9);
    root.turn(&mut audio, &mut recording).unwrap();
    time.0.store(3000, Ordering::Relaxed);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    clean(&turn.presentation);
    assert!(turn.gap);
    assert_eq!(turn.clock.state, ClockState::Ended);
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Retained(_)));
    assert_eq!(producer.control.borrow().discarded, [2]);
    clean(&root.retire());
    for _ in 0..30 {
        clean(&root.turn(&mut audio, &mut recording).unwrap().presentation);
    }
    assert!(root.is_drained());
    assert_eq!(producer.control.borrow().discarded, [2, 1]);
}
#[test]
fn absent_resource_empty_plan_and_unknown_return_preserve_payload() {
    let (mut scheduler, _, _, mut audio) = setup(&Project::new(ProjectSettings::default()), 2);
    let (_, _, producer, _, _) = running();
    assert!(matches!(
        scheduler.return_frame(producer.source, 99),
        FrameReturn::UnknownOwner(99)
    ));
    let mut root = Playback::new(scheduler, NonZeroUsize::new(1).unwrap());
    let turn = root.turn(&mut audio, &mut Recording::default()).unwrap();
    assert!(turn.gap && turn.surfaces.is_empty());
    clean(&root.retire());
    root.turn(&mut audio, &mut Recording::default()).unwrap();
    assert!(root.is_drained());
}

#[test]
fn two_sources_freeze_on_audio_underrun_and_resume_without_wall_time_jump() {
    let (project, first, second) = project();
    let (mut scheduler, time, controls, mut audio) = setup(&project, 3);
    let format = audio.consumption().unwrap().format;
    let epoch = scheduler.clock.lock().unwrap().use_audio(format).unwrap();
    audio.start_epoch(epoch, format).unwrap();
    scheduler.play(&mut audio).unwrap();
    audio.consume_output(52800).unwrap(); // project 1.1s, оба visual активны.
    drive(&mut scheduler, &mut audio);
    let sources: Vec<_> = scheduler
        .schedule()
        .unwrap()
        .visual
        .iter()
        .map(|c| c.source.unwrap())
        .collect();
    let mut producers: Vec<_> = sources
        .into_iter()
        .map(|source| {
            let control = controls.borrow()[&source.clip].clone();
            control.borrow_mut().paused = true;
            Producer {
                source,
                epoch: SeekEpoch::Initial,
                sequence: IdentitySequence::default(),
                control,
            }
        })
        .collect();
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    let mut recording = Recording::default();
    producers[0].frame(11, 4.1, 4.2);
    producers[1].frame(22, 10.2, 10.4);
    root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(recording.frames.len(), 2);
    producers[0].frame(33, 4.2, 4.3);
    producers[1].frame(44, 10.4, 10.6);
    audio.underrun().unwrap();
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(turn.clock.state, ClockState::Buffering);
    assert_eq!(turn.deadline, Some(PresentationDeadline::Frozen));
    time.0.store(99999999, Ordering::Relaxed);
    audio.consume_output(48000).unwrap();
    for _ in 0..40 {
        let turn = root.turn(&mut audio, &mut recording).unwrap();
        assert_eq!(turn.clock.position, ProjectTime::new(secs(1.1)));
    }
    assert_eq!(recording.frames.len(), 2);
    assert!(controls.borrow()[&first].borrow().notifications >= 2);
    assert!(controls.borrow()[&second].borrow().notifications >= 2);
    audio.resume().unwrap();
    audio.consume_output(4800).unwrap();
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(turn.clock.position, ProjectTime::new(secs(1.2)));
    assert_eq!(
        recording.frames.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [11, 22, 33, 44]
    );
    assert!(producers.iter().all(|p| {
        !p.control
            .borrow()
            .commands
            .iter()
            .any(|c| matches!(c.command, PlaybackCommand::Seek { .. }))
    }));
    clean(&root.clear());
}

#[test]
fn gap_retains_last_but_reentry_requires_new_session_frames() {
    let (mut project, first, second) = project();
    project.delete_clip(second).unwrap();
    let track = project.tracks()[0].id();
    let source = project.media_sources()[0].id();
    project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "after gap",
                source,
                MediaKind::Video,
                interval(3., 4.),
                secs(10.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut scheduler, time, controls, mut audio) = setup(&project, 2);
    scheduler.play(&mut audio).unwrap();
    drive(&mut scheduler, &mut audio);
    let old_source = scheduler.schedule().unwrap().visual[0].source.unwrap();
    let old_control = controls.borrow()[&first].clone();
    old_control.borrow_mut().paused = true;
    let mut producer = Producer {
        source: old_source,
        epoch: SeekEpoch::Initial,
        sequence: IdentitySequence::default(),
        control: old_control.clone(),
    };
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    let mut recording = Recording::default();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    time.0.store(2100, Ordering::Relaxed);
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(turn.gap && matches!(turn.surfaces[0].1, SurfaceState::Retained(_)));
    producer.frame(99, 3., 3.1); // Late retiring payload: original owner, never consumer.
    for _ in 0..8 {
        clean(&root.turn(&mut audio, &mut recording).unwrap().presentation);
    }
    assert!(old_control.borrow().discarded.contains(&99));
    root.seek(ProjectTime::new(Time::ZERO), &mut audio).unwrap();
    for _ in 0..16 {
        root.turn(&mut audio, &mut recording).unwrap();
    }
    let new_control = controls.borrow()[&first].clone();
    assert!(!Rc::ptr_eq(&old_control, &new_control));
    new_control.borrow_mut().paused = true;
    // Источник новой session берём из accepted command; старый last остаётся до нового frame.
    let new_source = new_control
        .borrow()
        .commands
        .iter()
        .find_map(|c| match c.command {
            PlaybackCommand::Transport { source, .. } | PlaybackCommand::Seek { source, .. } => {
                Some(source)
            }
            _ => None,
        })
        .unwrap();
    assert_ne!(new_source.session, old_source.session);
    let mut fresh = Producer {
        source: new_source,
        epoch: SeekEpoch::Initial,
        sequence: IdentitySequence::default(),
        control: new_control,
    };
    fresh.latest_seek();
    fresh.frame(2, 3., 3.1);
    clean(&root.turn(&mut audio, &mut recording).unwrap().presentation);
    assert_eq!(
        recording.frames.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(old_control.borrow().discarded.contains(&1));
}

#[test]
fn bounded_poll_turn_keeps_work_and_payload_accounting_limited() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    for value in 0..9 {
        producer.frame(value, 3., 3.1);
    }
    root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(recording.frames.len(), 4);
    assert_eq!(producer.control.borrow().events.len(), 5);
    assert_eq!(producer.control.borrow().discarded, [0, 1, 2]);
    root.turn(&mut audio, &mut recording).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    clean(&root.clear());
    assert_eq!(producer.control.borrow().leases, 0);
    assert_eq!(
        producer.control.borrow().discarded,
        (0..9).collect::<Vec<_>>()
    );
}

#[test]
fn factory_failure_removes_waiting_seek_without_touching_document() {
    let (project, _, _) = project();
    let before = project.clone();
    let (mut scheduler, _, _, mut audio) = setup(&project, 2);
    scheduler.factories.fail = Some(InstallError::AbsentResource);
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    let turn = root.turn(&mut audio, &mut Recording::default()).unwrap();
    assert!(matches!(turn.surfaces[0].1, SurfaceState::Failed));
    assert!(turn.presentation.iter().any(|e| matches!(
        e,
        PresentationEvent::SeekFailed {
            reason: crate::playback::seek::SeekRefusal::SourceUnavailable,
            ..
        }
    )));
    assert_eq!(project, before);
}
