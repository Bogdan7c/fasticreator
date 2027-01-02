//! Что известно о свёрнутом окне без кадров: отсюда просьбе о записи отказывают сразу, не дожидаясь срока. Последнее слово не здесь: о многом система молчит, и видели ли окно на самом деле, доказывает
//! показанный кадр (`app::seen_sign`).
use super::super::EditorApp;
use egui::Context;

impl EditorApp {
    /// Человек нажал на кнопку в шапке окна. Wayland о свёрнутом не сообщает ничего, и, кроме этого нажатия, узнать там неоткуда.
    pub(in crate::app) const fn window_is_put_away(&mut self) {
        self.is_put_away = true;
    }

    /// Раз в кадр: окно могли и вернуть. Рисуется кадр, и клавиатура у окна — значит, оно перед человеком, что бы с ним ни делали раньше. Поспешит этот вывод на кадр — микрофона он не
    /// откроет: показ подписи доказывают отдельно.
    pub(in crate::app) fn follow_presence(&mut self, context: &Context) {
        if context.input(|input| input.focused) {
            self.is_put_away = false;
        }
    }

    /// Свёрнуто ли окно и не закрыто ли оно целиком другими. Не сказала об этом система — человека считают у окна.
    pub(in crate::app) fn is_out_of_sight(&self, context: &Context) -> bool {
        let told = context.input(|input| input.viewport().visible());
        told == Some(false) || self.is_put_away
    }
}
