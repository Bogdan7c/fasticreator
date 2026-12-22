//! Ключи клипа: правка любой ручки по её адресу и судьба ключей, когда меняется сам клип.
//!
//! Ключи вида хранит клип, ключи эффекта — эффект. Снаружи это не видно: ручку называет
//! [`KeyframeParameter`].
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{
    creative::EffectInstance,
    ids::ClipId,
    keyframe::{
        ClipKeyframes, Easing, KeyframeError, KeyframeParameter, KeyframeTrack, StyleParameter,
    },
    text::{TextKeyframes, TextPresentation},
    time::Time,
};

impl Clip {
    /// Момент проекта в шкале клипа; за краями — ближайший край.
    pub fn local_time(&self, at: Time) -> Time {
        let inside = at.ticks().saturating_sub(self.start().ticks());
        Time::from_ticks(inside.clamp(0, self.duration().ticks()))
    }

    /// Момент проекта, в котором виден ключ `local`. Ключ на правом краю показывает последний
    /// миг клипа: сам край принадлежит уже соседу.
    pub fn key_on_timeline(&self, local: Time) -> Time {
        let last = self.end().ticks() - 1;
        Time::from_ticks((self.start().ticks() + local.ticks()).clamp(0, last))
    }

    /// Ключи ручки. `None` — она не анимирована.
    pub fn keyframe_track(&self, parameter: KeyframeParameter) -> Option<&KeyframeTrack> {
        match parameter {
            KeyframeParameter::Style(parameter) => self.keyframes.track(parameter),
            KeyframeParameter::Effect { effect, key } => {
                self.effects.instance(effect)?.keyframes().track(key)
            }
            KeyframeParameter::Mask { mask, parameter } => {
                self.mask(mask)?.keyframes().track(parameter)
            }
            KeyframeParameter::Text(parameter) => {
                self.text_presentation()?.keyframes().track(parameter)
            }
        }
    }

    /// Есть ли у клипа хоть один ключ.
    pub fn is_animated(&self) -> bool {
        let mut effects = self.effects.instances().iter();
        let mut masks = self.all_masks();
        self.keyframes.is_animated()
            || effects.any(|effect| effect.keyframes().is_animated())
            || masks.any(|(_, mask)| mask.keyframes().is_animated())
            || self
                .text_presentation()
                .is_some_and(|text| text.keyframes().is_animated())
    }

    /// Анимированные ручки, которые сейчас на что-то влияют, в порядке показа.
    pub fn animated_parameters(&self) -> Vec<KeyframeParameter> {
        let style = self
            .animated_style_parameters()
            .map(KeyframeParameter::Style);
        let effects = self.effects.instances().iter().flat_map(|instance| {
            let effect = instance.id();
            let keys = instance.keyframes().iter();
            keys.map(move |(key, _)| KeyframeParameter::Effect { effect, key })
        });
        let masks = self.all_masks().flat_map(|(_, item)| {
            let mask = item.id();
            let keys = item.keyframes().iter();
            keys.map(move |(parameter, _)| KeyframeParameter::Mask { mask, parameter })
        });
        let text = self
            .text_presentation()
            .into_iter()
            .flat_map(TextPresentation::animated_parameters)
            .map(KeyframeParameter::Text);
        style.chain(text).chain(effects).chain(masks).collect()
    }

    /// Анимированные свойства вида. Масштаб Y с закрытыми пропорциями повторяет X, и своих
    /// ключей у него как бы нет.
    pub fn animated_style_parameters(&self) -> impl Iterator<Item = StyleParameter> {
        let repeats_x = self.style.uniform_scale;
        self.keyframes
            .iter()
            .map(|(parameter, _)| parameter)
            .filter(move |parameter| !(repeats_x && *parameter == StyleParameter::ScaleY))
    }

    /// Значение ручки в момент проекта `at`. `None` — такой ручки у клипа нет.
    pub fn parameter_at(&self, parameter: KeyframeParameter, at: Time) -> Option<f32> {
        match parameter {
            KeyframeParameter::Style(parameter) => {
                Some(parameter.read(&self.evaluated_style_at(at)))
            }
            KeyframeParameter::Effect { effect, key } => self
                .effects
                .instance(effect)?
                .value_at(key, self.local_time(at)),
            KeyframeParameter::Mask { mask, parameter } => {
                self.mask(mask)?.value_at(parameter, self.local_time(at))
            }
            KeyframeParameter::Text(parameter) => {
                let style = self.text_presentation()?.style_at(self.local_time(at));
                Some(parameter.read(&style))
            }
        }
    }

    /// Название ручки для пользователя; у ручки эффекта — вместе с названием эффекта.
    pub fn parameter_label(&self, parameter: KeyframeParameter) -> Option<String> {
        match parameter {
            KeyframeParameter::Style(parameter) => Some(parameter.label().to_owned()),
            KeyframeParameter::Effect { effect, key } => {
                let instance = self.effects.instance(effect)?;
                let parameter = instance.parameter(key)?;
                Some(format!("{}: {}", instance.kind().label(), parameter.label))
            }
            KeyframeParameter::Mask { mask, parameter } => {
                let shape = self.mask(mask)?.shape().label();
                Some(format!("{shape}: {}", parameter.label()))
            }
            KeyframeParameter::Text(parameter) => self
                .text_presentation
                .is_some()
                .then(|| parameter.label().to_owned()),
        }
    }

    /// Оставляет анимацию отрезка `[start, end]` шкалы клипа; его начало станет нулём.
    pub(super) fn keep_animation(&mut self, start: Time, end: Time) {
        self.keyframes = self.keyframes.window(start, end);
        self.effects
            .change_keyframes(|keys| *keys = keys.window(start, end));
        self.change_mask_animation(|mask| mask.keep_animation(start, end));
        self.change_text_animation(|keys| *keys = keys.window(start, end));
        self.shift_words(Time::from_ticks(start.ticks().saturating_neg()));
    }

    /// Переставляет ключи так, чтобы каждый остался на том же кадре материала, что и в клипе
    /// `before`: материал у обоих один, а скорость разная.
    pub(super) fn follow_picture(&mut self, before: &Self) {
        let after = self.clone();
        let duration = self.duration();
        let moved = |local: Time| {
            // Края — это края: округление не должно увести с них ключ.
            if local == before.duration() {
                return duration;
            }
            let source = before.source_time_at(before.key_on_timeline(local));
            after
                .local_time(after.timeline_time_of(source))
                .clamp(Time::ZERO, duration)
        };
        self.keyframes.retime(&moved);
        self.effects.change_keyframes(|keys| keys.retime(&moved));
        self.change_mask_animation(|mask| mask.retime_animation(&moved));
        self.change_text_animation(|keys| keys.retime(&moved));
    }

    /// Клип вырос влево: прежние ключи остаются на своих кадрах.
    pub(super) fn shift_animation(&mut self, amount: Time) {
        self.keyframes.shift_right(amount);
        self.effects
            .change_keyframes(|keys| keys.shift_right(amount));
        self.change_mask_animation(|mask| mask.shift_animation(amount));
        self.change_text_animation(|keys| keys.shift_right(amount));
        self.shift_words(amount);
    }

    /// Останавливает анимацию на том, что видно в момент `local` шкалы клипа.
    pub(super) fn freeze_animation(&mut self, local: Time) {
        self.style = self.keyframes.evaluate_style(&self.style, local);
        self.keyframes = ClipKeyframes::default();
        self.effects.freeze_at(local);
        self.change_mask_animation(|mask| mask.freeze_at(local));
        if let Some(text) = &mut self.text_presentation {
            text.freeze_at(local);
        }
    }

    /// Слова титра остаются на своём звуке, когда начало клипа уходит от него.
    fn shift_words(&mut self, by: Time) {
        if let Some(text) = &mut self.text_presentation {
            text.words_mut().shift(by);
        }
    }

    fn change_text_animation(&mut self, change: impl FnOnce(&mut TextKeyframes)) {
        if let Some(text) = &mut self.text_presentation {
            change(text.keyframes_mut());
        }
    }

    /// Все ключи лежат внутри клипа.
    pub(super) fn validate_animation(&self) -> Result<(), KeyframeError> {
        let duration = self.duration();
        self.keyframes.validate_duration(duration)?;
        self.masks.validate_duration(duration)?;
        if let Some(text) = &self.text_presentation {
            text.keyframes().validate_duration(duration)?;
        }
        let mut effects = self.effects.instances().iter();
        effects.try_for_each(|effect| {
            effect.keyframes().validate_duration(duration)?;
            effect.masks().validate_duration(duration)
        })
    }

    fn upsert_key(
        &mut self,
        parameter: KeyframeParameter,
        at: Time,
        value: f32,
    ) -> Result<(), KeyframeError> {
        if at > self.duration() {
            return Err(KeyframeError::OutsideClip);
        }
        match parameter {
            KeyframeParameter::Style(parameter) => self.keyframes.upsert(parameter, at, value),
            KeyframeParameter::Effect { effect, key } => {
                let known = self.effects.instance_mut(effect).and_then(|instance| {
                    let parameter = instance.parameter(key)?;
                    Some((instance, parameter))
                });
                let (instance, parameter) = known.ok_or(KeyframeError::ParameterNotAnimated)?;
                // `NaN` проходит сквозь `clamp`, и его отклонит сама дорожка.
                let value = value.clamp(parameter.min as f32, parameter.max as f32);
                instance.keyframes_mut().upsert(parameter.key, at, value)
            }
            KeyframeParameter::Mask { mask, parameter } => self
                .mask_mut(mask)
                .ok_or(KeyframeError::ParameterNotAnimated)?
                .upsert_key(parameter, at, value),
            KeyframeParameter::Text(parameter) => {
                let (least, most) = parameter.limits();
                // `NaN` проходит сквозь `clamp`, и его отклонит сама дорожка.
                let value = value.clamp(least, most);
                self.text_keyframes()?.upsert(parameter, at, value)
            }
        }
    }

    fn change_track(
        &mut self,
        parameter: KeyframeParameter,
        change: impl FnOnce(&mut KeyframeTrack) -> Result<(), KeyframeError>,
    ) -> Result<(), KeyframeError> {
        match parameter {
            KeyframeParameter::Style(parameter) => self.keyframes.change(parameter, change),
            KeyframeParameter::Effect { effect, key } => self
                .effects
                .instance_mut(effect)
                .ok_or(KeyframeError::ParameterNotAnimated)?
                .keyframes_mut()
                .change(key, change),
            KeyframeParameter::Mask { mask, parameter } => self
                .mask_mut(mask)
                .ok_or(KeyframeError::ParameterNotAnimated)?
                .change_track(parameter, change),
            KeyframeParameter::Text(parameter) => self.text_keyframes()?.change(parameter, change),
        }
    }

    fn text_keyframes(&mut self) -> Result<&mut TextKeyframes, KeyframeError> {
        self.text_presentation
            .as_deref_mut()
            .map(TextPresentation::keyframes_mut)
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    fn set_constant(&mut self, parameter: KeyframeParameter, value: f32) {
        match parameter {
            KeyframeParameter::Style(parameter) => parameter.write(&mut self.style, value),
            KeyframeParameter::Effect { effect, key } => {
                if let Some(instance) = self.effects.instance_mut(effect) {
                    EffectInstance::set_constant(instance, key, value);
                }
            }
            KeyframeParameter::Mask { mask, parameter } => {
                if let Some(mask) = self.mask_mut(mask) {
                    mask.set_constant(parameter, value);
                }
            }
            KeyframeParameter::Text(parameter) => {
                if let Some(text) = &mut self.text_presentation {
                    text.set_constant(parameter, value);
                }
            }
        }
    }
}

impl Project {
    /// Ставит или обновляет один ключ в шкале клипа.
    pub fn set_clip_keyframe(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
        value: f32,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| clip.upsert_key(parameter, at, value))
    }

    /// Убирает ключ. С последним ключом анимация кончается, а ручка остаётся на его значении:
    /// картинка не прыгает к числу, которое стояло до анимации.
    pub fn delete_clip_keyframe(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            let mut removed = None;
            clip.change_track(parameter, |track| {
                removed = Some(track.remove(at)?);
                Ok(())
            })?;
            if let (Some(key), None) = (removed, clip.keyframe_track(parameter)) {
                clip.set_constant(parameter, key.value);
            }
            Ok(())
        })
    }

    /// Снимает всю анимацию ручки и оставляет её на значении `value`.
    pub fn stop_clip_animation(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        value: f32,
    ) -> Result<EditOutcome, ClipOpError> {
        if !value.is_finite() {
            return Err(ClipOpError::Keyframe(KeyframeError::NotFiniteValue));
        }
        self.edit_animation(clip, |clip| {
            clip.change_track(parameter, |track| {
                *track = KeyframeTrack::default();
                Ok(())
            })?;
            clip.set_constant(parameter, value);
            Ok(())
        })
    }

    /// Переносит ключ вместе с его плавностью. На занятое место не встаёт.
    pub fn move_clip_keyframe(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        from: Time,
        to: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            if to > clip.duration() {
                return Err(KeyframeError::OutsideClip);
            }
            clip.change_track(parameter, |track| track.move_key(from, to))
        })
    }

    /// Меняет плавность хода от ключа `at` к следующему.
    pub fn set_clip_keyframe_easing(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
        easing: Easing,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            clip.change_track(parameter, |track| track.set_easing(at, easing))
        })
    }

    /// Правка ключей целиком удаётся или ничего не меняет.
    fn edit_animation(
        &mut self,
        clip: ClipId,
        edit: impl FnOnce(&mut Clip) -> Result<(), KeyframeError>,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let mut changed = clip.clone();
        edit(&mut changed).map_err(ClipOpError::Keyframe)?;
        if changed == *clip {
            return Ok(EditOutcome::Unchanged);
        }
        *clip = changed;
        Ok(EditOutcome::Changed)
    }
}

#[cfg(test)]
#[path = "keyframes_tests.rs"]
mod tests;
