//! Порядок retry команд, завершение отложенной установки и stop-обязательство.
use super::super::lifecycle::*;
use super::lifecycle_tests::{clock_output, running};
use super::*;
use crate::playback::{
    audio::{CommonAudioOutput, OutputTransport},
    clock::ClockState,
    seek::SeekAcceptance,
    time::ProjectTime,
};
use player_core::{ExactMediaTransportAction, PlaybackIntent};

fn seek_command(
    source: SourceIdentity,
    snapshot: &PlaybackPlan,
    ids: &mut IdentitySequence<CommandId>,
) -> CommandEnvelope {
    let clip = snapshot
        .visual()
        .tracks()
        .iter()
        .flat_map(|t| t.clips())
        .find(|c| c.id() == source.clip)
        .unwrap();
    let target = SeekAcceptance::default()
        .request(clip, ProjectTime::new(Time::from_ticks(5)))
        .unwrap();
    CommandEnvelope {
        id: ids.issue().unwrap(),
        command: PlaybackCommand::Seek { source, target },
    }
}
fn play_command(source: SourceIdentity, ids: &mut IdentitySequence<CommandId>) -> CommandEnvelope {
    CommandEnvelope {
        id: ids.issue().unwrap(),
        command: PlaybackCommand::Transport {
            source,
            action: ExactMediaTransportAction::SetPlaybackIntent {
                intent: PlaybackIntent::StartPlaying,
            },
        },
    }
}

/// Seek(QueueFull) затем Play(QueueFull): после capacity wake сначала применяется seek,
/// иначе Play возобновил бы воспроизведение со старой позиции.
#[test]
fn queue_full_seek_is_retried_before_later_play() {
    let (mut lifecycle, controls, source, _) = running();
    let (snapshot, _) = snapshot();
    let mut ids = IdentitySequence::default();
    let seek = seek_command(source, &snapshot, &mut ids);
    let play = play_command(source, &mut ids);
    for command in [seek, play] {
        controls
            .borrow_mut()
            .submit_outcomes
            .push_back(SubmitOutcome::QueueFull(command));
        assert_eq!(
            lifecycle.try_submit_current(command),
            SubmitOutcome::QueueFull(command)
        );
    }
    assert_eq!(lifecycle.pending_command_count(), 2);
    controls.borrow_mut().commands.clear();
    lifecycle.notify_capacity_available();
    for _ in 0..2 {
        assert!(matches!(
            lifecycle.poll(),
            LifecycleEvent::CommandRetry {
                outcome: SubmitOutcome::Accepted,
                ..
            }
        ));
    }
    assert_eq!(controls.borrow().commands, vec![seek, play]);
}

/// Обратный порядок тоже сохраняется: Play(QueueFull), затем Seek(QueueFull).
#[test]
fn queue_full_play_then_seek_keeps_submission_order() {
    let (mut lifecycle, controls, source, _) = running();
    let (snapshot, _) = snapshot();
    let mut ids = IdentitySequence::default();
    let play = play_command(source, &mut ids);
    let seek = seek_command(source, &snapshot, &mut ids);
    for command in [play, seek] {
        controls
            .borrow_mut()
            .submit_outcomes
            .push_back(SubmitOutcome::QueueFull(command));
        lifecycle.try_submit_current(command);
    }
    controls.borrow_mut().commands.clear();
    lifecycle.notify_capacity_available();
    for _ in 0..2 {
        lifecycle.poll();
    }
    assert_eq!(controls.borrow().commands, vec![play, seek]);
}

/// project_ended отменяет и отложенную установку: после capacity wake source
/// для завершённого проекта не создаётся.
#[test]
fn project_end_discards_deferred_source_install() {
    let (host, controls, plan, snapshot, clip) = make_host();
    let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
    controls.borrow_mut().prepare_error = Some(InstallError::QueueFull);
    assert_eq!(
        lifecycle.prepare_source(plan, snapshot, clip),
        Err(InstallError::QueueFull)
    );
    let (mut clock, mut output) = clock_output();
    let end = ProjectTime::new(Time::from_ticks(1_000_000));
    clock.seek(end).unwrap();
    assert_eq!(clock.snapshot().unwrap().state, ClockState::Ended);
    lifecycle
        .project_ended(
            ProjectEnded {
                plan,
                position: end,
            },
            &mut clock,
            &mut output,
        )
        .unwrap();
    controls.borrow_mut().prepare_error = None;
    lifecycle.notify_capacity_available();
    for _ in 0..4 {
        assert!(matches!(lifecycle.poll(), LifecycleEvent::Idle));
    }
    assert_eq!(
        controls.borrow().requests.len(),
        1,
        "новая установка не стартовала"
    );
}

/// Сбой финального consumption сохраняет Stop-обязательство (как и сбой clock/audio).
#[test]
fn consumption_failure_keeps_stop_pending_until_recovered() {
    let (host, _, _, _, _) = make_host();
    let mut lifecycle = PlaybackLifecycle::new(host).unwrap();
    let (mut clock, mut output) = clock_output();
    let format = crate::playback::audio::AudioFormat {
        sample_rate: std::num::NonZeroU32::new(48_000).unwrap(),
        layout: crate::playback::audio::ChannelLayout::Stereo,
    };
    // Clock ждёт новую эпоху, а выход её ещё не стартовал: consumption -> StaleEpoch,
    // хотя set_transport(Stopped) проходит.
    let epoch = clock.use_audio(format).unwrap();
    let report = lifecycle.retry_stop(&mut clock, &mut output);
    assert_eq!(report.audio, Ok(()));
    assert!(report.consumption.is_err());
    assert!(lifecycle.snapshot().stop_pending);
    output.start_epoch(epoch, format).unwrap();
    output.set_transport(OutputTransport::Paused).unwrap();
    let report = lifecycle.retry_stop(&mut clock, &mut output);
    assert_eq!(report.consumption, Ok(()));
    assert!(!lifecycle.snapshot().stop_pending);
}

/// Cancel при ещё не принятом предыдущем control — ожидание, а не ошибка candidate:
/// нет Error-события, candidate сохранён, cancel уходит после освобождения control.
#[test]
fn cancel_waiting_for_previous_control_is_not_an_install_error() {
    let (mut host, controls, plan, snapshot, clip) = make_host();
    let key = prepare(&mut host, &controls, plan, snapshot, clip);
    ready(&mut host, &controls, key);
    controls.borrow_mut().cancel_error = Some(InstallError::ControlPending);
    host.cancel_install(key, MediaInstallCancellationCause::Superseded);
    assert!(matches!(host.try_next_install(), HostEvent::Idle));
    assert_eq!(host.candidate_count(), 1);
    assert_eq!(controls.borrow().cancelled, 0);
    // Control освободился: следующий poll отправляет cancel.
    host.try_next_install();
    assert_eq!(controls.borrow().cancelled, 1);
}
