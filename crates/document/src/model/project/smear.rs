//! Смаз движения у клипа: настройка и вопрос, есть ли чему смазываться.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{
    ids::ClipId,
    keyframe::StyleParameter,
    motion::{MotionKind, Pose, Subject},
    motion_blur::ClipBlur,
    shape::ShapeKnob,
    text::TextParameter,
};

/// Меняет ли ручка место, размер или край картинки.
const fn moves_picture(parameter: StyleParameter) -> bool {
    match parameter {
        StyleParameter::PositionX
        | StyleParameter::PositionY
        | StyleParameter::Scale
        | StyleParameter::ScaleY
        | StyleParameter::Rotation
        | StyleParameter::CropLeft
        | StyleParameter::CropRight
        | StyleParameter::CropTop
        | StyleParameter::CropBottom => true,
        StyleParameter::Opacity | StyleParameter::Volume => false,
    }
}

/// Сдвигает ли движение что-нибудь: растворение и размытие на месте смаза не дают.
fn moves_something(kind: &MotionKind) -> bool {
    match kind {
        MotionKind::Move { movement, .. } => {
            let at_rest = Pose {
                blur: movement.pose.blur,
                opacity: movement.pose.opacity,
                drawn: movement.pose.drawn,
                ..Pose::REST
            };
            movement.pose != at_rest
        }
        MotionKind::Cycle(_) | MotionKind::Travel(_) => true,
        MotionKind::Join { .. } => false,
    }
}

impl Clip {
    pub const fn blur(&self) -> ClipBlur {
        self.blur
    }

    /// Движется ли клип по кадру сам: ключами, связью, движением или вслед за предметом. То, что
    /// движется внутри видео, сюда не входит: его смазала камера.
    pub fn moves_on_screen(&self) -> bool {
        if self.simulation().is_some() {
            // Снежинки летят и тогда, когда клип стоит.
            return true;
        }
        if !matches!(
            self.motion_subject(),
            Some(Subject::Picture | Subject::Drawing | Subject::Graphic | Subject::Letters)
        ) {
            return false;
        }
        let keys = self.keyframes();
        let mut style = StyleParameter::ALL.into_iter();
        let letters = [
            TextParameter::Size,
            TextParameter::LetterSpacing,
            TextParameter::LineSpacing,
        ];
        self.follow().is_some()
            || self.belonging().is_some()
            || self.pins.keyframes().changes_over_time()
            || self
                .physics()
                .is_some_and(|own| own.role().falls() || self.tether().is_some())
            || self
                .copies()
                .is_some_and(|copies| copies.keyframes().changes_over_time())
            || style.any(|parameter| moves_picture(parameter) && keys.drives(parameter))
            || self.text_presentation().is_some_and(|text| {
                let mut moving = text.keyframes().moving();
                moving.any(|parameter| letters.contains(&parameter))
            })
            || self.shape().is_some_and(|shape| {
                let place = ShapeKnob::SIZE.iter().chain(&ShapeKnob::ENDS);
                let place: Vec<_> = place.map(|knob| knob.id()).collect();
                let mut moving = shape.keyframes().moving();
                moving.any(|knob| place.contains(&knob)) || shape.ties().iter().any(Option::is_some)
            })
            || self
                .motions()
                .active()
                .any(|motion| moves_something(motion.kind()))
    }
}

impl Project {
    /// Меняет смаз сразу у всех названных клипов.
    pub(crate) fn set_clips_blur(
        &mut self,
        clips: &[ClipId],
        blur: ClipBlur,
    ) -> Result<EditOutcome, ClipOpError> {
        let mut outcome = EditOutcome::Unchanged;
        for clip in clips {
            let clip = self.editable_clip_mut(*clip)?;
            if clip.blur != blur {
                clip.blur = blur;
                outcome = EditOutcome::Changed;
            }
        }
        Ok(outcome)
    }
}

#[cfg(test)]
#[path = "smear_tests.rs"]
mod tests;
