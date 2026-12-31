//! Физика просмотра сорвалась: предметы стоят там, где их застал отказ, и человеку надо сказать почему.
//!
//! Плеер от этого не встаёт, поэтому по картинке не понять, замысел это или беда. Подробности — на странице Diagnostics.
use super::EditorApp;

const STOPPED: &str =
    "The physics could not be calculated, so objects stand still. See Settings › Diagnostics.";

impl EditorApp {
    /// Говорит о каждом сбое один раз, сколько бы кадров и чужих правок он ни пережил. Пока правку ведут рукой, миры сменяются каждый кадр:
    /// скажут о том, который останется.
    pub(super) fn tell_broken_physics(&mut self) {
        if self.controller.gesture_active() || self.preview.is_some() {
            return;
        }
        // Сорваться могло сразу несколько миров, а строка внизу окна одна.
        let (mut is_broken, mut has_news) = (false, false);
        for number in self.playback.physics_breaks() {
            is_broken = true;
            has_news |= self.told_breaks.insert(number);
        }
        if has_news {
            self.state.notify(STOPPED);
        } else if !is_broken
            && self.state.shows_notice(STOPPED)
            && self.playback.is_physics_counted()
        {
            // Пока новый расчёт идёт, неизвестно, удался ли он, и старая строка ещё верна.
            self.state.withdraw_notice(STOPPED);
        }
    }
}
