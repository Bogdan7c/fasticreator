//! Ключи ручек, у которых есть описание: эффекта и фигуры. Правила у них одни.
use super::{Easing, KeyframeError, ParameterTracks, TrackEdit};
use crate::model::time::Time;
use property::{Id, Interpolation, Knob, KnobValue};

/// Ключи ручек по их постоянным именам.
pub type KnobKeyframes = ParameterTracks<Id, KnobValue>;

impl ParameterTracks<Id, KnobValue> {
    /// Ставит ручке ключ или меняет стоящий.
    pub(crate) fn upsert_knob(
        &mut self,
        knob: &Knob,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let interpolation = knob.interpolation();
        if interpolation == Interpolation::Never {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        if !value.is_finite() {
            return Err(KeyframeError::NotFiniteValue);
        }
        let value = knob
            .accepted(value)
            .ok_or(KeyframeError::ParameterNotAnimated)?;
        self.upsert(knob.id(), at, value)?;
        if interpolation == Interpolation::Step {
            // Значение держится до следующего ключа, и разрез клипа новых значений не придумает.
            let easing = Easing::Hold;
            let hold = TrackEdit::Ease { at, easing };
            self.change(knob.id(), |track| hold.apply(track))?;
        }
        Ok(())
    }

    /// Правит уже стоящие ключи ручки. `knob` — её описание, если оно у владельца есть.
    pub(crate) fn change_knob(
        &mut self,
        key: Id,
        knob: Option<&Knob>,
        edit: TrackEdit,
    ) -> Result<(), KeyframeError> {
        let is_easing = matches!(edit, TrackEdit::Ease { .. });
        if is_easing && !knob.is_some_and(changes_smoothly) {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        self.change(key, |track| edit.apply(track))
    }
}

/// Есть ли у ручки ход между ключами. Без него плавность выбирать незачем.
pub(crate) fn changes_smoothly(knob: &Knob) -> bool {
    knob.interpolation() == Interpolation::Smooth
}
