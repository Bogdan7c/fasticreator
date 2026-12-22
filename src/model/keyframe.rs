//! Анимируемые свойства клипа: типизированные дорожки и единое вычисление значения.
//!
//! Время ключа всегда локально для клипа: `Time::ZERO` означает его левую границу.
//! Благодаря этому UI, preview и будущий compositor спрашивают одно и то же значение у
//! документа, а не держат собственные реализации интерполяции.

use crate::model::clip_style::ClipStyle;
use crate::model::time::Time;

/// Параметр клипа, для которого допускается минимальная keyframe-анимация.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyframeParameter {
    /// Горизонтальная позиция объекта в координатах кадра.
    PositionX,
    /// Вертикальная позиция объекта в координатах кадра.
    PositionY,
    /// Масштаб по X; при uniform-scale он же задаёт обе оси.
    Scale,
    /// Поворот объекта в градусах.
    Rotation,
    /// Непрозрачность слоя в процентах.
    Opacity,
    /// Громкость экземпляра клипа в процентах.
    Volume,
}

impl KeyframeParameter {
    /// Значение параметра в готовом виде клипа.
    pub fn read(self, style: &ClipStyle) -> f32 {
        match self {
            Self::PositionX => style.pos_x,
            Self::PositionY => style.pos_y,
            Self::Scale => style.scale_x(),
            Self::Rotation => style.rotation,
            Self::Opacity => style.opacity,
            Self::Volume => style.volume,
        }
    }

    pub fn write(self, style: &mut ClipStyle, value: f32) {
        match self {
            Self::PositionX => style.pos_x = value,
            Self::PositionY => style.pos_y = value,
            Self::Scale => style.set_scale_axes(value, style.scale_y()),
            Self::Rotation => style.rotation = value,
            Self::Opacity => style.opacity = value,
            Self::Volume => style.volume = value,
        }
    }

    /// Все поддержанные дорожки в стабильном порядке для inspector и timeline-lanes.
    pub const ALL: [Self; 6] = [
        Self::PositionX,
        Self::PositionY,
        Self::Scale,
        Self::Rotation,
        Self::Opacity,
        Self::Volume,
    ];

    /// Короткая подпись дорожки без знания о хранении `ClipStyle`.
    pub const fn label(self) -> &'static str {
        match self {
            Self::PositionX => "Position X",
            Self::PositionY => "Position Y",
            Self::Scale => "Scale",
            Self::Rotation => "Rotation",
            Self::Opacity => "Opacity",
            Self::Volume => "Volume",
        }
    }
}

/// Честно поддерживаемая интерполяция: кривых и bezier-ручек пока нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyframeInterpolation {
    /// Значение держится до следующего ключа.
    Hold,
    /// Числовое значение меняется по прямой между соседними ключами.
    #[default]
    Linear,
}

/// Один ключ типизированной дорожки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe<T> {
    /// Локальное время внутри клипа.
    pub at: Time,
    /// Значение параметра в этой позиции.
    pub value: T,
}

/// Ошибка инварианта дорожки, которую нельзя прятать за простым `false`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyframeError {
    /// Локальное время не может лежать до начала клипа.
    NegativeTime,
    /// В одной дорожке уже есть другой ключ в этой точной позиции.
    PositionTaken,
    /// Указанного ключа больше нет: UI не должен двигать stale selection.
    KeyNotFound,
    /// Локальная позиция лежит после конца конкретного клипа.
    OutsideClip,
    /// Нечисловое или бесконечное значение нельзя передавать evaluator и renderer.
    NotFiniteValue,
}

/// Упорядоченная типизированная дорожка ключей.
///
/// Пустая дорожка означает постоянное значение из `ClipStyle`. Непустая дорожка не
/// дублирует это постоянное значение: до первого ключа применяется база свойства.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeTrack<T> {
    interpolation: KeyframeInterpolation,
    keys: Vec<Keyframe<T>>,
}

impl<T> Default for KeyframeTrack<T> {
    fn default() -> Self {
        Self {
            interpolation: KeyframeInterpolation::Linear,
            keys: Vec::new(),
        }
    }
}

impl<T: Copy> KeyframeTrack<T> {
    /// Собирает дорожку, нормализует порядок и проверяет отрицательное время и дубликаты файла.
    pub fn from_keys(
        interpolation: KeyframeInterpolation,
        mut keys: Vec<Keyframe<T>>,
    ) -> Result<Self, KeyframeError> {
        keys.sort_by_key(|key| key.at.ticks());
        for pair in keys.windows(2) {
            if pair[0].at == pair[1].at {
                return Err(KeyframeError::PositionTaken);
            }
        }
        if keys.iter().any(|key| key.at.is_negative()) {
            return Err(KeyframeError::NegativeTime);
        }
        Ok(Self {
            interpolation,
            keys,
        })
    }

    /// Отдаёт порядок ключей без возможности сломать инвариант снаружи.
    pub fn keys(&self) -> &[Keyframe<T>] {
        &self.keys
    }

    /// Проверяет, есть ли у параметра анимационная дорожка.
    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Отдаёт выбранный вид интерполяции.
    pub const fn interpolation(&self) -> KeyframeInterpolation {
        self.interpolation
    }

    /// Задаёт способ вычисления между ключами, не меняя их позиции и значения.
    pub fn set_interpolation(&mut self, interpolation: KeyframeInterpolation) {
        self.interpolation = interpolation;
    }

    /// Возвращает ключ только при точном совпадении локального времени.
    pub fn key_at(&self, at: Time) -> Option<Keyframe<T>> {
        self.keys.iter().find(|key| key.at == at).copied()
    }

    /// Добавляет ключ либо обновляет его значение; второй ключ в той же точке не создаётся.
    pub fn upsert(&mut self, at: Time, value: T) -> Result<(), KeyframeError> {
        if at.is_negative() {
            return Err(KeyframeError::NegativeTime);
        }
        match self
            .keys
            .binary_search_by_key(&at.ticks(), |key| key.at.ticks())
        {
            Ok(index) => self.keys[index].value = value,
            Err(index) => self.keys.insert(index, Keyframe { at, value }),
        }
        Ok(())
    }

    /// Удаляет ровно ключ в указанном времени, не трогая соседние значения.
    pub fn remove(&mut self, at: Time) -> Result<Keyframe<T>, KeyframeError> {
        let index = self
            .keys
            .binary_search_by_key(&at.ticks(), |key| key.at.ticks())
            .map_err(|_| KeyframeError::KeyNotFound)?;
        Ok(self.keys.remove(index))
    }

    /// Перемещает выбранный ключ; занятая целевая позиция отклоняется без потери ключей.
    pub fn move_key(&mut self, from: Time, to: Time) -> Result<(), KeyframeError> {
        if to.is_negative() {
            return Err(KeyframeError::NegativeTime);
        }
        if from == to {
            return Ok(());
        }
        let key = self.remove(from)?;
        if self.key_at(to).is_some() {
            self.upsert(from, key.value)
                .expect("возврат существующего ключа сохраняет корректную дорожку");
            return Err(KeyframeError::PositionTaken);
        }
        self.upsert(to, key.value)
    }

    /// Ближайший предыдущий ключ без неявного перехода через границу дорожки.
    pub fn previous(&self, at: Time) -> Option<Keyframe<T>> {
        self.keys.iter().rev().find(|key| key.at < at).copied()
    }

    /// Ближайший следующий ключ без неявного перехода через границу дорожки.
    pub fn next(&self, at: Time) -> Option<Keyframe<T>> {
        self.keys.iter().find(|key| key.at > at).copied()
    }
}

impl KeyframeTrack<f32> {
    /// Вычисляет одно число между ключами. Это единственный алгоритм hold/linear в приложении.
    pub fn evaluate(&self, at: Time, constant: f32) -> f32 {
        let Some(previous_index) = self.keys.iter().rposition(|key| key.at <= at) else {
            return constant;
        };
        let previous = self.keys[previous_index];
        let Some(next) = self.keys.get(previous_index + 1).copied() else {
            return previous.value;
        };
        if self.interpolation == KeyframeInterpolation::Hold || previous.at == at {
            return previous.value;
        }
        let span = next.at.ticks().saturating_sub(previous.at.ticks());
        if span <= 0 {
            return previous.value;
        }
        let offset = at.ticks().saturating_sub(previous.at.ticks());
        let progress = offset as f64 / span as f64;
        previous.value + (next.value - previous.value) * progress as f32
    }

    /// Проверяет значения, пришедшие извне generic-дорожки (например, из файла проекта).
    pub fn values_are_finite(&self) -> bool {
        self.keys.iter().all(|key| key.value.is_finite())
    }

    /// Оставляет отрезок `[start, end]`, переопределяя начало сохранённым наблюдаемым значением.
    fn retain_window(&mut self, start: Time, end: Time, constant: f32, shift: Time) {
        // Постоянное свойство не превращается в фиктивную анимацию при split/trim.
        if self.keys.is_empty() {
            return;
        }
        // Если окно целиком до первого ключа, наблюдаемое значение — постоянная база и
        // сама дорожка в этой части не нужна.
        if !self.keys.iter().any(|key| key.at <= end) {
            self.keys.clear();
            return;
        }
        let start_value = self.evaluate(start, constant);
        let end_value = self.evaluate(end, constant);
        let mut retained: Vec<Keyframe<f32>> = self
            .keys
            .iter()
            .copied()
            .filter(|key| key.at > start && key.at < end)
            .map(|key| Keyframe {
                at: Time::from_ticks(key.at.ticks().saturating_sub(shift.ticks())),
                value: key.value,
            })
            .collect();
        retained.insert(
            0,
            Keyframe {
                at: Time::ZERO,
                value: start_value,
            },
        );
        let new_end = Time::from_ticks(end.ticks().saturating_sub(shift.ticks()));
        if new_end > Time::ZERO {
            retained.push(Keyframe {
                at: new_end,
                value: end_value,
            });
        }
        self.keys = retained;
    }

    /// Делит дорожку в локальной точке, сохраняя наблюдаемое значение по обе стороны разреза.
    fn split_at(&self, at: Time, duration: Time, constant: f32) -> (Self, Self) {
        let mut left = self.clone();
        left.retain_window(Time::ZERO, at, constant, Time::ZERO);
        let mut right = self.clone();
        right.retain_window(at, duration, constant, at);
        (left, right)
    }

    /// Сдвигает дорожку при left-trim, не оставляя обрезанные ключи в новом клипе.
    fn trim_start(&mut self, offset: Time, old_duration: Time, constant: f32) {
        self.retain_window(offset, old_duration, constant, offset);
    }

    /// Обрезает правую границу, фиксируя значение на новой границе.
    fn trim_end(&mut self, new_duration: Time, constant: f32) {
        self.retain_window(Time::ZERO, new_duration, constant, Time::ZERO);
    }

    /// Переносит позиции при изменении длительности по отношению старой и новой шкал.
    fn scale_to_duration(&mut self, old_duration: Time, new_duration: Time, constant: f32) {
        if self.keys.is_empty() || old_duration <= Time::ZERO || old_duration == new_duration {
            return;
        }
        let old_ticks = old_duration.ticks() as i128;
        let new_ticks = new_duration.ticks() as i128;
        let mut scaled = Vec::with_capacity(self.keys.len());
        for key in &self.keys {
            let ticks = (key.at.ticks() as i128)
                .saturating_mul(new_ticks)
                .saturating_add(old_ticks / 2)
                / old_ticks;
            let at = Time::from_ticks(ticks.clamp(0, i64::MAX as i128) as i64);
            if let Some(last) = scaled
                .last_mut()
                .filter(|last: &&mut Keyframe<f32>| last.at == at)
            {
                last.value = key.value;
            } else {
                scaled.push(Keyframe {
                    at,
                    value: key.value,
                });
            }
        }
        self.keys = scaled;
        self.trim_end(new_duration, constant);
    }

    /// Сдвигает ключи вправо при расширении левой границы клипа.
    fn shift_right(&mut self, amount: Time) {
        if amount <= Time::ZERO {
            return;
        }
        for key in &mut self.keys {
            key.at = Time::from_ticks(key.at.ticks().saturating_add(amount.ticks()));
        }
    }
}

/// Набор типизированных дорожек конкретного клипа.
///
/// Каждое поле — самостоятельная `KeyframeTrack<f32>`, поэтому невозможно случайно
/// положить opacity в позицию или разделить инварианты разных параметров общим словарём.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClipKeyframes {
    position_x: KeyframeTrack<f32>,
    position_y: KeyframeTrack<f32>,
    scale: KeyframeTrack<f32>,
    rotation: KeyframeTrack<f32>,
    opacity: KeyframeTrack<f32>,
    volume: KeyframeTrack<f32>,
}

impl ClipKeyframes {
    /// Собирает набор из уже проверенных дорожек при чтении файла проекта.
    pub fn from_tracks(
        position_x: KeyframeTrack<f32>,
        position_y: KeyframeTrack<f32>,
        scale: KeyframeTrack<f32>,
        rotation: KeyframeTrack<f32>,
        opacity: KeyframeTrack<f32>,
        volume: KeyframeTrack<f32>,
    ) -> Self {
        Self {
            position_x,
            position_y,
            scale,
            rotation,
            opacity,
            volume,
        }
    }
    /// Отдаёт дорожку параметра для чтения и отрисовки lanes.
    pub fn track(&self, parameter: KeyframeParameter) -> &KeyframeTrack<f32> {
        match parameter {
            KeyframeParameter::PositionX => &self.position_x,
            KeyframeParameter::PositionY => &self.position_y,
            KeyframeParameter::Scale => &self.scale,
            KeyframeParameter::Rotation => &self.rotation,
            KeyframeParameter::Opacity => &self.opacity,
            KeyframeParameter::Volume => &self.volume,
        }
    }

    /// Отдаёт дорожку параметра только внутренним операциям владельца клипа.
    fn track_mut(&mut self, parameter: KeyframeParameter) -> &mut KeyframeTrack<f32> {
        match parameter {
            KeyframeParameter::PositionX => &mut self.position_x,
            KeyframeParameter::PositionY => &mut self.position_y,
            KeyframeParameter::Scale => &mut self.scale,
            KeyframeParameter::Rotation => &mut self.rotation,
            KeyframeParameter::Opacity => &mut self.opacity,
            KeyframeParameter::Volume => &mut self.volume,
        }
    }

    /// Проверяет наличие хотя бы одной анимируемой дорожки.
    pub fn is_animated(&self) -> bool {
        KeyframeParameter::ALL
            .into_iter()
            .any(|parameter| self.track(parameter).is_animated())
    }

    /// Проверяет, что все ключи принадлежат локальному отрезку конкретного клипа.
    ///
    /// Сама дорожка не знает длительности владельца, поэтому эта проверка живёт на границе
    /// документа и чтения файла. Без неё повреждённый файл мог бы спрятать ключ за концом
    /// клипа: evaluator его не увидел бы, но модель уже содержала бы неверное состояние.
    pub fn validate_duration(&self, duration: Time) -> Result<(), KeyframeError> {
        if KeyframeParameter::ALL
            .into_iter()
            .any(|parameter| !self.track(parameter).values_are_finite())
        {
            return Err(KeyframeError::NotFiniteValue);
        }
        if KeyframeParameter::ALL.into_iter().any(|parameter| {
            self.track(parameter)
                .keys()
                .iter()
                .any(|key| key.at > duration)
        }) {
            return Err(KeyframeError::OutsideClip);
        }
        Ok(())
    }

    /// Вычисляет готовый style из постоянной базы и ключей в одном месте.
    pub fn evaluate_style(&self, constant: &ClipStyle, at: Time) -> ClipStyle {
        let mut style = constant.clone();
        let scale = self.scale.evaluate(at, constant.scale_x());
        style.set_scale_axes(scale, constant.scale_y());
        style.pos_x = self.position_x.evaluate(at, constant.pos_x);
        style.pos_y = self.position_y.evaluate(at, constant.pos_y);
        style.rotation = self.rotation.evaluate(at, constant.rotation);
        style.opacity = self.opacity.evaluate(at, constant.opacity);
        style.volume = self.volume.evaluate(at, constant.volume);
        style
    }

    /// Добавляет или обновляет ключ данного параметра.
    pub fn upsert(
        &mut self,
        parameter: KeyframeParameter,
        at: Time,
        value: f32,
    ) -> Result<(), KeyframeError> {
        self.track_mut(parameter).upsert(at, value)
    }

    /// Удаляет выбранный ключ.
    pub fn remove(&mut self, parameter: KeyframeParameter, at: Time) -> Result<(), KeyframeError> {
        self.track_mut(parameter).remove(at).map(|_| ())
    }

    /// Перемещает выбранный ключ внутри одной дорожки.
    pub fn move_key(
        &mut self,
        parameter: KeyframeParameter,
        from: Time,
        to: Time,
    ) -> Result<(), KeyframeError> {
        self.track_mut(parameter).move_key(from, to)
    }

    /// Меняет честно поддерживаемый способ интерполяции одной дорожки.
    pub fn set_interpolation(
        &mut self,
        parameter: KeyframeParameter,
        interpolation: KeyframeInterpolation,
    ) {
        self.track_mut(parameter).set_interpolation(interpolation);
    }

    /// Разрезает все дорожки, добавляя boundary value в левый и правый клип.
    pub fn split_at(&self, at: Time, duration: Time, constant: &ClipStyle) -> (Self, Self) {
        let split = |track: &KeyframeTrack<f32>, value| track.split_at(at, duration, value);
        let (left_position_x, right_position_x) = split(&self.position_x, constant.pos_x);
        let (left_position_y, right_position_y) = split(&self.position_y, constant.pos_y);
        let (left_scale, right_scale) = split(&self.scale, constant.scale_x());
        let (left_rotation, right_rotation) = split(&self.rotation, constant.rotation);
        let (left_opacity, right_opacity) = split(&self.opacity, constant.opacity);
        let (left_volume, right_volume) = split(&self.volume, constant.volume);
        (
            Self {
                position_x: left_position_x,
                position_y: left_position_y,
                scale: left_scale,
                rotation: left_rotation,
                opacity: left_opacity,
                volume: left_volume,
            },
            Self {
                position_x: right_position_x,
                position_y: right_position_y,
                scale: right_scale,
                rotation: right_rotation,
                opacity: right_opacity,
                volume: right_volume,
            },
        )
    }

    /// Применяет left-trim: оставшаяся часть получает локальный ноль в новой границе.
    pub fn trim_start(&mut self, offset: Time, old_duration: Time, constant: &ClipStyle) {
        self.position_x
            .trim_start(offset, old_duration, constant.pos_x);
        self.position_y
            .trim_start(offset, old_duration, constant.pos_y);
        self.scale
            .trim_start(offset, old_duration, constant.scale_x());
        self.rotation
            .trim_start(offset, old_duration, constant.rotation);
        self.opacity
            .trim_start(offset, old_duration, constant.opacity);
        self.volume
            .trim_start(offset, old_duration, constant.volume);
    }

    /// Применяет right-trim, не оставляя ключи после нового конца клипа.
    pub fn trim_end(&mut self, new_duration: Time, constant: &ClipStyle) {
        self.position_x.trim_end(new_duration, constant.pos_x);
        self.position_y.trim_end(new_duration, constant.pos_y);
        self.scale.trim_end(new_duration, constant.scale_x());
        self.rotation.trim_end(new_duration, constant.rotation);
        self.opacity.trim_end(new_duration, constant.opacity);
        self.volume.trim_end(new_duration, constant.volume);
    }

    /// Сохраняет форму анимации относительно клипа, когда скорость меняет его длительность.
    pub fn scale_to_duration(
        &mut self,
        old_duration: Time,
        new_duration: Time,
        constant: &ClipStyle,
    ) {
        self.position_x
            .scale_to_duration(old_duration, new_duration, constant.pos_x);
        self.position_y
            .scale_to_duration(old_duration, new_duration, constant.pos_y);
        self.scale
            .scale_to_duration(old_duration, new_duration, constant.scale_x());
        self.rotation
            .scale_to_duration(old_duration, new_duration, constant.rotation);
        self.opacity
            .scale_to_duration(old_duration, new_duration, constant.opacity);
        self.volume
            .scale_to_duration(old_duration, new_duration, constant.volume);
    }

    /// Сдвигает все ключи после расширения clip-local шкалы влево от старого начала.
    pub fn shift_right(&mut self, amount: Time) {
        self.position_x.shift_right(amount);
        self.position_y.shift_right(amount);
        self.scale.shift_right(amount);
        self.rotation.shift_right(amount);
        self.opacity.shift_right(amount);
        self.volume.shift_right(amount);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(value: f64) -> Time {
        Time::try_from_secs_f64(value).expect("test time")
    }

    #[test]
    fn track_updates_instead_of_creating_duplicate_keyframes() {
        let mut track = KeyframeTrack::default();
        track.upsert(secs(1.0), 20.0).unwrap();
        track.upsert(secs(1.0), 70.0).unwrap();
        assert_eq!(
            track.keys(),
            &[Keyframe {
                at: secs(1.0),
                value: 70.0
            }]
        );
    }

    #[test]
    fn hold_and_linear_share_one_evaluator() {
        let mut track = KeyframeTrack::default();
        track.upsert(Time::ZERO, 0.0).unwrap();
        track.upsert(secs(2.0), 100.0).unwrap();
        assert_eq!(track.evaluate(secs(1.0), 42.0), 50.0);
        track.set_interpolation(KeyframeInterpolation::Hold);
        assert_eq!(track.evaluate(secs(1.0), 42.0), 0.0);
    }

    #[test]
    fn split_keeps_the_observed_value_on_both_sides() {
        let mut keys = ClipKeyframes::default();
        keys.upsert(KeyframeParameter::Opacity, Time::ZERO, 0.0)
            .unwrap();
        keys.upsert(KeyframeParameter::Opacity, secs(4.0), 100.0)
            .unwrap();
        let style = ClipStyle::default();
        let at = secs(2.0);
        let observed = keys.evaluate_style(&style, at).opacity;
        let (left, right) = keys.split_at(at, secs(4.0), &style);
        assert_eq!(left.evaluate_style(&style, at).opacity, observed);
        assert_eq!(right.evaluate_style(&style, Time::ZERO).opacity, observed);
    }

    #[test]
    fn moving_onto_another_key_is_refused_without_loss() {
        let mut track = KeyframeTrack::default();
        track.upsert(Time::ZERO, 10.0).unwrap();
        track.upsert(secs(1.0), 20.0).unwrap();
        assert_eq!(
            track.move_key(Time::ZERO, secs(1.0)),
            Err(KeyframeError::PositionTaken)
        );
        assert_eq!(track.keys().len(), 2);
    }
}
