//! Общие часы, audio ports/epochs и bounded clock notifications.
use super::*;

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
