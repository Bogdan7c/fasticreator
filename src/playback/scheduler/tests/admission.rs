//! Admission/capacity/authorization: какие instances создаются и как они видны.
use super::*;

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
