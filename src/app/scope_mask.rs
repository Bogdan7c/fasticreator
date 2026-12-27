//! Маска из выделенного на приборе.
//!
//! Приборы могут показывать не ту картинку, которую получает открытая правка. Поэтому маска
//! ложится на ту правку, которая видит ровно измеренное: иначе выбралось бы другое место.
use super::EditorApp;
use crate::{
    editor::{DocumentChange, EditorAction, EditorCommand},
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::{BuiltInEffect, EffectTarget},
        ids::{ClipId, EffectId},
        mask::{MaskOwner, MaskParameter, MaskTemplate},
        project::{Clip, MaskEdit},
    },
    state::{effect_choice::ChosenEffect, scopes::PictureReading},
    workspace::scopes::Measured,
};
use media_engine::color_range::ColorRange;

const NO_CLIP: &str = "Select a clip with a picture first.";

/// Куда ляжет маска.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Receiver {
    Placed(EffectId),
    /// Новая коррекция на этом месте.
    New(EffectPlacement),
}

impl EditorApp {
    pub(super) fn follow_mask_wish(&mut self) {
        let Some(range) = self.state.scopes.mask_wish.take() else {
            return;
        };
        // Без клипа выделение на приборе остаётся: выбрать клип можно и после.
        let Some(clip) = self.masked_clip() else {
            self.state.notify(NO_CLIP);
            return;
        };
        let (id, receiver) = (clip.id(), self.receiver(clip));
        self.state.scopes.reading = PictureReading::None;
        // Коррекция и её маска отменяются вместе.
        self.apply_actions(vec![EditorAction::BeginGesture]);
        let effect = match receiver {
            Receiver::Placed(effect) => {
                self.state.reveal_effect(id, effect);
                Some(effect)
            }
            Receiver::New(placement) => self.add_correction(id, placement),
        };
        if let Some(effect) = effect {
            self.add_color_mask(id, effect, range);
        }
        self.apply_actions(vec![EditorAction::CommitGesture]);
    }

    fn masked_clip(&self) -> Option<&Clip> {
        let document = self.controller.document();
        let clip = document.sole_subject(self.state.selection().clips())?;
        clip.accepts_effects_on(EffectTarget::Picture)
            .then_some(clip)
    }

    fn receiver(&self, clip: &Clip) -> Receiver {
        match self.workspace.settings().scopes.measured {
            // Готовую картинку видит только правка, которая стоит последней.
            Measured::Result => Receiver::New(EffectPlacement::Last),
            Measured::Source => Receiver::New(EffectPlacement::First),
            Measured::BeforeCorrection => match self.state.effect_choice.of(clip) {
                Some(ChosenEffect::Placed(effect)) => Receiver::Placed(effect),
                Some(ChosenEffect::Offered) | None => Receiver::New(EffectPlacement::First),
            },
        }
    }

    fn add_correction(&mut self, clip: ClipId, placement: EffectPlacement) -> Option<EffectId> {
        let kind = EffectKind::from(BuiltInEffect::Correction);
        self.place_effect(clip, kind, placement)
    }

    fn add_color_mask(&mut self, clip: ClipId, effect: EffectId, range: ColorRange) {
        let owner = MaskOwner::Effect(effect);
        let document = self.controller.document();
        let Some(stack) = document.clip(clip).and_then(|clip| clip.masks_of(owner)) else {
            return;
        };
        let template = MaskTemplate::of_color(knobs(range)).joining(stack);
        let edit = MaskEdit::Add { owner, template };
        let done = self.carry_out(EditorCommand::EditClipMask { clip, edit });
        // Ручки новой маски открывает сама правка, а чужие приборы уступают ей кадр.
        if let Some(DocumentChange::MaskAdded { .. }) = done.as_ref().map(|done| done.change()) {
            self.state.color_hand.put_away();
            self.state.track_tool.close();
        }
    }
}

/// Ручки маски с тем же диапазоном: у документа проценты, у прибора доли.
fn knobs(range: ColorRange) -> [(MaskParameter, f32); 6] {
    let percent = |share: f32| (share * 100.0).round();
    let [weakest, strongest] = range.saturation.map(percent);
    let [darkest, brightest] = range.brightness.map(percent);
    [
        (MaskParameter::Hue, range.hue_degrees.round()),
        (MaskParameter::HueWidth, range.hue_width.round()),
        (MaskParameter::SaturationFrom, weakest),
        (MaskParameter::SaturationTo, strongest),
        (MaskParameter::BrightnessFrom, darkest),
        (MaskParameter::BrightnessTo, brightest),
    ]
}

#[cfg(test)]
#[path = "color_mask_tests.rs"]
mod tests;
