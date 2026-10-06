use super::*;
use crate::{
    ExternalPresentationClock, PresentationClockMode, PresentationClockPosition,
    PresentationClockState, SourcePresentationDeadline,
};
use std::sync::atomic::{AtomicU64, Ordering};
struct FrozenClock(Arc<AtomicU64>);
impl ExternalPresentationClock for FrozenClock {
    fn position_at(&self, _: Instant) -> PlayerResult<PresentationClockPosition> {
        Ok(PresentationClockPosition {
            source_position: Duration::from_millis(self.0.load(Ordering::SeqCst)),
            state: PresentationClockState::Frozen,
        })
    }
    fn position_after_wall_delay(&self, now: Instant, _: Duration) -> PlayerResult<Duration> {
        Ok(self.position_at(now)?.source_position)
    }
    fn deadline(&self, now: Instant, target: Duration) -> PlayerResult<SourcePresentationDeadline> {
        Ok(if target <= self.position_at(now)?.source_position {
            SourcePresentationDeadline::Due
        } else {
            SourcePresentationDeadline::Frozen
        })
    }
}
#[test]
fn clock_notification_wakes_real_worker_and_publishes_position_without_seek() {
    let position = Arc::new(AtomicU64::new(1000));
    let mut config = worker_config_for_tests();
    config.presentation_clock =
        PresentationClockMode::External(Arc::new(FrozenClock(position.clone())));
    let mut worker = PlayerWorker::spawn(config).unwrap();
    let sender = worker.command_sender();
    sender.notify_presentation_clock_changed().unwrap();
    let first = wait_for_snapshot(&mut worker, |snapshot| {
        snapshot.current_position == Duration::from_secs(1)
    });
    position.store(5000, Ordering::SeqCst);
    sender.notify_presentation_clock_changed().unwrap();
    let second = wait_for_snapshot(&mut worker, |snapshot| {
        snapshot.current_position == Duration::from_secs(5)
    });
    assert_eq!(first.playback_state, second.playback_state);
    assert_eq!(first.media_instance_id, second.media_instance_id);
    worker.shutdown().unwrap();
    assert_eq!(
        sender.notify_presentation_clock_changed(),
        Err(PlayerWorkerSendError::Disconnected)
    );
}
#[test]
fn clock_notifications_preserve_queue_full_disconnect_and_standalone_state() {
    let (sender, receiver) = command_sender_for_tests();
    for _ in 0..COMMAND_CHANNEL_CAPACITY {
        sender.notify_presentation_clock_changed().unwrap();
    }
    assert_eq!(
        sender.notify_presentation_clock_changed(),
        Err(PlayerWorkerSendError::Full)
    );
    assert!(matches!(
        receiver.recv().unwrap(),
        WorkerCommand::PresentationClockChanged
    ));
    sender.notify_presentation_clock_changed().unwrap();
    drop(receiver);
    assert_eq!(
        sender.notify_presentation_clock_changed(),
        Err(PlayerWorkerSendError::Disconnected)
    );
    let mut runtime = runtime_for_tests(Instant::now());
    let before = runtime.session.snapshot().clone();
    runtime.handle_worker_command(WorkerCommand::PresentationClockChanged);
    assert_eq!(
        runtime.session.snapshot().current_position,
        before.current_position
    );
    assert_eq!(
        runtime.session.snapshot().playback_state,
        before.playback_state
    );
}
