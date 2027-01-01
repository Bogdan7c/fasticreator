//! Что известно о свёрнутом окне без кадров: отсюда просьбе о записи отказывают сразу, не дожидаясь срока. Последнее слово не здесь: о многом система молчит, и видели ли окно на самом деле, доказывает
//! показанный кадр (`app::seen_sign`).
use super::super::EditorApp;
use egui::Context;

/// Человек свернул окно нашей кнопкой. Wayland о свёрнутом не сообщает ничего, и, кроме этого нажатия, узнать там неоткуда.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::app) enum PutAway {
    #[default]
    No,
    /// Свернуть попросили, а клавиатура ещё наша.
    Asked,
    /// Клавиатура ушла. Вернётся она вместе с окном.
    Gone,
}

impl PutAway {
    const fn after(self, is_focused: bool) -> Self {
        match (self, is_focused) {
            (Self::Asked, false) => Self::Gone,
            (Self::Gone, true) => Self::No,
            (own, _) => own,
        }
    }
}

impl EditorApp {
    /// Человек нажал на кнопку в шапке окна.
    pub(in crate::app) const fn window_is_put_away(&mut self) {
        self.put_away = PutAway::Asked;
    }

    /// Раз в кадр: окно могли и вернуть.
    pub(in crate::app) fn follow_presence(&mut self, context: &Context) {
        let is_focused = context.input(|input| input.focused);
        self.put_away = self.put_away.after(is_focused);
    }

    /// Свёрнуто ли окно и не закрыто ли оно целиком другими. Не сказала об этом система — человека считают у окна.
    pub(super) fn is_out_of_sight(&self, context: &Context) -> bool {
        let told = context.input(|input| input.viewport().visible());
        told == Some(false) || self.put_away != PutAway::No
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Свернули кнопкой — окна нет, пока к нему не вернулась клавиатура. Пока она ещё не ушла, возвращаться ей неоткуда.
    #[test]
    fn a_window_put_away_by_the_button_comes_back_with_the_keyboard() {
        let mut now = PutAway::No;
        for is_focused in [true, false, true] {
            now = now.after(is_focused);
            assert_eq!(now, PutAway::No);
        }
        now = PutAway::Asked.after(true);
        assert_eq!(now, PutAway::Asked);
        now = now.after(false);
        assert_eq!(now.after(false), PutAway::Gone);
        assert_eq!(now.after(true), PutAway::No);
    }
}
