//! Нейтральные часы presentation. Источник времени принадлежит composition layer.
use crate::PlayerResult;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Продвижение source-time определяется внешним владельцем, а не worker tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentationClockState {
    Advancing,
    Frozen,
}

/// Измеренная absolute source position; это не requested seek и не frame PTS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentationClockPosition {
    pub source_position: Duration,
    pub state: PresentationClockState,
}

/// Будущая цель при frozen clock не превращается в timeout/spin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourcePresentationDeadline {
    /// Цель уже наступила; skip late frame остаётся ответственностью scheduler.
    Due,
    /// Wall delay до цели, без локального rate worker-а.
    After(Duration),
    /// Будущее время неизвестно до resume/consumption внешнего владельца.
    Frozen,
    /// Цель находится вне диапазона, обслуживаемого внешними часами.
    OutsideClockRange,
}

/// Read-only boundary. Ошибка запрещает fallback на самостоятельные часы.
/// Реализация синхронизирует чтение общего владельца; команды транспорта сюда не входят.
pub trait ExternalPresentationClock: Send + Sync {
    /// observed_at — контекст worker-а; owner вправе использовать свой clock origin.
    fn position_at(&self, observed_at: Instant) -> PlayerResult<PresentationClockPosition>;
    /// Прогноз не запускает frozen clock и не угадывает audio consumption.
    fn position_after_wall_delay(
        &self,
        observed_at: Instant,
        delay: Duration,
    ) -> PlayerResult<Duration>;
    /// Absolute source target; ошибка/вне диапазона не схлопываются в Due.
    fn deadline(
        &self,
        observed_at: Instant,
        source_target: Duration,
    ) -> PlayerResult<SourcePresentationDeadline>;
}

/// Режим выбирается при сборке session и переживает замену media pipeline.
#[derive(Clone, Default)]
pub enum PresentationClockMode {
    #[default]
    InternalStandalone,
    External(Arc<dyn ExternalPresentationClock>),
    /// Явно отсутствующий внешний ресурс: ошибка, а не разрешение внутреннего clock.
    ExternalUnavailable,
}
impl std::fmt::Debug for PresentationClockMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InternalStandalone => "InternalStandalone",
            Self::External(_) => "External",
            Self::ExternalUnavailable => "ExternalUnavailable",
        })
    }
}
