//! Функциональная остановка installed session/output без frame requests.
use super::super::lifecycle::*;
use super::*;
use crate::playback::{
    audio::{
        AudioFormat, ChannelLayout, CommonAudioOutput, OutputTransport, fake::FakeAudioOutput,
    },
    clock::{ClockState, ProjectClock, SystemMonotonicTime},
    time::ProjectTime,
};
use player_core::{InstalledMediaReleaseOutcome, PlayerWorkerSendError};
use std::num::NonZeroU32;

pub(super) fn clock_output() -> (ProjectClock<SystemMonotonicTime>, FakeAudioOutput) {
    let clock =
        ProjectClock::new(Time::from_ticks(1_000_000), SystemMonotonicTime::default()).unwrap();
    let output = FakeAudioOutput::new(
        AudioFormat {
            sample_rate: NonZeroU32::new(48_000).unwrap(),
            layout: ChannelLayout::Stereo,
        },
        1024,
    );
    (clock, output)
}
pub(super) fn running() -> (
    PlaybackLifecycle<Factory>,
    Shared,
    SourceIdentity,
    InstallKey,
) {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    ready(&mut host, &controls, key);
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    controls.borrow_mut().signals.push_back(installed(key, 17));
    let source = match host.try_next_install() {
        HostEvent::Installed { source, .. } => source,
        _ => panic!("installed expected"),
    };
    (PlaybackLifecycle::new(host).unwrap(), controls, source, key)
}
fn next_plan(source: SourceIdentity) -> PlanIdentity {
    let mut generations = IdentitySequence::<PlanGeneration>::default();
    generations.issue().unwrap();
    PlanIdentity {
        generation: generations.issue().unwrap(),
        ..source.plan
    }
}
fn drain(lifecycle: &mut PlaybackLifecycle<Factory>, steps: usize) {
    for _ in 0..steps {
        lifecycle.poll();
    }
}
fn terminal(source: SourceIdentity, body: StreamTerminal) -> PollEvent<u8> {
    PollEvent::Worker(WorkerEvent {
        plan: source.plan,
        session: source.session,
        body: WorkerEventBody::Terminal(body),
    })
}
pub(super) fn late_frame(source: SourceIdentity, payload: u8) -> PollEvent<u8> {
    PollEvent::Event(PlaybackEvent {
        identity: StreamIdentity {
            source,
            seek: SeekEpoch::Initial,
        },
        body: EventBody::Frame(StreamFrame {
            sequence: IdentitySequence::<FrameSequence>::default()
                .issue()
                .unwrap(),
            timestamp: FrameTimestamp::Known(SourceTime::new(Time::from_ticks(0))),
            coverage: None,
            payload,
        }),
    })
}

#[test]
fn play_ack_then_empty_stops_output_and_original_session_without_frame_requests() {
    let (mut lifecycle, controls, source, key) = running();
    let (mut clock, mut output) = clock_output();
    clock.play().unwrap();
    output.set_transport(OutputTransport::Playing).unwrap();
    let id = IdentitySequence::<CommandId>::default().issue().unwrap();
    assert_eq!(
        lifecycle.try_submit_current(CommandEnvelope {
            id,
            command: PlaybackCommand::Transport {
                source,
                action: player_core::ExactMediaTransportAction::SetPlaybackIntent {
                    intent: PlaybackIntent::StartPlaying
                }
            }
        }),
        SubmitOutcome::Accepted
    );
    controls
        .borrow_mut()
        .events
        .push_back(PollEvent::Worker(WorkerEvent {
            plan: source.plan,
            session: source.session,
            body: WorkerEventBody::Ack {
                command: id,
                outcome: CommandOutcome::Transport(
                    player_core::ExactMediaTransportOutcome::Applied {
                        media_instance_id: source.media,
                    },
                ),
            },
        }));
    assert!(matches!(
        lifecycle.try_next_source_event(),
        SourcePoll::Worker(_)
    ));
    assert!(controls.borrow().playing);
    let report = lifecycle.replace_project(next_plan(source), &mut clock, &mut output);
    assert_eq!(
        report,
        StopReport {
            clock: Ok(()),
            audio: Ok(()),
            consumption: Ok(())
        }
    );
    assert_eq!(lifecycle.current_source(), None);
    assert_eq!(clock.snapshot().unwrap().state, ClockState::Paused);
    assert_eq!(output.transport(), OutputTransport::Stopped);
    drain(&mut lifecycle, 3);
    assert!(!controls.borrow().playing);
    assert_eq!(controls.borrow().releases[0].request_id, key.request);
    assert_eq!(
        controls.borrow().releases[0].media_instance_id,
        source.media
    );
    assert_eq!(controls.borrow().drops, 0); // timeout сохраняет owner
    controls.borrow_mut().shutdown_ready = true;
    drain(&mut lifecycle, 4);
    assert_eq!(controls.borrow().drops, 1);
    assert_eq!(lifecycle.snapshot().retiring, 0);
}

#[test]
fn shutdown_ack_timeout_late_frames_and_leases_do_not_release_owner_early() {
    let (mut lifecycle, controls, source, _) = running();
    let (mut clock, mut output) = clock_output();
    controls.borrow_mut().leases = 2;
    lifecycle.shutdown(&mut clock, &mut output);
    lifecycle.shutdown(&mut clock, &mut output);
    assert_eq!(lifecycle.release_installed(), None);
    controls
        .borrow_mut()
        .events
        .push_back(terminal(source, StreamTerminal::Shutdown));
    drain(&mut lifecycle, 8);
    assert!(!lifecycle.snapshot().terminal);
    assert_eq!(controls.borrow().drops, 0);
    assert_eq!(controls.borrow().releases.len(), 1);
    controls.borrow_mut().shutdown_ready = true;
    drain(&mut lifecycle, 3);
    assert_eq!(
        lifecycle.retirement_stage(source),
        Some(RetirementStage::WaitingForLeases)
    );
    controls
        .borrow_mut()
        .events
        .push_back(late_frame(source, 91));
    assert!(
        matches!(lifecycle.poll(), LifecycleEvent::DiscardedFrame { source: origin, result: Ok(()) } if origin == source)
    );
    assert_eq!(controls.borrow().discarded, vec![91]);
    controls.borrow_mut().leases = 0;
    drain(&mut lifecycle, 3);
    assert!(lifecycle.snapshot().terminal);
    assert_eq!(controls.borrow().drops, 1);
    lifecycle.shutdown(&mut clock, &mut output);
    drain(&mut lifecycle, 3);
    assert_eq!(controls.borrow().drops, 1);
}

#[test]
fn replacement_before_commit_cancels_candidate_and_delayed_authorized_commit_retires() {
    for authorized in [false, true] {
        let (mut host, controls, plan, snapshot, clip) = make_host();
        let key = prepare(&mut host, &controls, plan, snapshot, clip);
        ready(&mut host, &controls, key);
        if authorized {
            assert_eq!(host.authorize_install(key), ControlResult::Accepted);
        }
        controls.borrow_mut().delay_cancel = true;
        let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
        let (mut clock, mut output) = clock_output();
        let mut generations = IdentitySequence::<PlanGeneration>::default();
        generations.issue().unwrap();
        let new = PlanIdentity {
            generation: generations.issue().unwrap(),
            ..plan
        };
        lifecycle.replace_project(new, &mut clock, &mut output);
        assert_eq!(lifecycle.snapshot().cancelling, 1);
        drain(&mut lifecycle, 2);
        assert_eq!(lifecycle.snapshot().cancelling, 1);
        if authorized {
            controls.borrow_mut().signals.push_back(installed(key, 5));
        } else {
            controls
                .borrow_mut()
                .signals
                .push_back(InstallPoll::Completed(MediaInstallCompletion::Cancelled {
                    request_id: key.request,
                    cause: MediaInstallCancellationCause::Superseded,
                }));
        }
        controls.borrow_mut().shutdown_ready = true;
        drain(&mut lifecycle, 12);
        assert_eq!(lifecycle.current_source(), None);
        assert_eq!(lifecycle.snapshot().cancelling, 0);
        assert_eq!(lifecycle.snapshot().retiring, 0);
        assert_eq!(controls.borrow().drops, 1);
        assert_eq!(controls.borrow().releases.len(), usize::from(authorized));
    }
}

#[test]
fn absent_shutdown_is_terminal_and_rejects_new_install() {
    let (host, controls, plan, snapshot, clip) = make_host();
    let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
    let (mut clock, mut output) = clock_output();
    lifecycle.shutdown(&mut clock, &mut output);
    assert!(lifecycle.snapshot().terminal);
    assert!(lifecycle.prepare_source(plan, snapshot, clip).is_err());
    drain(&mut lifecycle, 3);
    assert_eq!(controls.borrow().releases.len(), 0);
}

#[test]
fn release_backpressure_retries_but_disconnect_and_fatal_are_not_shutdown_confirmation() {
    let (mut lifecycle, controls, source, _) = running();
    let failure = PlayerError::new(PlayerErrorKind::RuntimeError, "owner failure");
    controls.borrow_mut().release_polls.extend([
        ReleasePoll::SendError(PlayerWorkerSendError::Full),
        ReleasePoll::SendError(PlayerWorkerSendError::Disconnected),
    ]);
    lifecycle.release_installed();
    assert!(matches!(
        lifecycle.poll(),
        LifecycleEvent::Release {
            outcome: ReleasePoll::SendError(PlayerWorkerSendError::Full),
            ..
        }
    ));
    assert_eq!(
        lifecycle.retirement_stage(source),
        Some(RetirementStage::ShuttingDown)
    );
    controls
        .borrow_mut()
        .events
        .push_back(PollEvent::Fatal(failure.clone()));
    lifecycle.poll(); // control turn не зависит от непрерывного event stream
    assert!(
        matches!(lifecycle.poll(), LifecycleEvent::SourceFault { failure: SourceFailure::Fatal(error), .. } if error == failure)
    );
    drain(&mut lifecycle, 5);
    assert_eq!(
        lifecycle.retirement_stage(source),
        Some(RetirementStage::ShuttingDown)
    );
    assert_eq!(controls.borrow().drops, 0);
    controls.borrow_mut().shutdown_ready = true;
    drain(&mut lifecycle, 3);
    assert_eq!(controls.borrow().drops, 1);
}

#[test]
fn endless_old_frames_do_not_starve_release_and_shutdown() {
    let (mut lifecycle, controls, source, _) = running();
    lifecycle.release_installed();
    for payload in 0..20 {
        controls
            .borrow_mut()
            .events
            .push_back(late_frame(source, payload));
    }
    controls.borrow_mut().shutdown_ready = true;
    drain(&mut lifecycle, 8);
    assert_eq!(controls.borrow().releases.len(), 1);
    assert_eq!(controls.borrow().shutdown_requests, 1);
    assert_eq!(controls.borrow().drops, 0); // остаток очереди ещё возвращается
    drain(&mut lifecycle, 30);
    assert_eq!(controls.borrow().discarded, (0..20).collect::<Vec<_>>());
    assert_eq!(controls.borrow().drops, 1);
}

#[test]
fn replacement_accounts_final_audio_consumption_and_stopped_output_consumes_nothing() {
    let (mut lifecycle, _, source, _) = running();
    let (mut clock, mut output) = clock_output();
    let format = output.consumption().unwrap().format;
    let epoch = clock.use_audio(format).unwrap();
    output.start_epoch(epoch, format).unwrap();
    clock.play_audio(&mut output).unwrap();
    output.consume_output(48).unwrap();
    let report = lifecycle.replace_project(next_plan(source), &mut clock, &mut output);
    assert_eq!(report.consumption, Ok(()));
    let position = clock.snapshot().unwrap().position;
    assert_eq!(position, ProjectTime::new(Time::from_ticks(35_280)));
    output.consume_output(480).unwrap();
    assert_eq!(output.consumption().unwrap().consumed_frames, 48);
    assert_eq!(clock.poll_audio(&mut output).unwrap().position, position);
}

#[test]
fn pending_release_receipt_does_not_block_physical_shutdown() {
    let (mut lifecycle, controls, source, _) = running();
    controls.borrow_mut().release_polls.extend([
        ReleasePoll::Pending,
        ReleasePoll::Pending,
        ReleasePoll::ReceiptError(
            player_core::InstalledMediaReleaseReceiptError::MissingOwnerOutcome,
        ),
    ]);
    controls.borrow_mut().shutdown_ready = true;
    lifecycle.release_installed();
    drain(&mut lifecycle, 8);
    assert_eq!(controls.borrow().shutdown_requests, 1);
    assert_eq!(controls.borrow().drops, 1);
    assert_eq!(lifecycle.retirement_stage(source), None);
}

#[test]
fn successful_new_install_retires_replaced_owner_without_mutating_new_session_or_plan() {
    let (mut lifecycle, controls, old, _) = running();
    let (snapshot, clip) = snapshot();
    let before = (*snapshot).clone();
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
    controls.borrow_mut().signals.push_back(installed(key, 99));
    assert!(matches!(
        lifecycle.poll(),
        LifecycleEvent::Install(HostEvent::Installed { replaced: None, .. })
    ));
    let current = lifecycle.current_source().unwrap();
    assert_ne!(current, old);
    controls.borrow_mut().shutdown_ready = true;
    drain(&mut lifecycle, 8);
    assert_eq!(lifecycle.current_source(), Some(current));
    assert_eq!(lifecycle.snapshot().active, 1);
    assert_eq!(controls.borrow().releases[0].media_instance_id, old.media);
    assert_eq!(*snapshot, before);
}

#[test]
fn shutdown_cannot_be_terminal_while_audio_stop_failed() {
    let (host, _, _, _, _) = make_host();
    let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
    let (mut clock, mut output) = clock_output();
    output.set_transport(OutputTransport::Playing).unwrap();
    output.fail(crate::playback::audio::AudioError::Disconnected);
    lifecycle.shutdown(&mut clock, &mut output);
    assert!(!lifecycle.snapshot().terminal);
    assert_eq!(output.transport(), OutputTransport::Playing);
    output.recover();
    lifecycle.retry_stop(&mut clock, &mut output);
    assert_eq!(output.transport(), OutputTransport::Stopped);
    assert!(lifecycle.snapshot().terminal);
}

#[test]
fn source_eof_does_not_stop_project_and_project_eof_does() {
    let (mut lifecycle, controls, source, _) = running();
    let (mut clock, mut output) = clock_output();
    clock.play().unwrap();
    output.set_transport(OutputTransport::Playing).unwrap();
    controls
        .borrow_mut()
        .events
        .push_back(terminal(source, StreamTerminal::SourceEof));
    assert!(matches!(
        lifecycle.try_next_source_event(),
        SourcePoll::Worker(_)
    ));
    assert_eq!(clock.snapshot().unwrap().state, ClockState::Playing);
    assert_eq!(output.transport(), OutputTransport::Playing);
    assert_eq!(lifecycle.current_source(), Some(source));
    clock
        .seek(ProjectTime::new(Time::from_ticks(1_000_000)))
        .unwrap();
    let ended = ProjectEnded {
        plan: source.plan,
        position: clock.snapshot().unwrap().position,
    };
    assert!(
        lifecycle
            .project_ended(
                ProjectEnded {
                    plan: next_plan(source),
                    ..ended
                },
                &mut clock,
                &mut output
            )
            .is_err()
    );
    assert_eq!(output.transport(), OutputTransport::Playing);
    lifecycle
        .project_ended(ended, &mut clock, &mut output)
        .unwrap();
    assert_eq!(clock.snapshot().unwrap().state, ClockState::Ended);
    assert_eq!(output.transport(), OutputTransport::Stopped);
    assert_eq!(lifecycle.current_source(), None);
}

#[test]
fn audio_error_is_visible_without_hiding_worker_cleanup_and_repeated_stop_retries() {
    let (mut lifecycle, controls, source, _) = running();
    let (mut clock, mut output) = clock_output();
    output.fail(crate::playback::audio::AudioError::DeviceFailure);
    let report = lifecycle.replace_project(next_plan(source), &mut clock, &mut output);
    assert_eq!(
        report.audio,
        Err(crate::playback::audio::AudioError::DeviceFailure)
    );
    assert_eq!(lifecycle.current_source(), None);
    controls.borrow_mut().shutdown_ready = true;
    drain(&mut lifecycle, 5);
    assert_eq!(controls.borrow().drops, 1);
    output.recover();
    assert_eq!(
        lifecycle
            .replace_project(next_plan(source), &mut clock, &mut output)
            .audio,
        Ok(())
    );
    assert_eq!(output.transport(), OutputTransport::Stopped);
}

#[test]
fn release_outcomes_preserve_absent_stale_and_failed_without_false_terminal() {
    for outcome in [
        InstalledMediaReleaseOutcome::Absent,
        InstalledMediaReleaseOutcome::StaleInstance,
        InstalledMediaReleaseOutcome::Failed {
            error: PlayerError::new(PlayerErrorKind::RuntimeError, "release failed"),
        },
    ] {
        let (mut lifecycle, controls, source, _) = running();
        controls
            .borrow_mut()
            .release_polls
            .push_back(ReleasePoll::Outcome(outcome.clone()));
        lifecycle.release_installed();
        assert!(
            matches!(lifecycle.poll(), LifecycleEvent::Release { outcome: ReleasePoll::Outcome(actual), .. } if actual == outcome)
        );
        assert_eq!(
            lifecycle.retirement_stage(source),
            Some(RetirementStage::ShuttingDown)
        );
        assert_eq!(controls.borrow().drops, 0);
    }
}
