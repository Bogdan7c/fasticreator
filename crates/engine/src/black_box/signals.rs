//! Какие записи журнала говорят о беде: по ним рекордер сам закрепляет время вокруг неё.

use crate::journal::PHYSICS_FAILED;
use media_engine::journal as engine;
use recorder::{Reading, Signal, TriggerKind};
use trace::Label;

/// Порог кадра, рассинхрона и видеопамяти берётся из настроек; остальное — беда самим своим появлением.
pub(super) fn table() -> Vec<Signal> {
    let signal = |kind, label: &'static Label, reading| Signal {
        kind,
        label,
        reading,
    };
    use TriggerKind::{DeviceLost, Error, LongFrame, MemoryShortage};
    vec![
        signal(LongFrame, &engine::LATE, Reading::Value("late_by")),
        signal(LongFrame, &engine::STUMBLED, Reading::Value("by")),
        signal(
            TriggerKind::Desynchronization,
            &engine::DRIFT,
            Reading::Value("by"),
        ),
        signal(DeviceLost, &gpu::journal::LOST, Reading::Occurrence),
        signal(DeviceLost, &engine::CARD_LOST, Reading::Occurrence),
        signal(Error, &engine::FAILED, Reading::Occurrence),
        signal(Error, &engine::EXPORT_FAILED, Reading::Occurrence),
        signal(Error, &gpu::journal::REFUSED, Reading::Occurrence),
        signal(Error, &PHYSICS_FAILED, Reading::Occurrence),
        signal(
            MemoryShortage,
            &gpu::journal::FILLED,
            Reading::Value("share"),
        ),
        // Память уже кончилась: ждать порога поздно.
        signal(
            MemoryShortage,
            &gpu::journal::EXHAUSTED,
            Reading::Occurrence,
        ),
    ]
}
