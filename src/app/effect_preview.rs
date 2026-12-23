//! Эффект под мышью: что именно показать в просмотре. Документ и история о нём не знают.
use super::EditorApp;
use crate::{
    model::{creative::EffectKind, effects::EffectTarget},
    ui::inspector::{LivePreview, PreviewPlace},
};

impl EditorApp {
    /// Показ для плитки, на которой стоит мышь. Просьба действует один кадр окна.
    pub(super) fn take_effect_preview(&mut self) -> Option<LivePreview> {
        let effect = self.state.effects.effect(self.hovered_effect.take()?)?;
        Some(LivePreview::NewEffect {
            effect: EffectKind::from(effect),
            place: self.preview_place(),
        })
    }

    /// Выделенный клип, если он сейчас в кадре и его можно менять. Иначе эффект виден на всей
    /// картинке: мышь спрашивает, как он выглядит, а не куда ляжет.
    fn preview_place(&self) -> PreviewPlace {
        let document = self.controller.document();
        let at = document.shown_time(self.state.player.playhead());
        let selected = self.state.selection().clips();
        let receiver = document.effect_receiver(selected, EffectTarget::Picture);
        let mut open = document.tracks().iter().filter(|track| !track.locked());
        let is_shown = receiver.is_some_and(|id| {
            open.any(|track| {
                let mut clips = track.clips().iter();
                clips.any(|clip| clip.id() == id && (clip.start()..clip.end()).contains(&at))
            })
        });
        receiver
            .filter(|_| is_shown)
            .map_or(PreviewPlace::WholePicture, PreviewPlace::Clip)
    }
}

#[cfg(test)]
#[path = "effect_preview_tests.rs"]
mod tests;
