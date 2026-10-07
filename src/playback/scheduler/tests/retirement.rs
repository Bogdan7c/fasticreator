//! Retirement, EOF и границы clip: physical ownership до cleanup.
use super::*;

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
