//! Какие записи журнала говорят о беде: по ним рекордер сам закрепляет время вокруг неё.

use media_engine::journal as engine;
use recorder::{Reading, Signal, TriggerKind};
use trace::{Label, Level, Subsystem};

/// Расчёт физики сорвался. Пишет об этом сам расчёт, а метка стоит здесь: чёрный ящик лежит ниже него и о нём не знает.
pub(crate) static PHYSICS_FAILED: Label =
    Label::new(Subsystem::Physics, Level::Events, "physics.failed").with_values(&[
        "because",
        "done_steps",
        "steps",
    ]);

/// Порог кадра и рассинхрона берётся из настроек; остальное — беда самим своим появлением.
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
        // Память уже кончилась: порог в долях к байтам этой записи не подходит.
        signal(
            MemoryShortage,
            &gpu::journal::EXHAUSTED,
            Reading::Occurrence,
        ),
    ]
}
