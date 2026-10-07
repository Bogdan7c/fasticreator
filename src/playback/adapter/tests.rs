//! Проверки результата установки и usable continuous frames у потребителя.
use super::*;
use crate::playback::{
    protocol::stream::EventAcceptance,
    time::{FrameTimestamp, SourceTime},
};
use crate::{
    editor::DocumentRevision,
    model::{
        fixtures::{Fixture, FixtureId},
        time::Time,
    },
};
use player_core::{
    MediaInstallFailure, MediaInstallFailureStage, MediaInstanceId, PlaybackIntent,
    PlaybackIntentRevision, PlayerError, PlayerErrorKind,
};
use std::{
    num::NonZeroU64,
    sync::atomic::{AtomicUsize, Ordering},
};
mod fake;
use fake::*;
mod capacity_tests;
mod core;
mod lifecycle_tests;
mod retry_and_stop;

#[derive(Default)]
struct Wake(AtomicUsize);
impl PlaybackWake for Wake {
    fn wake(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
fn plan(generation: &mut IdentitySequence<PlanGeneration>) -> PlanIdentity {
    PlanIdentity {
        document: IdentitySequence::<DocumentIdentity>::default()
            .issue()
            .unwrap(),
        revision: DocumentRevision::INITIAL,
        generation: generation.issue().unwrap(),
    }
}
fn snapshot() -> (Arc<PlaybackPlan>, ClipId) {
    let snapshot =
        Arc::new(PlaybackPlan::snapshot(&Fixture::load(FixtureId::Demo).into_project()).unwrap());
    let clip = snapshot
        .visual()
        .tracks()
        .iter()
        .flat_map(|t| t.clips())
        .next()
        .unwrap()
        .id();
    (snapshot, clip)
}
fn make_host() -> (
    PlaybackAdapter<Factory>,
    Shared,
    PlanIdentity,
    Arc<PlaybackPlan>,
    ClipId,
) {
    let shared = Shared::default();
    let mut host = PlaybackAdapter::new(
        Factory(shared.clone()),
        NonZeroUsize::new(2).unwrap(),
        Arc::new(Wake::default()),
    );
    let plan = plan(&mut IdentitySequence::default());
    host.replace_plan(plan);
    let (snapshot, clip) = snapshot();
    (host, shared, plan, snapshot, clip)
}
fn prepare(
    host: &mut PlaybackAdapter<Factory>,
    controls: &Shared,
    plan: PlanIdentity,
    snapshot: Arc<PlaybackPlan>,
    clip: ClipId,
) -> InstallKey {
    let key = host.prepare_source(plan, snapshot, clip).unwrap();
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Prepared);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Progress {
            stage: InstallStage::AwaitingReady,
            ..
        }
    ));
    key
}
fn ready(host: &mut PlaybackAdapter<Factory>, controls: &Shared, key: InstallKey) {
    controls
        .borrow_mut()
        .signals
        .push_back(InstallPoll::ReadyToCommit);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Progress {
            stage: InstallStage::ReadyToCommit,
            ..
        }
    ));
    assert_eq!(host.stage(key), Some(InstallStage::ReadyToCommit));
}
fn installed(key: InstallKey, media: u64) -> InstallPoll {
    InstallPoll::Completed(MediaInstallCompletion::Installed {
        request_id: key.request,
        media_instance_id: MediaInstanceId::from_non_zero(NonZeroU64::new(media).unwrap()),
        applied_intent_revision: PlaybackIntentRevision::INITIAL,
        applied_intent: PlaybackIntent::StartPaused,
    })
}
fn install(
    host: &mut PlaybackAdapter<Factory>,
    controls: &Shared,
    key: InstallKey,
    media: u64,
) -> SourceIdentity {
    ready(host, controls, key);
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    controls
        .borrow_mut()
        .signals
        .push_back(installed(key, media));
    match host.try_next_install() {
        HostEvent::Installed { source, replaced } => {
            assert!(replaced.is_none());
            source
        }
        _ => panic!("confirmed Installed required"),
    }
}
fn failure(key: InstallKey) -> InstallPoll {
    InstallPoll::Completed(MediaInstallCompletion::Failed {
        request_id: key.request,
        failure: MediaInstallFailure::new(
            MediaInstallFailureStage::CandidateVideoResourceAcquisition,
            PlayerError::new(PlayerErrorKind::RuntimeError, "resource unavailable"),
        ),
    })
}
#[test]
fn confirmed_install_delivers_multiple_distinct_frames_and_preserves_owned_plan() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let before = (*snapshot).clone();
    let key = prepare(&mut host, &controls, plan, snapshot.clone(), clip);
    assert!(host.current_source().is_none());
    assert_eq!(host.authorize_install(key), ControlResult::NotReady);
    ready(&mut host, &controls, key);
    assert!(host.current_source().is_none());
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    assert_eq!(
        host.authorize_install(key),
        ControlResult::AlreadyAuthorized
    );
    assert!(host.current_source().is_none());
    controls.borrow_mut().signals.push_back(installed(key, 31));
    let source = match host.try_next_install() {
        HostEvent::Installed { source, .. } => source,
        _ => panic!("Installed required"),
    };
    let stream = StreamIdentity {
        source,
        seek: SeekEpoch::Initial,
    };
    let mut sequence = IdentitySequence::<FrameSequence>::default();
    for payload in [11, 22, 33] {
        controls
            .borrow_mut()
            .events
            .push_back(PollEvent::Event(PlaybackEvent {
                identity: stream,
                body: EventBody::Frame(StreamFrame {
                    sequence: sequence.issue().unwrap(),
                    timestamp: FrameTimestamp::Known(SourceTime::new(Time::from_ticks(i64::from(
                        payload,
                    )))),
                    coverage: None,
                    payload,
                }),
            }));
    }
    let mut presented = Vec::new();
    for _ in 0..3 {
        match host.try_next_source_event() {
            SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
                body: EventBody::Frame(frame),
                ..
            })) => presented.push(frame.payload),
            _ => panic!("usable frame must reach consumer"),
        }
    }
    assert_eq!(presented, [11, 22, 33]);
    assert_eq!(*snapshot, before);
    assert_eq!(controls.borrow().requests[0].snapshot.as_ref(), &before);
    assert_eq!(controls.borrow().authorized, 1);
    assert_eq!(controls.borrow().drops, 0);
    drop(host);
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn prepare_and_assembly_failures_leave_current_untouched_and_release_candidate() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot.clone(), clip);
    let current = install(&mut host, &controls, key, 1);
    host.prepare_source(plan, snapshot.clone(), clip).unwrap();
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Failed(InstallError::AbsentResource));
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Failed {
            error: InstallError::AbsentResource,
            ..
        }
    ));
    host.prepare_source(plan, snapshot, clip).unwrap();
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Prepared);
    controls.borrow_mut().assembly_error = Some(InstallError::Disconnected);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Failed {
            error: InstallError::Disconnected,
            ..
        }
    ));
    assert_eq!(host.current_source(), Some(current));
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn precommit_failure_does_not_replace_current_and_releases_prepared_resources() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let first = prepare(&mut host, &controls, plan, snapshot.clone(), clip);
    let current = install(&mut host, &controls, first, 1);
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    ready(&mut host, &controls, key);
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    controls.borrow_mut().signals.push_back(failure(key));
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Failed {
            error: InstallError::MediaInstall(_),
            ..
        }
    ));
    assert_eq!(host.current_source(), Some(current));
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn cancel_prepare_awaiting_ready_and_ready_are_terminal_once() {
    for stage in [
        InstallStage::Preparing,
        InstallStage::AwaitingReady,
        InstallStage::ReadyToCommit,
    ] {
        let (mut host, controls, plan, snapshot, clip) = make_host();
        let key = if stage == InstallStage::Preparing {
            host.prepare_source(plan, snapshot, clip).unwrap()
        } else {
            prepare(&mut host, &controls, plan, snapshot, clip)
        };
        if stage == InstallStage::ReadyToCommit {
            ready(&mut host, &controls, key);
        }
        assert_eq!(
            host.cancel_install(key, MediaInstallCancellationCause::UserCancelled),
            ControlResult::Accepted
        );
        let first = host.try_next_install();
        if !matches!(first, HostEvent::Cancelled { .. }) {
            assert!(matches!(
                host.try_next_install(),
                HostEvent::Cancelled { .. }
            ));
        }
        assert!(matches!(host.try_next_install(), HostEvent::Idle));
        assert_eq!(host.candidate_count(), 0);
        assert_eq!(controls.borrow().cancelled, 1);
        assert_eq!(
            controls.borrow().drops,
            usize::from(stage != InstallStage::Preparing)
        );
    }
}
#[test]
fn cancellation_after_authorization_cannot_activate_stale_installed_source() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    ready(&mut host, &controls, key);
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    assert_eq!(
        host.cancel_install(key, MediaInstallCancellationCause::UserCancelled),
        ControlResult::Accepted
    );
    controls.borrow_mut().signals.push_back(installed(key, 17));
    let retired = match host.try_next_install() {
        HostEvent::RetiredInstalled(retired) => retired,
        _ => panic!("ownership of raced install must survive"),
    };
    assert_eq!(retired.identity().media.get(), 17);
    assert!(host.current_source().is_none());
    assert_eq!(controls.borrow().drops, 0);
    drop(retired);
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn replacement_during_prepare_retains_delayed_work_and_rejects_old_ready() {
    let (mut host, controls, old, snapshot, clip) = make_host();
    let key = host.prepare_source(old, snapshot.clone(), clip).unwrap();
    controls.borrow_mut().delay_cancel = true;
    let mut generations = IdentitySequence::<PlanGeneration>::default();
    generations.issue().unwrap();
    let new = plan(&mut generations);
    host.replace_plan(new);
    assert!(matches!(host.try_next_install(), HostEvent::Idle));
    assert_eq!(host.candidate_count(), 1);
    assert_eq!(host.authorize_install(key), ControlResult::StaleRequest);
    // Старый opener закончил после cancel: prepared resources освобождаются,
    // assembly/authorization старого плана не выполняются.
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Prepared);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Cancelled {
            cause: MediaInstallCancellationCause::Superseded,
            ..
        }
    ));
    assert_eq!(controls.borrow().drops, 1);
    let next = prepare(&mut host, &controls, new, snapshot, clip);
    assert_ne!(next.session, key.session);
    let source = install(&mut host, &controls, next, 2);
    assert_eq!(source.plan, new);
}
#[test]
fn stale_ready_and_installed_never_restore_previous_plan() {
    let (mut host, controls, old, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, old, snapshot, clip);
    let mut generations = IdentitySequence::<PlanGeneration>::default();
    generations.issue().unwrap();
    host.replace_plan(plan(&mut generations));
    controls
        .borrow_mut()
        .signals
        .push_back(InstallPoll::ReadyToCommit);
    assert!(matches!(host.try_next_install(), HostEvent::Idle));
    assert_eq!(host.authorize_install(key), ControlResult::StaleRequest);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Cancelled { .. }
    ));
    assert!(host.current_source().is_none());
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn replacement_after_authorization_returns_exact_retired_owner_and_keeps_current() {
    let (mut host, controls, old, snapshot, clip) = make_host();
    let first = prepare(&mut host, &controls, old, snapshot.clone(), clip);
    let current = install(&mut host, &controls, first, 1);
    let key = prepare(&mut host, &controls, old, snapshot, clip);
    ready(&mut host, &controls, key);
    host.authorize_install(key);
    let mut generations = IdentitySequence::<PlanGeneration>::default();
    generations.issue().unwrap();
    host.replace_plan(plan(&mut generations));
    controls.borrow_mut().signals.push_back(installed(key, 72));
    let retired = match host.try_next_install() {
        HostEvent::RetiredInstalled(retired) => retired,
        _ => panic!("retired source required"),
    };
    assert_eq!(retired.identity().plan, old);
    assert_eq!(host.current_source(), Some(current));
    drop(retired);
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn successful_replacement_preserves_old_executor_until_explicit_owner_handoff() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let first = prepare(&mut host, &controls, plan, snapshot.clone(), clip);
    let current = install(&mut host, &controls, first, 1);
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    ready(&mut host, &controls, key);
    host.authorize_install(key);
    assert_eq!(host.current_source(), Some(current));
    controls.borrow_mut().signals.push_back(installed(key, 2));
    let replaced = match host.try_next_install() {
        HostEvent::Installed {
            replaced: Some(replaced),
            ..
        } => replaced,
        _ => panic!("old owner handoff required"),
    };
    assert_eq!(replaced.identity(), current);
    assert_eq!(controls.borrow().drops, 0);
    drop(replaced);
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn capacity_absent_resource_and_authorization_retry_are_distinct() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot.clone(), clip);
    ready(&mut host, &controls, key);
    controls.borrow_mut().authorize_error = Some(InstallError::QueueFull);
    assert_eq!(
        host.authorize_install(key),
        ControlResult::Error(InstallError::QueueFull)
    );
    assert_eq!(host.stage(key), Some(InstallStage::ReadyToCommit));
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    host.prepare_source(plan, snapshot.clone(), clip).unwrap();
    assert_eq!(
        host.prepare_source(plan, snapshot, clip),
        Err(InstallError::QueueFull)
    );
    assert_eq!(host.candidate_count(), 2);
    let (mut empty_host, _, plan, _, clip) = make_host();
    let empty = Arc::new(
        PlaybackPlan::snapshot(&Fixture::load(FixtureId::EmptyProject).into_project()).unwrap(),
    );
    assert_eq!(
        empty_host.prepare_source(plan, empty, clip),
        Err(InstallError::AbsentResource)
    );
}
#[test]
fn wrong_receipt_and_fatal_error_preserve_outstanding_ownership() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    ready(&mut host, &controls, key);
    host.authorize_install(key);
    let mut wrong = key;
    wrong.request = MediaInstallRequestId::new_unique();
    controls.borrow_mut().signals.push_back(installed(wrong, 1));
    assert!(matches!(host.try_next_install(), HostEvent::Error { .. }));
    assert_eq!(host.candidate_count(), 1);
    controls
        .borrow_mut()
        .signals
        .push_back(InstallPoll::Failed(InstallError::Disconnected));
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Error {
            error: InstallError::Disconnected,
            ..
        }
    ));
    assert_eq!(controls.borrow().drops, 0);
    controls.borrow_mut().signals.push_back(installed(key, 1));
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Installed { .. }
    ));
}
#[test]
fn absent_current_and_wrong_source_commands_do_not_reach_executor() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    let source = install(&mut host, &controls, key, 1);
    let mut wrong = source;
    wrong.media = MediaInstanceId::from_non_zero(NonZeroU64::new(999).unwrap());
    let command = CommandEnvelope {
        id: IdentitySequence::<CommandId>::default().issue().unwrap(),
        command: PlaybackCommand::ReleaseInstalled { source: wrong },
    };
    assert_eq!(host.try_submit_current(command), SubmitOutcome::Absent);
    assert!(controls.borrow().commands.is_empty());
    let matching = CommandEnvelope {
        command: PlaybackCommand::ReleaseInstalled { source },
        ..command
    };
    assert_eq!(host.try_submit_current(matching), SubmitOutcome::Accepted);
    assert_eq!(controls.borrow().commands.len(), 1);
}

#[test]
fn new_candidate_in_same_plan_supersedes_old_authorized_intent() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let old = prepare(&mut host, &controls, plan, snapshot.clone(), clip);
    ready(&mut host, &controls, old);
    assert_eq!(host.authorize_install(old), ControlResult::Accepted);
    controls.borrow_mut().delay_cancel = true;
    let new = host.prepare_source(plan, snapshot, clip).unwrap();
    assert_eq!(host.authorize_install(old), ControlResult::StaleRequest);
    assert_eq!(host.stage(old), Some(InstallStage::Cancelling));
    controls.borrow_mut().signals.push_back(installed(old, 1));
    let mut retired = false;
    for _ in 0..2 {
        retired |= matches!(host.try_next_install(), HostEvent::RetiredInstalled(_));
    }
    assert!(retired);
    assert!(host.current_source().is_none());
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Prepared);
    assert!(matches!(host.try_next_install(), HostEvent::Progress { key, .. } if key == new));
    let source = install(&mut host, &controls, new, 2);
    assert_eq!(source.media.get(), 2);
    assert_eq!(controls.borrow().drops, 1);
}

#[test]
fn cancel_backpressure_keeps_candidate_until_confirmed_terminal_and_retries() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    ready(&mut host, &controls, key);
    controls.borrow_mut().cancel_error = Some(InstallError::QueueFull);
    host.cancel_install(key, MediaInstallCancellationCause::UserCancelled);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Error {
            error: InstallError::QueueFull,
            ..
        }
    ));
    assert_eq!(host.candidate_count(), 1);
    assert_eq!(controls.borrow().drops, 0);
    assert!(matches!(host.try_next_install(), HostEvent::Idle));
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Cancelled { .. }
    ));
    assert_eq!(host.candidate_count(), 0);
    assert_eq!(controls.borrow().cancelled, 1);
    assert_eq!(controls.borrow().drops, 1);
}
#[test]
fn absent_factory_does_not_replace_current_or_admit_candidate() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    assert!(matches!(host.try_next_source_event(), SourcePoll::Idle));
    let key = prepare(&mut host, &controls, plan, snapshot.clone(), clip);
    let current = install(&mut host, &controls, key, 1);
    controls.borrow_mut().prepare_error = Some(InstallError::AbsentResource);
    assert_eq!(
        host.prepare_source(plan, snapshot, clip),
        Err(InstallError::AbsentResource)
    );
    assert_eq!(host.current_source(), Some(current));
    assert_eq!(host.candidate_count(), 0);
    let command = CommandEnvelope {
        id: IdentitySequence::<CommandId>::default().issue().unwrap(),
        command: PlaybackCommand::ReleaseInstalled { source: current },
    };
    let (mut empty, empty_controls, ..) = make_host();
    assert_eq!(empty.try_submit_current(command), SubmitOutcome::Absent);
    assert!(empty_controls.borrow().commands.is_empty());
}
#[test]
fn delayed_cancel_occupies_install_capacity_until_preparation_really_stops() {
    let controls = Shared::default();
    let mut host = PlaybackAdapter::new(
        Factory(controls.clone()),
        NonZeroUsize::MIN,
        Arc::new(Wake::default()),
    );
    let plan = plan(&mut IdentitySequence::default());
    let (snapshot, clip) = snapshot();
    host.replace_plan(plan);
    let key = host.prepare_source(plan, snapshot.clone(), clip).unwrap();
    controls.borrow_mut().delay_cancel = true;
    host.cancel_install(key, MediaInstallCancellationCause::UserCancelled);
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Pending);
    assert!(matches!(host.try_next_install(), HostEvent::Idle));
    assert_eq!(
        host.prepare_source(plan, snapshot.clone(), clip),
        Err(InstallError::QueueFull)
    );
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Cancelled(
            MediaInstallCancellationCause::UserCancelled,
        ));
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Cancelled { .. }
    ));
    let next = host.prepare_source(plan, snapshot, clip).unwrap();
    assert_ne!(next.session, key.session);
}
