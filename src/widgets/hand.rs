//! Клавиши, с которыми щёлкнули.
use egui::{Event, InputState, Modifiers};

/// Какие клавиши были зажаты в момент щелчка. К концу кадра окна клавишу могли уже отпустить, и тогда
/// `input.modifiers` пуст: быстрый щелчок с Ctrl заменил бы выделение вместо того, чтобы его дополнить.
/// Если в этом кадре не щёлкали, отдаёт то, что зажато сейчас.
pub fn hand_modifiers(input: &InputState) -> Modifiers {
    let clicks = input.events.iter().rev();
    let mut clicks = clicks.filter_map(|event| match event {
        Event::PointerButton { modifiers, .. } => Some(*modifiers),
        _ => None,
    });
    clicks.next().unwrap_or(input.modifiers)
}
