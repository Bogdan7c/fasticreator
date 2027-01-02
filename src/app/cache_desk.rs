//! Работа впрок глазами окна: монтаж показывают службе `cache.prepare`, а что у неё вышло — человеку.
//!
//! Сами дела, их порядок и помощник — за службой ([`ahead`](crate::session::services::ahead)). Окно лишь рассказывает ей то, чего не знает никто другой: что на экране и что мешает.
use super::EditorApp;
use crate::session::services::ahead::turns::Answers;

impl EditorApp {
    /// Раз в кадр: показывает монтаж службам, которые готовят впрок, и рассказывает человеку, что готово.
    pub(super) fn follow_cache_making(&mut self) {
        let style = self
            .workspace
            .settings()
            .render_cache
            .style(&self.format_trials);
        let ahead = self.engine_ports.ahead().clone();
        // Планы прежнего проекта забывают раньше, чем покажут новый монтаж.
        ahead.opens(self.controller.project_turn());
        // Раньше самих вопросов: ответ мог бы прийти раньше, чем службы узнают, что им мешает.
        self.tell_obstacles();
        // Служба могла как раз досматривать монтаж, который собрала вместо окна: у всех планов он обязан быть один.
        let showing = ahead.showing();
        // Показывают монтаж вместе с ответами, по которым он собран.
        let answers = Answers::of(self.controller.knowledge());
        ahead.preparing.has_shown(answers);
        self.follow_proxies();
        self.follow_frames(style);
        self.follow_footage(style);
        drop(showing);
        self.show_edges();
        self.show_footage();
        self.show_readiness();
    }
}

#[cfg(test)]
#[path = "cache_desk_tests.rs"]
mod tests;
