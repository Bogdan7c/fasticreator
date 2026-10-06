//! Functional consumer: независимые fake workers -> stream -> recording surface.
use super::*;
use crate::playback::adapter::{
    InstallPoll, PreparationPoll, PreparedSource, SourcePreparation, SourceRequest, StagedInstall,
    capacity::PhysicalWorkPermit, lifecycle::ReleasePoll,
};
use crate::playback::{
    audio::{AudioFormat, ChannelLayout, fake::FakeAudioOutput},
    protocol::stream::EventAcceptance,
    time::{FrameTimestamp, SourceTime},
};
use crate::{
    editor::DocumentRevision,
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::ProjectSettings,
        time::{Time, TimeRange},
    },
};
use player_core::{
    InstalledMediaRelease, InstalledMediaReleaseOutcome, MediaInstallCancellationCause,
    MediaInstallCompletion, MediaInstanceId, PlaybackIntentRevision, PlayerWorkerShutdownOutcome,
    PlayerWorkerShutdownRequestOutcome,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
mod fake;
mod streaming;
use fake::*;

fn secs(at: f64) -> Time {
    Time::try_from_secs_f64(at).unwrap()
}
fn interval(start: f64, end: f64) -> TimeRange {
    TimeRange::new(secs(start), secs(end)).unwrap()
}
fn project() -> (Project, ClipId, ClipId) {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "same media",
            MediaStreams {
                video: true,
                audio: true,
            },
            secs(40.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "video");
    let first = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "first",
                source,
                MediaKind::Video,
                interval(0., 2.),
                secs(3.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let second = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "second",
                source,
                MediaKind::Video,
                interval(1., 3.),
                secs(10.),
                Speed::from_multiplier(2.).unwrap(),
            ),
        )
        .unwrap();
    (project, first, second)
}
type Scheduler = ProjectScheduler<Factories, TimeSource>;
fn setup(project: &Project, limit: usize) -> (Scheduler, TimeSource, Controls, FakeAudioOutput) {
    let plan = Arc::new(PlaybackPlan::snapshot(project).unwrap());
    let time = TimeSource::default();
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(plan.duration(), time.clone()).unwrap(),
    ));
    let identity = PlanIdentity {
        document: IdentitySequence::<DocumentIdentity>::default()
            .issue()
            .unwrap(),
        revision: DocumentRevision::INITIAL,
        generation: IdentitySequence::<PlanGeneration>::default()
            .issue()
            .unwrap(),
    };
    let controls = Controls::default();
    let scheduler = Scheduler::new(
        Factories {
            controls: controls.clone(),
            fail: None,
        },
        identity,
        plan,
        clock,
        NonZeroUsize::new(limit).unwrap(),
        Arc::new(Wake),
    )
    .unwrap();
    let audio = FakeAudioOutput::new(
        AudioFormat {
            sample_rate: NonZeroU32::new(48000).unwrap(),
            layout: ChannelLayout::Stereo,
        },
        1000,
    );
    (scheduler, time, controls, audio)
}
fn drive(s: &mut Scheduler, a: &mut FakeAudioOutput) {
    for _ in 0..16 {
        s.tick(a).unwrap();
    }
}
fn render(s: &mut Scheduler, clip: ClipId) -> u64 {
    match s.poll_source(clip).unwrap() {
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body: EventBody::Frame(frame),
            ..
        })) => frame.payload,
        _ => panic!("frame must reach recording surface"),
    }
}
#[test]
fn same_media_instances_render_distinct_trim_speed_from_common_clock_without_tick_seek() {
    let (project, first, second) = project();
    let before = project.clone();
    let (mut s, time, controls, mut audio) = setup(&project, 4);
    s.clock.lock().unwrap().play().unwrap();
    time.0.store(1000, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    let schedule = s.schedule().unwrap();
    assert_eq!(schedule.visual.len(), 2);
    assert_ne!(
        schedule.visual[0].source.unwrap().session,
        schedule.visual[1].source.unwrap().session
    );
    assert_eq!(render(&mut s, first), 4000);
    assert_eq!(render(&mut s, second), 10000);
    time.0.store(1500, Ordering::Relaxed);
    assert_eq!(render(&mut s, second), 11000);
    assert_eq!(render(&mut s, first), 4500);
    for control in controls.borrow().values() {
        assert_eq!(control.borrow().requests, 1);
        assert!(
            control
                .borrow()
                .commands
                .iter()
                .all(|c| !matches!(c.command, PlaybackCommand::Seek { .. }))
        );
    }
    assert_eq!(project, before);
    assert_eq!(s.schedule().unwrap().clock.position.time(), secs(1.5));
}
#[test]
fn source_eof_does_not_stop_other_instance_or_project_clock() {
    let (project, first, second) = project();
    let (mut s, time, controls, mut audio) = setup(&project, 4);
    s.clock.lock().unwrap().play().unwrap();
    time.0.store(1000, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    let source = s.schedule().unwrap().visual[0].source.unwrap();
    controls.borrow()[&first]
        .borrow_mut()
        .events
        .push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source,
                seek: SeekEpoch::Initial,
            },
            body: EventBody::Terminal(StreamTerminal::SourceEof),
        }));
    s.poll_source(first).unwrap();
    assert!(s.schedule().unwrap().visual[0].source_eof);
    time.0.store(1500, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    assert_eq!(render(&mut s, second), 11000);
    assert_eq!(s.schedule().unwrap().clock.state, ClockState::Playing);
}
#[test]
fn boundaries_retire_late_frames_and_shared_budget_waits_for_cleanup() {
    let (project, first, second) = project();
    let (mut s, time, controls, mut audio) = setup(&project, 2);
    s.clock.lock().unwrap().play().unwrap();
    drive(&mut s, &mut audio);
    let source = s.schedule().unwrap().visual[0].source.unwrap();
    controls.borrow()[&first]
        .borrow_mut()
        .events
        .push_back(PollEvent::Event(PlaybackEvent {
            identity: StreamIdentity {
                source,
                seek: SeekEpoch::Initial,
            },
            body: EventBody::Frame(StreamFrame {
                sequence: IdentitySequence::<FrameSequence>::default()
                    .issue()
                    .unwrap(),
                timestamp: FrameTimestamp::Known(SourceTime::new(secs(5.))),
                coverage: None,
                payload: 99,
            }),
        }));
    time.0.store(2000, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    assert_eq!(
        s.schedule()
            .unwrap()
            .visual
            .iter()
            .map(|c| c.instance.clip().id())
            .collect::<Vec<_>>(),
        [second]
    );
    assert_eq!(controls.borrow()[&first].borrow().discarded, [99]);
    assert!(matches!(s.poll_source(first).unwrap(), SourcePoll::Idle));
    assert_eq!(render(&mut s, second), 12000);
    assert!(s.capacity.occupied() <= 2);
    time.0.store(3000, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    assert!(s.schedule().unwrap().visual.is_empty());
    assert_eq!(s.capacity.occupied(), 0);
    assert_eq!(audio.transport(), OutputTransport::Stopped);
}
#[test]
fn empty_and_factory_failure_are_explicit_and_do_not_change_document_or_clock() {
    let empty = Project::new(ProjectSettings::default());
    let (mut s, _, _, mut a) = setup(&empty, 2);
    drive(&mut s, &mut a);
    assert!(s.schedule().unwrap().visual.is_empty());
    assert_eq!(s.capacity.occupied(), 0);
    let (project, first, _) = project();
    let (mut s, _, _, mut a) = setup(&project, 2);
    s.factories.fail = Some(InstallError::AbsentResource);
    drive(&mut s, &mut a);
    let schedule = s.schedule().unwrap();
    assert_eq!(
        schedule.visual[0].failure,
        Some(&InstallError::AbsentResource)
    );
    assert_eq!(schedule.visual[0].instance.clip().id(), first);
    assert!(schedule.visual[0].source.is_none());
    assert_eq!(s.capacity.occupied(), 0);
    assert_eq!(schedule.clock.state, ClockState::Paused);
}

#[test]
fn audio_only_ports_follow_consumed_output_and_underrun_without_local_master() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "sound",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(30.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "audio");
    let first = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "first",
                source,
                MediaKind::Audio,
                interval(0., 1.),
                secs(3.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let second = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "second",
                source,
                MediaKind::Audio,
                interval(2., 3.),
                secs(10.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut s, time, _, mut audio) = setup(&project, 2);
    let format = AudioFormat {
        sample_rate: NonZeroU32::new(48000).unwrap(),
        layout: ChannelLayout::Stereo,
    };
    let epoch = s.clock.lock().unwrap().use_audio(format).unwrap();
    audio.start_epoch(epoch, format).unwrap();
    s.clock.lock().unwrap().play_audio(&mut audio).unwrap();
    drive(&mut s, &mut audio);
    assert!(s.schedule().unwrap().visual.is_empty());
    let port = s.schedule().unwrap().audio[0].audio.unwrap();
    audio
        .submit_source_frames(
            port,
            crate::playback::audio::SourceFrames {
                epoch,
                format,
                frames: 100,
            },
        )
        .unwrap();
    assert_eq!(audio.queued_frames(port), Ok(100));
    assert_eq!(render(&mut s, first), 3000);
    time.0.store(999999, Ordering::Relaxed);
    audio.consume_output(24000).unwrap();
    drive(&mut s, &mut audio);
    assert_eq!(render(&mut s, first), 3500);
    audio.underrun().unwrap();
    drive(&mut s, &mut audio);
    assert_eq!(s.schedule().unwrap().clock.state, ClockState::Buffering);
    audio.consume_output(48000).unwrap();
    drive(&mut s, &mut audio);
    assert_eq!(s.schedule().unwrap().clock.position.time(), secs(0.5));
    audio.resume().unwrap();
    drive(&mut s, &mut audio);
    audio.consume_output(24000).unwrap();
    drive(&mut s, &mut audio);
    assert!(s.schedule().unwrap().audio.is_empty());
    assert_eq!(audio.queued_frames(port), Err(AudioError::UnknownPort));
    assert_eq!(s.capacity.occupied(), 0);
    audio.consume_gap_silence(48000).unwrap();
    drive(&mut s, &mut audio);
    assert_eq!(s.schedule().unwrap().audio[0].instance.clip().id(), second);
    assert_ne!(s.schedule().unwrap().audio[0].audio, Some(port));
    assert_eq!(render(&mut s, second), 10000);
}

#[test]
fn adjacent_split_is_exclusive_and_reentry_issues_new_worker_identity() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "video",
            MediaStreams {
                video: true,
                audio: false,
            },
            secs(20.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "v");
    let first = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "a",
                source,
                MediaKind::Video,
                interval(0., 1.),
                secs(2.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let second = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "b",
                source,
                MediaKind::Video,
                interval(1., 2.),
                secs(3.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut s, time, _, mut audio) = setup(&project, 2);
    s.clock.lock().unwrap().play().unwrap();
    drive(&mut s, &mut audio);
    let initial = s.schedule().unwrap().visual[0].source.unwrap();
    time.0.store(1000, Ordering::Relaxed); // Poll до tick тоже обязан закрыть старую поверхность.
    assert!(matches!(s.poll_source(first).unwrap(), SourcePoll::Idle));
    drive(&mut s, &mut audio);
    let schedule = s.schedule().unwrap();
    assert_eq!(schedule.visual.len(), 1);
    assert_eq!(schedule.visual[0].instance.clip().id(), second);
    assert_eq!(render(&mut s, second), 3000);
    s.clock
        .lock()
        .unwrap()
        .seek(crate::playback::time::ProjectTime::new(Time::ZERO))
        .unwrap();
    drive(&mut s, &mut audio);
    let again = s.schedule().unwrap().visual[0].source.unwrap();
    assert_ne!(initial.session, again.session);
    assert_eq!(render(&mut s, first), 2000);
}

#[test]
fn global_budget_waiting_contribution_is_preserved_and_activates_after_retirement() {
    let (mut project, first, second) = project();
    let source = project
        .add_source(MediaSourceSpec::new(
            "distinct",
            MediaStreams {
                video: true,
                audio: false,
            },
            secs(20.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "third");
    let third = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "c",
                source,
                MediaKind::Video,
                interval(1., 3.),
                secs(7.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut s, time, _, mut audio) = setup(&project, 2);
    s.clock.lock().unwrap().play().unwrap();
    time.0.store(1000, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    assert_eq!(s.schedule().unwrap().visual.len(), 3);
    assert_eq!(s.capacity.occupied(), 2);
    let waiting = s
        .schedule()
        .unwrap()
        .visual
        .iter()
        .find(|c| c.source.is_none())
        .unwrap()
        .instance
        .clip()
        .id();
    assert!(waiting == second || waiting == third);
    time.0.store(2000, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    assert_eq!(s.capacity.occupied(), 2);
    assert!(
        s.schedule()
            .unwrap()
            .visual
            .iter()
            .all(|c| c.source.is_some())
    );
    assert!(matches!(s.poll_source(first).unwrap(), SourcePoll::Idle));
    assert!(render(&mut s, waiting) > 0);
}

#[test]
fn failed_audio_factory_closes_only_its_port_and_recovers_from_explicit_capacity_event() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "audio",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(10.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "a");
    let clip = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "a",
                source,
                MediaKind::Audio,
                interval(0., 2.),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut s, _, _, mut audio) = setup(&project, 2);
    let unrelated = audio.open_input().unwrap();
    s.factories.fail = Some(InstallError::QueueFull);
    drive(&mut s, &mut audio);
    assert_eq!(
        s.schedule().unwrap().audio[0].failure,
        Some(&InstallError::QueueFull)
    );
    assert_eq!(s.capacity.occupied(), 0);
    assert_eq!(audio.queued_frames(unrelated), Ok(0));
    s.notify_capacity_available();
    drive(&mut s, &mut audio);
    assert!(s.schedule().unwrap().audio[0].source.is_some());
    assert_eq!(render(&mut s, clip), 0);
    assert_eq!(audio.queued_frames(unrelated), Ok(0));
}

#[test]
fn clock_error_preserves_instances_and_cleanup_can_drain_without_clock() {
    let (project, first, _) = project();
    let (mut s, time, controls, mut audio) = setup(&project, 2);
    s.clock.lock().unwrap().play().unwrap();
    time.0.store(500, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    s.retire_instance(first);
    time.0.store(0, Ordering::Relaxed);
    assert!(matches!(
        s.tick(&mut audio),
        Err(SchedulerError::Clock(ClockError::MonotonicRegression))
    ));
    for _ in 0..16 {
        s.poll_cleanup(&mut audio).unwrap();
    }
    assert_eq!(s.capacity.occupied(), 0);
    assert_eq!(controls.borrow()[&first].borrow().releases, 1);
}

#[test]
fn creative_contributions_keep_full_plan_and_report_unsupported_execution() {
    use crate::model::creative::EffectKind;
    use crate::playback::capabilities::PreparationCapabilities;
    let (mut project, first, _) = project();
    let effect = project
        .add_clip_effect(first, EffectKind::TestMonochrome)
        .unwrap();
    let titles = project.add_track(TrackKind::Text, "titles");
    let title = project
        .add_clip(titles, ClipSpec::text("title", "hello", interval(0., 2.)))
        .unwrap();
    let next_title = project
        .add_clip(titles, ClipSpec::text("next", "world", interval(2., 3.)))
        .unwrap();
    project
        .add_transition(
            title,
            next_title,
            secs(0.5),
            crate::model::creative::TransitionKind::TestCrossfade,
        )
        .unwrap();
    let (mut s, _, _, mut audio) = setup(&project, 3);
    drive(&mut s, &mut audio);
    let schedule = s.schedule().unwrap();
    let first = schedule
        .visual
        .iter()
        .find(|c| c.instance.clip().id() == first)
        .unwrap();
    assert_eq!(first.instance.clip().effects().instances()[0].id(), effect);
    assert!(
        schedule
            .visual
            .iter()
            .any(|c| c.instance.clip().id() == title)
    );
    assert_eq!(
        schedule.plan.transitions(),
        PlaybackPlan::snapshot(&project).unwrap().transitions()
    );
    assert!(
        schedule
            .plan
            .capability_report(&PreparationCapabilities)
            .required_unavailable()
            .next()
            .is_some()
    );
}

#[test]
fn clock_notifications_are_bounded_and_full_waits_for_explicit_capacity() {
    let (project, first, _) = project();
    let (mut s, time, controls, mut audio) = setup(&project, 2);
    drive(&mut s, &mut audio);
    let control = controls.borrow()[&first].clone();
    assert_eq!(control.borrow().notifications, 1);
    s.clock.lock().unwrap().play().unwrap();
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().notifications, 2);
    time.0.store(500, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().notifications, 2);
    control.borrow_mut().notification_full = true;
    s.clock.lock().unwrap().pause().unwrap();
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().notifications, 3);
    control.borrow_mut().notification_full = false;
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().notifications, 3);
    s.notify_capacity_available();
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().notifications, 4);
    s.clock
        .lock()
        .unwrap()
        .seek(crate::playback::time::ProjectTime::new(secs(0.25)))
        .unwrap();
    s.notify_clock_changed();
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().notifications, 5);
    assert_eq!(render(&mut s, first), 3250);
}

#[test]
fn retiring_leases_keep_global_slot_until_original_owner_is_drained() {
    let (mut project, first, _) = project();
    let source = project
        .add_source(MediaSourceSpec::new(
            "other",
            MediaStreams {
                video: true,
                audio: false,
            },
            secs(20.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "v2");
    project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "c",
                source,
                MediaKind::Video,
                interval(2., 3.),
                secs(7.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut s, time, controls, mut audio) = setup(&project, 2);
    s.clock.lock().unwrap().play().unwrap();
    drive(&mut s, &mut audio);
    let control = controls.borrow()[&first].clone();
    control.borrow_mut().leases = 1;
    time.0.store(2000, Ordering::Relaxed);
    drive(&mut s, &mut audio);
    assert_eq!(s.capacity.occupied(), 2);
    assert_eq!(
        s.schedule()
            .unwrap()
            .visual
            .iter()
            .filter(|c| c.source.is_none())
            .count(),
        1
    );
    assert_eq!(control.borrow().releases, 1);
    control.borrow_mut().leases = 0;
    drive(&mut s, &mut audio);
    assert!(
        s.schedule()
            .unwrap()
            .visual
            .iter()
            .all(|c| c.source.is_some())
    );
    assert_eq!(s.capacity.occupied(), 2);
    assert_eq!(control.borrow().releases, 1);
}

#[test]
fn one_shot_ready_and_full_authorization_retry_reach_frame_after_capacity_wake() {
    let (project, first, _) = project();
    let (mut s, _, controls, mut audio) = setup(&project, 2);
    s.tick(&mut audio).unwrap();
    let control = controls.borrow()[&first].clone();
    control.borrow_mut().authorize_full = true;
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().authorizations, 1);
    assert!(s.schedule().unwrap().visual[0].source.is_none());
    control.borrow_mut().authorize_full = false;
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().authorizations, 1);
    s.notify_capacity_available();
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().authorizations, 2);
    assert_eq!(render(&mut s, first), 3000);
}

#[test]
fn retire_all_and_absent_notifications_preserve_master_and_cleanup_without_requests() {
    let (project, first, _) = project();
    let (mut s, _, controls, mut audio) = setup(&project, 2);
    s.tick(&mut audio).unwrap();
    let instance = s.instances.get_mut(&first).unwrap();
    let before = instance.lifecycle.snapshot();
    assert_eq!(
        instance.lifecycle.notify_clock_changed(),
        ClockNotification::Absent
    );
    assert_eq!(instance.lifecycle.snapshot(), before);
    drive(&mut s, &mut audio);
    s.clock.lock().unwrap().play().unwrap();
    s.retire_all_sources();
    s.retire_all_sources();
    assert!(!s.is_drained());
    drive(&mut s, &mut audio);
    assert!(s.is_drained());
    assert!(s.schedule().unwrap().visual.is_empty());
    assert_eq!(s.schedule().unwrap().clock.state, ClockState::Playing);
    assert_eq!(controls.borrow()[&first].borrow().releases, 1);
}

#[test]
fn audio_close_failure_keeps_cleanup_obligation_until_recovery() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "audio",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(10.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "a");
    project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "a",
                source,
                MediaKind::Audio,
                interval(0., 2.),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut s, _, _, mut audio) = setup(&project, 2);
    drive(&mut s, &mut audio);
    let port = s.schedule().unwrap().audio[0].audio.unwrap();
    s.retire_all_sources();
    audio.fail(AudioError::DeviceFailure);
    let events = s.poll_cleanup(&mut audio).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        SchedulerEvent::Audio {
            error: AudioError::DeviceFailure,
            ..
        }
    )));
    for _ in 0..16 {
        s.poll_cleanup(&mut audio).unwrap();
    }
    assert!(!s.is_drained());
    assert_eq!(s.capacity.occupied(), 0);
    audio.recover();
    s.poll_cleanup(&mut audio).unwrap();
    assert!(s.is_drained());
    assert_eq!(audio.queued_frames(port), Err(AudioError::UnknownPort));
}

#[test]
fn disconnected_clock_notification_is_visible_and_not_retried_as_full() {
    let (project, first, _) = project();
    let (mut s, _, controls, mut audio) = setup(&project, 2);
    drive(&mut s, &mut audio);
    let control = controls.borrow()[&first].clone();
    control.borrow_mut().notification_disconnected = true;
    s.clock.lock().unwrap().play().unwrap();
    let events = s.tick(&mut audio).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        SchedulerEvent::ClockWake {
            outcome: ClockNotification::Disconnected,
            ..
        }
    )));
    let count = control.borrow().notifications;
    s.notify_capacity_available();
    drive(&mut s, &mut audio);
    assert_eq!(control.borrow().notifications, count);
    assert_eq!(s.schedule().unwrap().clock.state, ClockState::Playing);
    s.retire_all_sources();
    drive(&mut s, &mut audio);
    assert!(s.is_drained());
}

#[test]
fn invalid_budget_does_not_start_factories_or_change_shared_clock() {
    let (project, _, _) = project();
    let (s, _, controls, _) = setup(&project, 2);
    let before = s.clock.lock().unwrap().snapshot().unwrap();
    let clock = s.clock.clone();
    let result = Scheduler::new(
        s.factories,
        s.identity,
        s.plan,
        s.clock,
        NonZeroUsize::new(1).unwrap(),
        s.wake,
    );
    assert!(matches!(result, Err(SchedulerError::InvalidCapacity)));
    assert!(controls.borrow().is_empty());
    assert_eq!(clock.lock().unwrap().snapshot().unwrap(), before);
}

#[test]
fn audio_epoch_change_recreates_ports_and_instances_without_rewinding_master() {
    let mut project = Project::new(ProjectSettings::default());
    let source = project
        .add_source(MediaSourceSpec::new(
            "audio",
            MediaStreams {
                video: false,
                audio: true,
            },
            secs(10.),
        ))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "a");
    let clip = project
        .add_clip(
            track,
            ClipSpec::media_stream(
                "a",
                source,
                MediaKind::Audio,
                interval(0., 2.),
                secs(3.),
                Speed::NORMAL,
            ),
        )
        .unwrap();
    let (mut s, _, _, mut audio) = setup(&project, 2);
    let format = AudioFormat {
        sample_rate: NonZeroU32::new(48000).unwrap(),
        layout: ChannelLayout::Stereo,
    };
    let epoch = s.clock.lock().unwrap().use_audio(format).unwrap();
    audio.start_epoch(epoch, format).unwrap();
    s.clock.lock().unwrap().play_audio(&mut audio).unwrap();
    drive(&mut s, &mut audio);
    let previous = s.schedule().unwrap().audio[0].source.unwrap();
    let port = s.schedule().unwrap().audio[0].audio.unwrap();
    s.clock
        .lock()
        .unwrap()
        .seek(crate::playback::time::ProjectTime::new(secs(0.5)))
        .unwrap();
    let epoch = s.clock.lock().unwrap().audio_epoch().unwrap();
    audio.start_epoch(epoch, format).unwrap();
    s.notify_clock_changed();
    drive(&mut s, &mut audio);
    let schedule = s.schedule().unwrap();
    assert_ne!(schedule.audio[0].source.unwrap().session, previous.session);
    assert_ne!(schedule.audio[0].audio, Some(port));
    assert_eq!(schedule.clock.position.time(), secs(0.5));
    assert_eq!(audio.queued_frames(port), Err(AudioError::UnknownPort));
    assert_eq!(render(&mut s, clip), 3500);
    assert_eq!(s.capacity.occupied(), 1);
}
