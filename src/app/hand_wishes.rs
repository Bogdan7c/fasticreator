//! Один шаг после панелей: всё, что человек в этом кадре нажал, отпустил или обвёл, уходит исполнителю здесь же.
//!
//! Панели лишь записывают, чего человек хочет. Исполняют это владельцы, и большинство из них стоит в кадре раньше панелей: оставь им записанное до следующего кадра — и
//! нажатие перед самым сворачиванием пролежало бы до разворачивания окна. Новое такое «хочу» вписывают сюда, а не в покадровый шаг владельца.

use super::EditorApp;
use egui::Context;

impl EditorApp {
    /// Отдаёт исполнителям всё, что приняли панели этого кадра. Порядок вызовов неважен: это разные инструменты, и за кадр человек жмёт один.
    pub(super) fn send_off_hand_wishes(&mut self, context: &Context) {
        self.send_compare_wish();
        self.place_released_cargo();
        self.search_drawn_box();
        self.follow_curve_requests();
        // Эти инструменты берут выбор вместе с тем, что нашли под рукой, поэтому их шаг повторяют целиком — и только когда есть что брать.
        if self.state.track_tool.surfaces.is_choosing() {
            self.follow_surfaces(context);
        }
        if self.state.mask_tool.search.is_choosing() {
            self.search_under_hand(context);
        }
        if self.state.mask_tool.fixing.has_done() {
            self.follow_object_fixes();
        }
    }
}
