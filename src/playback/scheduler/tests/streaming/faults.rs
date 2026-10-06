//! Ошибки границ и race deadline: payload/seek не исчезают при неуспешном turn.
use super::*;
use crate::playback::audio::*;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    Epoch,
    Transport,
}
struct FaultyAudio {
    inner: FakeAudioOutput,
    fault: Option<Fault>,
}
impl CommonAudioOutput for FaultyAudio {
    fn start_epoch(&mut self, epoch: AudioEpoch, format: AudioFormat) -> Result<(), AudioError> {
        if self.fault == Some(Fault::Epoch) {
            return Err(AudioError::DeviceFailure);
        }
        self.inner.start_epoch(epoch, format)
    }
    fn set_transport(&mut self, transport: OutputTransport) -> Result<(), AudioError> {
        if self.fault == Some(Fault::Transport) {
            return Err(AudioError::DeviceFailure);
        }
        self.inner.set_transport(transport)
    }
    fn set_monitor(&mut self, monitor: Monitor) -> Result<(), AudioError> {
        self.inner.set_monitor(monitor)
    }
    fn consumption(&self) -> Result<ConsumptionReport, AudioError> {
        self.inner.consumption()
    }
}
impl SourceAudioInputs for FaultyAudio {
    fn open_input(&mut self) -> Result<InputPort, AudioError> {
        self.inner.open_input()
    }
    fn submit_source_frames(
        &mut self,
        port: InputPort,
        frames: SourceFrames,
    ) -> Result<(), AudioError> {
        self.inner.submit_source_frames(port, frames)
    }
    fn close_input(&mut self, port: InputPort) -> Result<(), AudioError> {
        self.inner.close_input(port)
    }
}
#[test]
fn committed_audio_seek_survives_epoch_and_transport_reset_failures_to_consumer() {
    for fault in [Fault::Epoch, Fault::Transport] {
        let (project, first, _) = project();
        let (mut scheduler, time, controls, mut audio) = setup(&project, 2);
        let clock = scheduler.clock.clone();
        let format = audio.consumption().unwrap().format;
        let epoch = clock.lock().unwrap().use_audio(format).unwrap();
        audio.start_epoch(epoch, format).unwrap();
        scheduler.play(&mut audio).unwrap();
        drive(&mut scheduler, &mut audio);
        controls.borrow()[&first].borrow_mut().paused = true;
        let mut audio = FaultyAudio {
            inner: audio,
            fault: Some(fault),
        };
        let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
        let mut recording = Recording::default();
        let target = ProjectTime::new(secs(0.4));
        assert_eq!(root.seek(target, &mut audio).unwrap().position, target);
        assert!(matches!(
            root.turn(&mut audio, &mut recording),
            Err(StreamingError::Scheduler(SchedulerError::Clock(
                ClockError::Audio(AudioError::DeviceFailure)
            )))
        ));
        time.0.store(999999, Ordering::Relaxed);
        assert_eq!(clock.lock().unwrap().snapshot().unwrap().position, target);
        assert_eq!(
            clock.lock().unwrap().snapshot().unwrap().state,
            ClockState::Buffering
        );
        audio.fault = None;
        for _ in 0..20 {
            root.turn(&mut audio, &mut recording).unwrap();
        }
        assert_eq!(clock.lock().unwrap().snapshot().unwrap().position, target);
        assert_eq!(
            clock.lock().unwrap().snapshot().unwrap().state,
            ClockState::Playing
        );
        let control = controls.borrow()[&first].clone();
        control.borrow_mut().paused = true;
        let source = control
            .borrow()
            .commands
            .iter()
            .find_map(|c| match c.command {
                PlaybackCommand::Seek { source, .. } => Some(source),
                _ => None,
            })
            .unwrap();
        let mut producer = Producer {
            source,
            control,
            epoch: SeekEpoch::Initial,
            sequence: IdentitySequence::default(),
        };
        assert_eq!(producer.latest_seek().project, target);
        producer.frame(77, 3.4, 3.5);
        root.turn(&mut audio, &mut recording).unwrap();
        assert_eq!(recording.frames.last().unwrap().1, 77);
        clean(&root.clear());
    }
}
#[test]
fn pause_during_failed_audio_reset_overrides_auto_resume() {
    let (project, _, _) = project();
    let (scheduler, _, _, mut audio) = setup(&project, 2);
    let clock = scheduler.clock.clone();
    let format = audio.consumption().unwrap().format;
    let epoch = clock.lock().unwrap().use_audio(format).unwrap();
    audio.start_epoch(epoch, format).unwrap();
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    root.play(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.4)), &mut audio).unwrap();
    let mut audio = FaultyAudio {
        inner: audio,
        fault: Some(Fault::Epoch),
    };
    assert!(root.turn(&mut audio, &mut Recording::default()).is_err());
    root.pause(&mut audio).unwrap();
    audio.fault = None;
    root.turn(&mut audio, &mut Recording::default()).unwrap();
    assert_eq!(audio.inner.transport(), OutputTransport::Paused);
    assert_eq!(
        clock.lock().unwrap().snapshot().unwrap().state,
        ClockState::Paused
    );
}
#[test]
fn terminal_failure_of_full_seek_retry_clears_pending_target() {
    let (mut root, _, producer, mut audio, mut recording) = running();
    root.pause(&mut audio).unwrap();
    producer.control.borrow_mut().seek_full = true;
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.control.borrow_mut().seek_full = false;
    producer.control.borrow_mut().seek_disconnected = true;
    root.notify_capacity_available();
    for _ in 0..4 {
        root.turn(&mut audio, &mut recording).unwrap();
    }
    assert!(matches!(
        root.turn(&mut audio, &mut recording).unwrap().surfaces[0].1,
        SurfaceState::Failed
    ));
}
#[test]
fn clear_does_not_reuse_seek_key_or_allow_old_target_on_new_surface() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    let old = producer.latest_seek();
    clean(&root.clear());
    root.seek(ProjectTime::new(secs(0.6)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    let latest = producer.latest_seek();
    assert_ne!(old.key, latest.key);
    producer.epoch = SeekEpoch::Seek(old.key);
    producer.frame(1, 3.6, 3.7);
    producer.epoch = SeekEpoch::Seek(latest.key);
    producer.frame(2, 3.6, 3.7);
    clean(&root.turn(&mut audio, &mut recording).unwrap().presentation);
    assert_eq!(
        recording.frames.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [2]
    );
}
#[test]
fn audio_only_source_receives_exact_seek_without_video_presentation() {
    let mut project = Project::new(ProjectSettings::default());
    let media = project
        .add_source(MediaSourceSpec::new(
            "audio",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(10.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "audio");
    let clip = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "audio",
                media,
                MediaKind::Audio,
                interval(0., 2.),
                secs(3.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut scheduler, _, controls, mut audio) = setup(&project, 2);
    drive(&mut scheduler, &mut audio);
    controls.borrow()[&clip].borrow_mut().paused = true;
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    root.play(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.5)), &mut audio).unwrap();
    let mut recording = Recording::default();
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert!(turn.gap && turn.surfaces.is_empty() && recording.frames.is_empty());
    let control = controls.borrow()[&clip].clone();
    let target = control
        .borrow()
        .commands
        .iter()
        .find_map(|c| match c.command {
            PlaybackCommand::Seek { target, .. } => Some(target),
            _ => None,
        })
        .unwrap();
    assert_eq!(target.key.clip(), clip);
    assert_eq!(target.source, SourceTime::new(secs(3.5)));
    assert!(matches!(turn.seeks[0].1, SeekState::Pending(_)));
    let source = control
        .borrow()
        .commands
        .iter()
        .find_map(|c| match c.command {
            PlaybackCommand::Seek { source, .. } => Some(source),
            _ => None,
        })
        .unwrap();
    let mut producer = Producer {
        source,
        control,
        epoch: SeekEpoch::Seek(target.key),
        sequence: IdentitySequence::default(),
    };
    let command = producer
        .control
        .borrow()
        .commands
        .iter()
        .rev()
        .find(|c| matches!(c.command, PlaybackCommand::Seek { .. }))
        .unwrap()
        .id;
    producer
        .control
        .borrow_mut()
        .events
        .push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source,
                seek: producer.epoch,
            },
            body: EventBody::Ack {
                command,
                outcome: CommandOutcome::Seek(player_core::ExactTimelineSeekOutcome::Applied {
                    request_id: player_core::TimelineSeekRequestId::new(
                        NonZeroU64::new(1).unwrap(),
                    ),
                    media_instance_id: source.media,
                    position: media_core::MediaTime::from_millis(3500),
                }),
            },
        }));
    assert_eq!(
        root.turn(&mut audio, &mut recording).unwrap().seeks[0].1,
        SeekState::Settled
    );
    root.seek(ProjectTime::new(secs(0.7)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    producer
        .control
        .borrow_mut()
        .events
        .push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source,
                seek: producer.epoch,
            },
            body: EventBody::SeekRefused(crate::playback::seek::SeekRefusal::EndOfStream),
        }));
    assert_eq!(
        root.turn(&mut audio, &mut recording).unwrap().seeks[0].1,
        SeekState::Failed
    );
    root.seek(ProjectTime::new(secs(0.9)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer
        .control
        .borrow_mut()
        .events
        .push_back(PollEvent::Disconnected);
    assert_eq!(
        root.turn(&mut audio, &mut recording).unwrap().seeks[0].1,
        SeekState::Failed
    );
    assert!(recording.frames.is_empty());
}

#[derive(Clone)]
struct DeadlineTime {
    time: TimeSource,
    calls: Arc<AtomicU64>,
    step_at: Arc<AtomicU64>,
}
impl MonotonicTime for DeadlineTime {
    fn now(&self) -> Result<Duration, ClockError> {
        let call = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        if call >= self.step_at.load(Ordering::Relaxed) {
            self.time.0.store(200, Ordering::Relaxed);
        }
        self.time.now()
    }
}
#[test]
fn due_deadline_of_second_source_dominates_first_sources_future_delay() {
    let (project, _, _) = project();
    let (initial, time, controls, mut audio) = setup(&project, 3);
    let time = DeadlineTime {
        time,
        calls: Arc::new(AtomicU64::new(0)),
        step_at: Arc::new(AtomicU64::new(u64::MAX)),
    };
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(initial.plan.duration(), time.clone()).unwrap(),
    ));
    let mut scheduler = ProjectScheduler::new(
        initial.factories,
        initial.identity,
        initial.plan,
        clock,
        NonZeroUsize::new(3).unwrap(),
        Arc::new(Wake),
    )
    .unwrap();
    scheduler
        .seek_position(ProjectTime::new(secs(1.1)), &mut audio)
        .unwrap();
    scheduler.play(&mut audio).unwrap();
    for _ in 0..16 {
        scheduler.tick(&mut audio).unwrap();
    }
    let mut producers: Vec<_> = scheduler
        .schedule()
        .unwrap()
        .visual
        .iter()
        .map(|c| {
            let source = c.source.unwrap();
            let control = controls.borrow()[&source.clip].clone();
            control.borrow_mut().paused = true;
            Producer {
                source,
                control,
                epoch: SeekEpoch::Initial,
                sequence: IdentitySequence::default(),
            }
        })
        .collect();
    producers[0].frame(1, 4.2, 4.4);
    producers[1].frame(2, 10.4, 10.8);
    let mut root = StreamingPlayback::new(scheduler, NonZeroUsize::new(4).unwrap());
    time.calls.store(0, Ordering::Relaxed);
    time.step_at.store(6, Ordering::Relaxed);
    let mut recording = Recording::default();
    let turn = root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(turn.deadline, Some(PresentationDeadline::Due));
    root.turn(&mut audio, &mut recording).unwrap();
    assert_eq!(
        recording.frames.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn successful_seek_ack_still_waits_for_frame_and_failed_ack_ends_wait() {
    let (mut root, _, mut producer, mut audio, mut recording) = running();
    root.pause(&mut audio).unwrap();
    root.seek(ProjectTime::new(secs(0.2)), &mut audio).unwrap();
    root.turn(&mut audio, &mut recording).unwrap();
    producer.latest_seek();
    let command = producer
        .control
        .borrow()
        .commands
        .iter()
        .rev()
        .find(|c| matches!(c.command, PlaybackCommand::Seek { .. }))
        .unwrap()
        .id;
    for success in [true, false] {
        let request_id = player_core::TimelineSeekRequestId::new(NonZeroU64::new(1).unwrap());
        let outcome = if success {
            player_core::ExactTimelineSeekOutcome::Applied {
                request_id,
                media_instance_id: producer.source.media,
                position: media_core::MediaTime::from_millis(3200),
            }
        } else {
            player_core::ExactTimelineSeekOutcome::BeyondEnd {
                request_id,
                media_instance_id: producer.source.media,
            }
        };
        producer
            .control
            .borrow_mut()
            .events
            .push_back(PollEvent::Event(PlaybackEvent {
                identity: StreamIdentity {
                    source: producer.source,
                    seek: producer.epoch,
                },
                body: EventBody::Ack {
                    command,
                    outcome: CommandOutcome::Seek(outcome),
                },
            }));
        let turn = root.turn(&mut audio, &mut recording).unwrap();
        assert!(if success {
            matches!(turn.surfaces[0].1, SurfaceState::PendingSeek(_))
        } else {
            matches!(turn.surfaces[0].1, SurfaceState::Failed)
        });
    }
    producer.frame(1, 3.2, 3.3);
    root.turn(&mut audio, &mut recording).unwrap();
    assert!(recording.frames.is_empty());
}

#[test]
fn clock_fault_does_not_prevent_retained_frame_release_and_physical_shutdown() {
    let (project, first, _) = project();
    let (mut scheduler, _, controls, mut audio) = setup(&project, 2);
    scheduler.play(&mut audio).unwrap();
    drive(&mut scheduler, &mut audio);
    let clock = scheduler.clock.clone();
    let source = scheduler.schedule().unwrap().visual[0].source.unwrap();
    let control = controls.borrow()[&first].clone();
    control.borrow_mut().paused = true;
    let mut producer = Producer {
        source,
        control,
        epoch: SeekEpoch::Initial,
        sequence: IdentitySequence::default(),
    };
    let mut root = Playback::new(scheduler, NonZeroUsize::new(4).unwrap());
    let mut recording = Recording::default();
    producer.frame(1, 3., 3.1);
    root.turn(&mut audio, &mut recording).unwrap();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = clock.lock().unwrap();
        panic!("controlled clock poison");
    }));
    assert!(root.turn(&mut audio, &mut recording).is_err());
    clean(&root.retire());
    for _ in 0..20 {
        root.poll_cleanup(&mut audio).unwrap();
    }
    assert!(root.is_drained());
    assert_eq!(producer.control.borrow().discarded, [1]);
    assert_eq!(recording.frames.len(), 1);
}
