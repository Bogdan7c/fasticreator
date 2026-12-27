//! Чтение, в котором клипы показаны не так, как в документе: под мышью, для выбора предмета, для правки маски.
//!
//! Это не правка, а взгляд: в документ такое чтение не возвращается, и связи клипов ему не помеха.
use super::Project;
use crate::model::{
    ids::ClipId,
    knowledge::Knowledge,
    mask::{MaskStack, MaskTemplate},
    motion::{ClipMotions, Motion, MotionKind},
    time::Time,
};

impl Project {
    /// Движения под мышью: у каждого названного клипа остаётся одно, и оно опережает плеер на названное время.
    #[must_use]
    pub fn auditioning<'a>(
        &self,
        parts: impl IntoIterator<Item = &'a (ClipId, MotionKind, Time)>,
        knowledge: &Knowledge,
    ) -> Self {
        let mut shown = self.clone();
        for (clip, kind, ahead) in parts {
            let kind = shown.suited_to_frame(*clip, kind.clone(), knowledge);
            let motion = Motion::new(shown.ids.motion(), kind);
            // Запертый клип остаётся прежним: у него и меню закрыто.
            if let Ok(clip) = shown.editable_clip_mut(*clip) {
                clip.motions = ClipMotions::shown_ahead(motion, *ahead);
            }
        }
        shown.tie_together(knowledge);
        shown
    }

    /// Клипы `unmasked` целиком, без их собственных масок, а клип `hidden` спрятан.
    #[must_use]
    pub fn unmasked(
        &self,
        unmasked: &[ClipId],
        hidden: Option<ClipId>,
        knowledge: &Knowledge,
    ) -> Self {
        let mut shown = self.clone();
        for clip in unmasked {
            if let Some(clip) = shown.clip_mut(*clip) {
                clip.masks = MaskStack::default();
            }
        }
        if let Some(clip) = hidden.and_then(|clip| shown.clip_mut(clip)) {
            clip.enabled = false;
        }
        shown.tie_together(knowledge);
        shown
    }

    /// Спрятанное масками клипа проступает. `share` — насколько его видно, от нуля до единицы.
    #[must_use]
    pub fn revealing(&self, clip: ClipId, share: f32, knowledge: &Knowledge) -> Self {
        let mut shown = self.clone();
        // Документ этого номера не увидит, но спутать новую маску с соседней нельзя и в показе.
        let mask = shown.ids.mask();
        if let Some(clip) = shown.clip_mut(clip) {
            clip.masks.add(mask, MaskTemplate::whole_picture(share));
        }
        shown.tie_together(knowledge);
        shown
    }
}
