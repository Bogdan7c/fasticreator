//! Движение руки, меняющее настройки: одна подпись операции на всю протяжку.
use egui::{PointerButton, PointerState};
use kernel::Cause;

const BUTTONS: [PointerButton; 5] = [
    PointerButton::Primary,
    PointerButton::Secondary,
    PointerButton::Middle,
    PointerButton::Extra1,
    PointerButton::Extra2,
];

/// Кнопка, которой начато движение, и подпись, выданная на него.
#[derive(Default)]
pub(super) struct SettingsHand {
    button: Option<PointerButton>,
    /// `None` — за это движение настройки ещё не меняли.
    pub(super) cause: Option<Cause>,
}

impl SettingsHand {
    /// Начало кадра: идёт ли прежнее движение.
    pub(super) fn follow(&mut self, pointer: &PointerState) {
        // В кадре, где кнопку отпустили, приходит последнее значение того же движения.
        let goes_on = self.button.is_some_and(|button| {
            let is_held = pointer.button_down(button) || pointer.button_released(button);
            is_held && !pointer.button_pressed(button)
        });
        if goes_on {
            return;
        }
        // Щелчок целиком умещается в один кадр: кнопка уже отпущена, а движение было.
        let mut all = BUTTONS.into_iter();
        let button =
            all.find(|button| pointer.button_down(*button) || pointer.button_released(*button));
        *self = Self {
            button,
            cause: None,
        };
    }
}
