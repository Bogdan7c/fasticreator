//! Политика реакции на кадр, пропущенный до submit. Чистая логика без GPU:
//! renderer сообщает причину, а решение «ждать/повторять/падать» принимает host.
use render_wgpu_shell::RenderFrameDropReason;
use std::time::Duration;

/// Что host делает после пропущенного кадра.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropAction {
    /// Повтор бессмыслен, пока окно не изменится (показано, изменён размер):
    /// таймер не заводим, redraw придёт от события окна.
    WaitForWindowEvent,
    /// Временный отказ surface: повторить кадр через задержку.
    RetryAfter(Duration),
    /// Отказ держится дольше бюджета: восстановление не удалось.
    Fatal {
        reason: RenderFrameDropReason,
        consecutive_failures: u32,
    },
}

/// Решение вместе с признаком «стоит ли сообщить пользователю».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DropDecision {
    pub(super) action: DropAction,
    /// `true` только когда причина изменилась с прошлого сообщения:
    /// иначе каждый повтор спамил бы stderr.
    pub(super) should_report: bool,
}

/// Владеет счётчиком подряд идущих отказов и последней сообщённой причиной.
#[derive(Debug)]
pub(super) struct DroppedFramePolicy {
    retry_delay: Duration,
    max_consecutive_failures: u32,
    consecutive_failures: u32,
    last_reported: Option<RenderFrameDropReason>,
}

impl DroppedFramePolicy {
    pub(super) fn new(retry_delay: Duration, max_consecutive_failures: u32) -> Self {
        Self {
            retry_delay,
            max_consecutive_failures,
            consecutive_failures: 0,
            last_reported: None,
        }
    }

    /// Учитывает пропущенный кадр и возвращает решение.
    pub(super) fn on_dropped(&mut self, reason: RenderFrameDropReason) -> DropDecision {
        let should_report = self.last_reported != Some(reason);
        self.last_reported = Some(reason);
        let action = match reason {
            // Ожидаемые состояния окна, а не отказ GPU: счётчик отказов сбрасывается.
            RenderFrameDropReason::ZeroSizedTarget | RenderFrameDropReason::SurfaceOccluded => {
                self.consecutive_failures = 0;
                DropAction::WaitForWindowEvent
            }
            // Остальное — отказ получения surface; терпим ограниченное число подряд.
            RenderFrameDropReason::SurfaceTimeout
            | RenderFrameDropReason::SurfaceLost
            | RenderFrameDropReason::SurfaceValidation
            | RenderFrameDropReason::SurfaceOutdatedRecoveryFailed => {
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                if self.consecutive_failures >= self.max_consecutive_failures {
                    DropAction::Fatal {
                        reason,
                        consecutive_failures: self.consecutive_failures,
                    }
                } else {
                    DropAction::RetryAfter(self.retry_delay)
                }
            }
        };
        DropDecision {
            action,
            should_report,
        }
    }

    /// Успешный submit возвращает политику в исходное состояние:
    /// следующий отказ снова будет сообщён.
    pub(super) fn on_submitted(&mut self) {
        self.consecutive_failures = 0;
        self.last_reported = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Duration = Duration::from_millis(16);

    fn policy(limit: u32) -> DroppedFramePolicy {
        DroppedFramePolicy::new(DELAY, limit)
    }

    #[test]
    fn occluded_waits_for_event_without_retry_timer_or_failure_budget() {
        let mut policy = policy(2);
        for _ in 0..10 {
            let decision = policy.on_dropped(RenderFrameDropReason::SurfaceOccluded);
            assert_eq!(decision.action, DropAction::WaitForWindowEvent);
        }
    }

    #[test]
    fn transient_failure_retries_then_escalates_to_fatal_at_limit() {
        let mut policy = policy(3);
        assert_eq!(
            policy.on_dropped(RenderFrameDropReason::SurfaceLost).action,
            DropAction::RetryAfter(DELAY)
        );
        assert_eq!(
            policy.on_dropped(RenderFrameDropReason::SurfaceLost).action,
            DropAction::RetryAfter(DELAY)
        );
        assert_eq!(
            policy.on_dropped(RenderFrameDropReason::SurfaceLost).action,
            DropAction::Fatal {
                reason: RenderFrameDropReason::SurfaceLost,
                consecutive_failures: 3
            }
        );
    }

    #[test]
    fn reason_is_reported_once_until_it_changes() {
        let mut policy = policy(100);
        assert!(
            policy
                .on_dropped(RenderFrameDropReason::SurfaceTimeout)
                .should_report
        );
        assert!(
            !policy
                .on_dropped(RenderFrameDropReason::SurfaceTimeout)
                .should_report
        );
        assert!(
            policy
                .on_dropped(RenderFrameDropReason::SurfaceLost)
                .should_report
        );
    }

    #[test]
    fn submit_and_occlusion_reset_the_failure_budget() {
        let mut policy = policy(2);
        policy.on_dropped(RenderFrameDropReason::SurfaceLost);
        policy.on_submitted();
        // После успешного кадра отказ снова первый, а причина сообщается заново.
        let decision = policy.on_dropped(RenderFrameDropReason::SurfaceLost);
        assert_eq!(decision.action, DropAction::RetryAfter(DELAY));
        assert!(decision.should_report);
        // Окклюзия между отказами тоже обнуляет серию.
        policy.on_dropped(RenderFrameDropReason::SurfaceOccluded);
        assert_eq!(
            policy.on_dropped(RenderFrameDropReason::SurfaceLost).action,
            DropAction::RetryAfter(DELAY)
        );
    }

    #[test]
    fn zero_sized_target_waits_for_resize() {
        let mut policy = policy(1);
        assert_eq!(
            policy
                .on_dropped(RenderFrameDropReason::ZeroSizedTarget)
                .action,
            DropAction::WaitForWindowEvent
        );
    }
}
