//! S13: bounded physical owners и latest seek доходят до presentation consumer.
use super::super::lifecycle::*;
use super::lifecycle_tests::{clock_output, late_frame, running};
use super::*;
use crate::playback::{seek::SeekAcceptance, time::ProjectTime};

fn seek(
    source: SourceIdentity,
    snapshot: &PlaybackPlan,
    at: i64,
    ids: &mut IdentitySequence<CommandId>,
    acceptance: &mut SeekAcceptance,
) -> CommandEnvelope {
    let clip = snapshot
        .visual()
        .tracks()
        .iter()
        .flat_map(|t| t.clips())
        .find(|c| c.id() == source.clip)
        .unwrap();
    let target = acceptance
        .request(clip, ProjectTime::new(Time::from_ticks(at)))
        .unwrap();
    CommandEnvelope {
        id: ids.issue().unwrap(),
        command: PlaybackCommand::Seek { source, target },
    }
}
fn capacity_event(source: SourceIdentity) -> PollEvent<u8> {
    PollEvent::Worker(WorkerEvent {
        plan: source.plan,
        session: source.session,
        body: WorkerEventBody::CapacityAvailable,
    })
}

#[test]
fn paused_seek_flood_keeps_latest_and_capacity_event_delivers_frame_without_input() {
    let (mut lifecycle, controls, source, _) = running();
    let (snapshot, _) = snapshot();
    let mut ids = IdentitySequence::default();
    let mut acceptance = SeekAcceptance::default();
    let capacity = lifecycle.physical_capacity();
    let mut latest = None;
    for at in 1..=200 {
        let command = seek(source, &snapshot, at, &mut ids, &mut acceptance);
        controls
            .borrow_mut()
            .submit_outcomes
            .push_back(SubmitOutcome::QueueFull(command));
        assert_eq!(
            lifecycle.try_submit_current(command),
            SubmitOutcome::QueueFull(command)
        );
        assert_eq!(lifecycle.pending_command_count(), 1);
        assert_eq!(capacity.occupied(), 1);
        latest = Some(command);
    }
    // Poll сам по себе не спамит заполненную очередь.
    for _ in 0..10 {
        assert!(matches!(lifecycle.poll(), LifecycleEvent::Idle));
    }
    assert!(controls.borrow().commands.is_empty());
    controls
        .borrow_mut()
        .events
        .push_back(capacity_event(source));
    assert!(matches!(
        lifecycle.try_next_source_event(),
        SourcePoll::Worker(_)
    ));
    let command = latest.unwrap();
    assert!(
        matches!(lifecycle.poll(), LifecycleEvent::CommandRetry { command: actual, outcome: SubmitOutcome::Accepted } if actual == command)
    );
    assert_eq!(controls.borrow().commands, vec![command]);
    assert_eq!(lifecycle.pending_command_count(), 0);
    assert!(!controls.borrow().playing);
    let PlaybackCommand::Seek { target, .. } = command.command else {
        unreachable!()
    };
    let PollEvent::Event(mut frame) = late_frame(source, 99) else {
        unreachable!()
    };
    frame.identity.seek = SeekEpoch::Seek(target.key);
    if let EventBody::Frame(frame) = &mut frame.body {
        frame.timestamp = FrameTimestamp::Known(target.source);
    }
    controls
        .borrow_mut()
        .events
        .push_back(PollEvent::Event(frame));
    let mut presented = Vec::new();
    match lifecycle.try_next_source_event() {
        SourcePoll::Stream(EventAcceptance::Accepted(event)) => {
            if let EventBody::Frame(frame) = event.body {
                presented.push(frame.payload);
            }
        }
        _ => panic!("latest seek frame must reach consumer"),
    }
    assert_eq!(presented, vec![99]);
    // Duplicate capacity/ack не переотправляет admitted цель.
    lifecycle.notify_capacity_available();
    lifecycle.poll();
    assert_eq!(controls.borrow().commands.len(), 1);
}

#[test]
fn cancelling_preparation_and_retiring_leases_share_physical_budget_until_cleanup() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    controls.borrow_mut().delay_cancel = true;
    let first = host.prepare_source(plan, snapshot.clone(), clip).unwrap();
    let second = host.prepare_source(plan, snapshot.clone(), clip).unwrap();
    let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
    let capacity = lifecycle.physical_capacity();
    for _ in 0..100 {
        assert_eq!(
            lifecycle.prepare_source(plan, snapshot.clone(), clip),
            Err(InstallError::QueueFull)
        );
        lifecycle.poll();
        assert_eq!(capacity.occupied(), 2);
        assert_eq!(lifecycle.snapshot().cancelling, 2);
    }
    assert_eq!(controls.borrow().requests.len(), 2);
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Cancelled(
            MediaInstallCancellationCause::Superseded,
        ));
    for _ in 0..3 {
        lifecycle.poll();
    }
    assert_eq!(controls.borrow().requests.len(), 3); // automatic latest retry
    assert!(capacity.occupied() <= capacity.limit());
    assert_ne!(first.session, second.session);
    // Old terminal/cancellation нельзя считать освобождением нового слота.
    assert_eq!(capacity.occupied(), 2);
}

#[test]
fn installed_replacement_retirement_and_outstanding_leases_do_not_free_capacity() {
    let (mut lifecycle, controls, old, _) = running();
    let (snapshot, clip) = snapshot();
    let key = lifecycle
        .prepare_source(old.plan, snapshot.clone(), clip)
        .unwrap();
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Prepared);
    lifecycle.poll();
    controls
        .borrow_mut()
        .signals
        .push_back(InstallPoll::ReadyToCommit);
    lifecycle.poll();
    assert_eq!(lifecycle.authorize_install(key), ControlResult::Accepted);
    controls.borrow_mut().signals.push_back(installed(key, 18));
    lifecycle.poll();
    let new = lifecycle.current_source().unwrap();
    assert_ne!(old, new);
    controls.borrow_mut().leases = 1;
    controls.borrow_mut().shutdown_ready = true;
    let capacity = lifecycle.physical_capacity();
    assert_eq!(capacity.occupied(), 2);
    assert_eq!(
        lifecycle.prepare_source(old.plan, snapshot, clip),
        Err(InstallError::QueueFull)
    );
    for _ in 0..12 {
        lifecycle.poll();
    }
    assert_eq!(capacity.occupied(), 2);
    assert_eq!(lifecycle.snapshot().retiring, 1);
    controls.borrow_mut().leases = 0;
    for _ in 0..8 {
        lifecycle.poll();
    }
    assert_eq!(controls.borrow().requests.len(), 3);
    assert_eq!(capacity.occupied(), 2); // current + newest preparation
}

#[test]
fn external_physical_owner_survives_cancel_receipt_and_wakes_only_on_final_drop() {
    let (host, controls, plan, snapshot, clip) = make_host();
    let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
    controls.borrow_mut().retain_work = true;
    lifecycle
        .prepare_source(plan, snapshot.clone(), clip)
        .unwrap();
    lifecycle
        .prepare_source(plan, snapshot.clone(), clip)
        .unwrap();
    for _ in 0..100 {
        assert_eq!(
            lifecycle.prepare_source(plan, snapshot.clone(), clip),
            Err(InstallError::QueueFull)
        );
    }
    for _ in 0..12 {
        lifecycle.poll();
    }
    let capacity = lifecycle.physical_capacity();
    assert_eq!(lifecycle.snapshot().cancelling, 0);
    assert_eq!(capacity.occupied(), 2); // receipts terminal; external owners still live
    assert_eq!(controls.borrow().requests.len(), 2);
    controls.borrow_mut().physical_owners.pop(); // actual cleanup event
    let key = match lifecycle.poll() {
        LifecycleEvent::SourceRetry(Ok(key)) => key,
        _ => panic!("released physical capacity must admit latest source"),
    };
    assert_eq!(controls.borrow().requests.len(), 3);
    assert_eq!(capacity.occupied(), 2);
    controls
        .borrow_mut()
        .prepare
        .push_back(PreparationAction::Prepared);
    lifecycle.poll();
    controls
        .borrow_mut()
        .signals
        .push_back(InstallPoll::ReadyToCommit);
    lifecycle.poll();
    assert_eq!(lifecycle.authorize_install(key), ControlResult::Accepted);
    assert_eq!(
        lifecycle.authorize_install(key),
        ControlResult::AlreadyAuthorized
    );
    controls.borrow_mut().signals.push_back(installed(key, 19));
    lifecycle.poll();
    let source = lifecycle.current_source().unwrap();
    assert_eq!(source.session, key.session);
    controls
        .borrow_mut()
        .events
        .push_back(late_frame(source, 73));
    let presented = match lifecycle.try_next_source_event() {
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body: EventBody::Frame(frame),
            ..
        })) => frame.payload,
        _ => panic!("latest admitted source frame must reach presentation"),
    };
    assert_eq!(presented, 73);
    assert_eq!(capacity.occupied(), 2);
}

#[test]
fn fatal_disconnect_absent_and_noop_do_not_create_infinite_retry() {
    for failure in 0..3 {
        let (mut lifecycle, controls, source, _) = running();
        let command = CommandEnvelope {
            id: IdentitySequence::<CommandId>::default().issue().unwrap(),
            command: PlaybackCommand::Transport {
                source,
                action: player_core::ExactMediaTransportAction::SetPlaybackIntent {
                    intent: PlaybackIntent::StartPlaying,
                },
            },
        };
        let outcome = match failure {
            0 => SubmitOutcome::Absent,
            1 => SubmitOutcome::Disconnected(command),
            _ => SubmitOutcome::Fatal {
                command,
                error: PlayerError::new(PlayerErrorKind::RuntimeError, "fatal"),
            },
        };
        controls
            .borrow_mut()
            .submit_outcomes
            .push_back(outcome.clone());
        assert_eq!(lifecycle.try_submit_current(command), outcome);
        lifecycle.notify_capacity_available();
        for _ in 0..5 {
            lifecycle.poll();
        }
        assert_eq!(lifecycle.pending_command_count(), 0);
        assert!(controls.borrow().commands.is_empty());
    }
    let (mut lifecycle, _, source, _) = running();
    let command = CommandEnvelope {
        id: IdentitySequence::<CommandId>::default().issue().unwrap(),
        command: PlaybackCommand::ReleaseInstalled { source },
    };
    assert_eq!(
        lifecycle.try_submit_current(command),
        SubmitOutcome::Accepted
    );
    assert_eq!(lifecycle.try_submit_current(command), SubmitOutcome::NoOp);
}

#[test]
fn shutdown_and_release_progress_despite_full_command_queue_and_clear_latest() {
    let (mut lifecycle, controls, source, _) = running();
    let (snapshot, _) = snapshot();
    let command = seek(
        source,
        &snapshot,
        10,
        &mut IdentitySequence::default(),
        &mut SeekAcceptance::default(),
    );
    controls
        .borrow_mut()
        .submit_outcomes
        .push_back(SubmitOutcome::QueueFull(command));
    lifecycle.try_submit_current(command);
    controls
        .borrow_mut()
        .release_polls
        .push_back(ReleasePoll::SendError(
            player_core::PlayerWorkerSendError::Full,
        ));
    let (mut clock, mut output) = clock_output();
    lifecycle.shutdown(&mut clock, &mut output);
    for _ in 0..5 {
        lifecycle.poll();
    }
    assert_eq!(controls.borrow().shutdown_requests, 1);
    assert_eq!(lifecycle.pending_command_count(), 0);
    controls.borrow_mut().shutdown_ready = true;
    for _ in 0..10 {
        lifecycle.poll();
    }
    assert!(lifecycle.snapshot().terminal);
    assert_eq!(lifecycle.physical_capacity().occupied(), 0);
    assert!(controls.borrow().commands.is_empty());
}

#[test]
fn invalid_zero_budget_and_shared_permit_accounting_preserve_owner_state() {
    assert!(NonZeroUsize::new(0).is_none());
    let wake = Arc::new(Wake::default());
    let capacity = PhysicalCapacity::new(NonZeroUsize::MIN, wake.clone());
    let permit = capacity.try_reserve().unwrap();
    let owner = permit.clone();
    assert!(capacity.try_reserve().is_none());
    drop(permit);
    assert_eq!(capacity.occupied(), 1);
    assert_eq!(wake.0.load(Ordering::Relaxed), 0);
    drop(owner);
    assert_eq!(capacity.occupied(), 0);
    assert_eq!(wake.0.load(Ordering::Relaxed), 1);
    assert!(capacity.try_reserve().is_some());
}

#[test]
fn foreign_seek_cannot_erase_current_latest_target() {
    let (mut lifecycle, controls, source, _) = running();
    let (snapshot, _) = snapshot();
    let command = seek(
        source,
        &snapshot,
        10,
        &mut IdentitySequence::default(),
        &mut SeekAcceptance::default(),
    );
    controls
        .borrow_mut()
        .submit_outcomes
        .push_back(SubmitOutcome::QueueFull(command));
    lifecycle.try_submit_current(command);
    let PlaybackCommand::Seek { target, .. } = command.command else {
        unreachable!()
    };
    let foreign = CommandEnvelope {
        command: PlaybackCommand::Seek {
            source: SourceIdentity {
                media: MediaInstanceId::from_non_zero(NonZeroU64::new(999).unwrap()),
                ..source
            },
            target,
        },
        ..command
    };
    assert_eq!(lifecycle.try_submit_current(foreign), SubmitOutcome::Absent);
    assert_eq!(lifecycle.pending_command_count(), 1);
    lifecycle.notify_capacity_available();
    assert!(
        matches!(lifecycle.poll(), LifecycleEvent::CommandRetry { command: actual, outcome: SubmitOutcome::Accepted } if actual == command)
    );
}

#[test]
fn runtime_rejects_one_slot_without_mutating_installed_or_starting_work() {
    let shared = Shared::default();
    let host = PlaybackAdapter::new(
        Factory(shared.clone()),
        NonZeroUsize::MIN,
        Arc::new(Wake::default()),
    );
    assert!(matches!(
        PlaybackLifecycle::new(host),
        Err(CapacityConfigError::StagedReplacementNeedsTwoSlots)
    ));
    assert!(shared.borrow().requests.is_empty());
}

#[test]
fn repeated_queue_full_requires_another_capacity_event_and_keeps_both_intents() {
    let (mut lifecycle, controls, source, _) = running();
    let (snapshot, _) = snapshot();
    let mut ids = IdentitySequence::default();
    let command = seek(
        source,
        &snapshot,
        10,
        &mut ids,
        &mut SeekAcceptance::default(),
    );
    let transport = CommandEnvelope {
        id: ids.issue().unwrap(),
        command: PlaybackCommand::Transport {
            source,
            action: player_core::ExactMediaTransportAction::SetPlaybackIntent {
                intent: PlaybackIntent::StartPlaying,
            },
        },
    };
    for request in [command, transport] {
        controls
            .borrow_mut()
            .submit_outcomes
            .push_back(SubmitOutcome::QueueFull(request));
        lifecycle.try_submit_current(request);
    }
    lifecycle.notify_capacity_available();
    controls
        .borrow_mut()
        .submit_outcomes
        .push_back(SubmitOutcome::QueueFull(transport));
    assert!(matches!(
        lifecycle.poll(),
        LifecycleEvent::CommandRetry {
            outcome: SubmitOutcome::QueueFull(_),
            ..
        }
    ));
    for _ in 0..8 {
        assert!(matches!(lifecycle.poll(), LifecycleEvent::Idle));
    }
    assert_eq!(lifecycle.pending_command_count(), 2);
    lifecycle.notify_capacity_available();
    lifecycle.poll();
    lifecycle.poll();
    assert_eq!(controls.borrow().commands, vec![transport, command]);
    assert_eq!(lifecycle.pending_command_count(), 0);
}

#[test]
fn factory_queue_full_waits_for_notification_and_terminal_retry_error_stays_terminal() {
    let (host, controls, plan, snapshot, clip) = make_host();
    let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
    controls.borrow_mut().prepare_error = Some(InstallError::QueueFull);
    assert_eq!(
        lifecycle.prepare_source(plan, snapshot, clip),
        Err(InstallError::QueueFull)
    );
    for _ in 0..10 {
        assert!(matches!(lifecycle.poll(), LifecycleEvent::Idle));
    }
    assert_eq!(controls.borrow().requests.len(), 1);
    assert_eq!(lifecycle.physical_capacity().occupied(), 0);
    controls.borrow_mut().prepare_error = Some(InstallError::Disconnected);
    lifecycle.notify_capacity_available();
    assert!(matches!(
        lifecycle.poll(),
        LifecycleEvent::SourceRetry(Err(InstallError::Disconnected))
    ));
    lifecycle.notify_capacity_available();
    for _ in 0..10 {
        assert!(matches!(lifecycle.poll(), LifecycleEvent::Idle));
    }
    assert_eq!(controls.borrow().requests.len(), 2);
    assert_eq!(lifecycle.physical_capacity().occupied(), 0);
}

#[test]
fn matching_fatal_stream_clears_latest_commands_before_any_capacity_retry() {
    let (mut lifecycle, controls, source, _) = running();
    let (snapshot, _) = snapshot();
    let command = seek(
        source,
        &snapshot,
        10,
        &mut IdentitySequence::default(),
        &mut SeekAcceptance::default(),
    );
    controls
        .borrow_mut()
        .submit_outcomes
        .push_back(SubmitOutcome::QueueFull(command));
    lifecycle.try_submit_current(command);
    controls
        .borrow_mut()
        .events
        .push_back(PollEvent::Worker(WorkerEvent {
            plan: source.plan,
            session: source.session,
            body: WorkerEventBody::Terminal(StreamTerminal::Failed(PlayerError::new(
                PlayerErrorKind::RuntimeError,
                "fatal stream",
            ))),
        }));
    assert!(matches!(
        lifecycle.try_next_source_event(),
        SourcePoll::Worker(_)
    ));
    lifecycle.notify_capacity_available();
    lifecycle.poll();
    assert_eq!(lifecycle.pending_command_count(), 0);
    assert!(controls.borrow().commands.is_empty());
}
