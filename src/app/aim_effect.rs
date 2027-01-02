//! Эффект, брошенный на картинку: на лице он едет за лицом, на предмете обрезан по его силуэту, а мимо них достаётся
//! всему клипу.
use super::EditorApp;
use crate::{
    library::CreativeEntry,
    model::{
        ids::{ClipId, EffectId},
        time::Time,
    },
    session::services::objects::aim::attach::Dropped,
    state::aim::Hand,
};

const NO_CLIP: &str = "Drop it on a clip.";

/// Куда и что бросили: по этому брошенное ограничат, когда оно встанет.
#[derive(Debug, Clone)]
pub(super) struct DroppedTable {
    clip: ClipId,
    hand: Hand,
    moment: Time,
}

impl EditorApp {
    /// Кладёт эффект на клип под рукой. Чем его ограничить, решится, когда о точке всё узнают.
    pub(super) fn drop_effect(&mut self, entry: CreativeEntry, hand: Hand) {
        let moment = self.shown_moment();
        let under =
            self.controller
                .document()
                .picture_under(moment, hand.at, self.controller.knowledge());
        let Some(clip) = under else {
            self.state.notify(NO_CLIP);
            return;
        };
        let dropped = DroppedTable { clip, hand, moment };
        let destination = self.drop_destination(clip);
        // Таблицу сначала прочтут, и встанет она позже.
        if let CreativeEntry::Lut(key) = entry {
            return self.put_library_lut(key, destination, Some(dropped));
        }
        // На запертую дорожку или из пропавшего файла эффект не встал, и об этом уже сказано.
        if let Some(effect) = self.put_effect(entry, destination) {
            self.follow_dropped(effect, dropped);
        }
    }

    /// Брошенный эффект встал на клип: открывает его ручки и ждёт, чем его ограничить.
    pub(super) fn follow_dropped(&mut self, effect: EffectId, dropped: DroppedTable) {
        let DroppedTable { clip, hand, moment } = dropped;
        // Ручки брошенного — сразу в инспекторе, и Delete о нём. Пока таблицу читали, могли выбрать другое.
        if !self.answers_late() {
            self.reveal_placed(clip, effect);
        }
        self.attach(Dropped::Effect { clip, effect }, hand, moment);
    }

    /// Открывает ручки эффекта, который встал на клип. Клип выбирает, только когда он не выделен: среди выделенных выделение
    /// не сбивают — вместе с картинкой бывает выбран её звук, а эффект бросают и на несколько клипов разом.
    pub(super) fn reveal_placed(&mut self, clip: ClipId, effect: EffectId) {
        if !self.state.is_clip_selected(clip) {
            self.state.select_clip(clip);
        }
        self.state.reveal_effect(clip, effect);
    }
}

#[cfg(test)]
#[path = "aim_effect_tests.rs"]
mod tests;
