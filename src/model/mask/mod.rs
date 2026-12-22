//! Маски: какую часть клипа видно или где действует эффект.
//!
//! Список масок одинаков у клипа и у эффекта ([`MaskOwner`]). Маска хранит свои ключи сама,
//! поэтому переезжает при копировании, вставке и разрезе вместе с владельцем.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `parameter` | Числовые ручки: имена, пределы, значения |
//! | `contour` | Точки контура и правка его формы |
//! | `stack` | Список масок одного владельца |
mod contour;
mod parameter;
mod stack;

pub use contour::{Contour, ContourPoint, MaskVector};
pub use parameter::{MaskParameter, MaskUnit, MaskValues};
pub use stack::MaskStack;

use crate::model::{
    clip_style::ClipStyle,
    ids::{EffectId, MaskId},
    keyframe::{KeyframeError, KeyframeTrack, ParameterTracks},
    time::Time,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaskShape {
    Ellipse,
    Rectangle,
    /// Делит кадр прямой: видно половину над ней.
    Line,
    Contour,
}

impl MaskShape {
    pub const ALL: [Self; 4] = [Self::Ellipse, Self::Rectangle, Self::Line, Self::Contour];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ellipse => "Circle",
            Self::Rectangle => "Rectangle",
            Self::Line => "Line",
            Self::Contour => "Contour",
        }
    }
}

/// Что маска делает с теми, что стоят в списке раньше неё.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MaskOperation {
    #[default]
    Add,
    Subtract,
}

/// К чему приклеена маска.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MaskAnchor {
    /// Двигается, растёт и поворачивается вместе с клипом.
    #[default]
    Clip,
    /// Стоит в кадре: клип двигается под ней.
    Frame,
}

/// Чья это маска.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaskOwner {
    Clip,
    Effect(EffectId),
}

/// Выключатели маски: то, что не меняется со временем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaskSettings {
    pub enabled: bool,
    pub operation: MaskOperation,
    pub anchor: MaskAnchor,
    /// Действует всё, кроме фигуры.
    pub inverted: bool,
}

impl Default for MaskSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            operation: MaskOperation::default(),
            anchor: MaskAnchor::default(),
            inverted: false,
        }
    }
}

/// Маска, у которой ещё нет места в документе.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskTemplate {
    pub shape: MaskShape,
    pub settings: MaskSettings,
    pub values: MaskValues,
    /// Пустой у всех фигур, кроме контура.
    pub contour: Contour,
}

impl MaskTemplate {
    /// Простая фигура посреди кадра такого размера, чтобы её было легко схватить.
    pub fn centered(shape: MaskShape, frame: (f32, f32)) -> Self {
        let half = (frame.0 * 0.5, frame.1 * 0.5);
        let size = match shape {
            MaskShape::Ellipse => (half.0.min(half.1), half.0.min(half.1)),
            MaskShape::Rectangle | MaskShape::Line | MaskShape::Contour => half,
        };
        Self {
            shape,
            settings: MaskSettings::default(),
            values: MaskValues::default()
                .with(MaskParameter::Width, size.0)
                .with(MaskParameter::Height, size.1),
            contour: Contour::default(),
        }
    }

    /// Контур, точки которого даны от начала отсчёта маски, а не от её середины.
    pub fn drawn(contour: &Contour) -> Self {
        let (contour, middle) = contour.centered();
        Self {
            shape: MaskShape::Contour,
            settings: MaskSettings::default(),
            values: MaskValues::default()
                .with(MaskParameter::PositionX, middle.x)
                .with(MaskParameter::PositionY, middle.y),
            contour,
        }
    }

    /// Контур без точек ничего не ограничивает и на экране не виден: такую маску не добавить.
    pub fn is_complete(&self) -> bool {
        self.shape != MaskShape::Contour || !self.contour.points().is_empty()
    }
}

/// Правка числа точек. Действует на все позы сразу: точки поз обязаны соответствовать.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContourEdit {
    /// Точка на стороне, которая начинается в `side`; `share` — доля пути по ней.
    Insert {
        side: usize,
        share: f32,
    },
    Remove {
        index: usize,
    },
}

impl ContourEdit {
    fn apply(self, contour: &Contour) -> Option<Contour> {
        match self {
            Self::Insert { side, share } => contour.with_point(side, share),
            Self::Remove { index } => contour.without_point(index),
        }
    }
}

/// Ключи числовых ручек и формы.
pub type MaskKeyframes = ParameterTracks<MaskParameter>;

/// Как маска выглядит в один момент.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskLook {
    pub shape: MaskShape,
    pub settings: MaskSettings,
    pub values: MaskValues,
    pub contour: Contour,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mask {
    id: MaskId,
    shape: MaskShape,
    settings: MaskSettings,
    /// Значения без анимации.
    values: MaskValues,
    /// Форма контура без анимации; у остальных фигур точек нет.
    contour: Contour,
    keyframes: MaskKeyframes,
    /// Позы контура: по одной на ключ `Path`. Число в ключе — номер позы.
    poses: Vec<Contour>,
}

impl Mask {
    pub(crate) fn new(id: MaskId, template: MaskTemplate) -> Self {
        Self {
            id,
            shape: template.shape,
            settings: template.settings,
            values: template.values,
            contour: template.contour,
            keyframes: MaskKeyframes::default(),
            poses: Vec::new(),
        }
    }

    /// Маска из файла. `None` — позы не подходят к ключам или друг к другу.
    pub(crate) fn restored(
        id: MaskId,
        template: MaskTemplate,
        keyframes: MaskKeyframes,
        poses: Vec<Contour>,
    ) -> Option<Self> {
        let own = keyframes
            .iter()
            .all(|(parameter, _)| parameter.belongs_to(template.shape));
        let mut mask = Self::new(id, template);
        let points = mask.contour.points().len();
        let same = poses.iter().all(|pose| pose.points().len() == points);
        let keys = keyframes
            .track(MaskParameter::Path)
            .map_or(0, |track| track.keys().len());
        mask.keyframes = keyframes;
        mask.poses = poses;
        // Число в ключе — номер позы: файл хранит позы в порядке ключей.
        mask.keyframes.renumber(MaskParameter::Path);
        (own && same && keys == mask.poses.len()).then_some(mask)
    }

    pub const fn id(&self) -> MaskId {
        self.id
    }

    pub const fn shape(&self) -> MaskShape {
        self.shape
    }

    pub const fn settings(&self) -> MaskSettings {
        self.settings
    }

    /// Значения без учёта ключей.
    pub const fn values(&self) -> &MaskValues {
        &self.values
    }

    /// Форма без учёта ключей.
    pub const fn contour(&self) -> &Contour {
        &self.contour
    }

    pub const fn keyframes(&self) -> &MaskKeyframes {
        &self.keyframes
    }

    pub fn poses(&self) -> &[Contour] {
        &self.poses
    }

    pub fn parameters(&self) -> impl Iterator<Item = MaskParameter> {
        let shape = self.shape;
        let all = MaskParameter::ALL.into_iter();
        all.filter(move |parameter| parameter.belongs_to(shape))
    }

    /// Значение ручки в момент `at` от начала клипа. `None` — у фигуры такой ручки нет.
    pub fn value_at(&self, parameter: MaskParameter, at: Time) -> Option<f32> {
        if !parameter.belongs_to(self.shape) {
            return None;
        }
        let animated = self.keyframes.track(parameter);
        let value = animated.and_then(|track| track.evaluate(at));
        // Плавная кривая вправе проскочить цель, но не предел ручки.
        Some(value.map_or(self.values.get(parameter), |value| parameter.clamp(value)))
    }

    /// Форма контура в момент `at` от начала клипа.
    pub fn contour_at(&self, at: Time) -> Contour {
        let Some(track) = self.keyframes.track(MaskParameter::Path) else {
            return self.contour.clone();
        };
        let value = track.evaluate(at).unwrap_or_default();
        let Some((from, to)) = track.segment_at(at) else {
            return self.pose(value);
        };
        // Кривая с проскоком продолжает движение между своими двумя позами, а не к третьей.
        match (
            self.poses.get(from.value as usize),
            self.poses.get(to.value as usize),
        ) {
            (Some(start), Some(finish)) => start.toward(finish, value - from.value),
            _ => self.pose(value),
        }
    }

    pub fn look_at(&self, at: Time) -> MaskLook {
        let mut values = self.values;
        for (parameter, _) in self.keyframes.iter() {
            if let Some(value) = self.value_at(parameter, at) {
                values = values.with(parameter, value);
            }
        }
        MaskLook {
            shape: self.shape,
            settings: self.settings,
            values,
            contour: self.contour_at(at),
        }
    }

    /// Поза с дробным номером: между соседними она посередине.
    fn pose(&self, number: f32) -> Contour {
        let last = self.poses.len().saturating_sub(1);
        let number = number.clamp(0.0, last as f32);
        let before = number.floor() as usize;
        match (
            self.poses.get(before),
            self.poses.get((before + 1).min(last)),
        ) {
            (Some(from), Some(to)) => from.toward(to, number.fract()),
            _ => self.contour.clone(),
        }
    }

    /// Меняет выключатели. Приклеивая маску к другому, оставляем её на том же месте кадра:
    /// `clip_look` — вид клипа, который сейчас на экране.
    pub(crate) fn set_settings(&mut self, settings: MaskSettings, clip_look: &ClipStyle) {
        let moved = settings.anchor != self.settings.anchor;
        // Ключи описывают путь в прежних координатах; пересчитать их можно только по одному.
        if moved && !self.keyframes.is_animated() {
            self.values = reanchored(&self.values, settings.anchor, clip_look);
        }
        self.settings = settings;
    }

    pub(crate) fn set_constant(&mut self, parameter: MaskParameter, value: f32) {
        if parameter == MaskParameter::Path {
            // Анимация формы кончилась: остаётся поза с этим номером.
            if !self.poses.is_empty() {
                self.contour = self.pose(value);
                self.poses.clear();
            }
        } else if parameter.belongs_to(self.shape) {
            self.values = self.values.with(parameter, value);
        }
    }

    pub(crate) fn upsert_key(
        &mut self,
        parameter: MaskParameter,
        at: Time,
        value: f32,
    ) -> Result<(), KeyframeError> {
        if !parameter.belongs_to(self.shape) {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        if parameter == MaskParameter::Path {
            // Ключ формы запоминает её такой, какой она видна в этот момент.
            return self.upsert_pose(at, self.contour_at(at));
        }
        // `NaN` проходит сквозь `clamp`, и его отклонит сама дорожка.
        self.keyframes.upsert(parameter, at, parameter.clamp(value))
    }

    /// Ставит форму: на весь клип или ключом в момент `at`.
    pub(crate) fn set_contour(
        &mut self,
        at: Option<Time>,
        contour: Contour,
    ) -> Result<(), KeyframeError> {
        if contour.points().len() != self.contour.points().len() {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        match at {
            Some(at) => self.upsert_pose(at, contour),
            None => {
                self.contour = contour;
                Ok(())
            }
        }
    }

    fn upsert_pose(&mut self, at: Time, contour: Contour) -> Result<(), KeyframeError> {
        let known = |track: &KeyframeTrack| track.key_at(at);
        let existing = self.keyframes.track(MaskParameter::Path).and_then(known);
        if let Some(key) = existing {
            self.poses[key.value as usize] = contour;
            return Ok(());
        }
        // Номер новой позы — в конце списка; порядок восстановит `match_poses`.
        let number = self.poses.len() as f32;
        self.keyframes.upsert(MaskParameter::Path, at, number)?;
        self.poses.push(contour);
        self.match_poses();
        Ok(())
    }

    /// Правит ключи ручки, которая уже анимирована.
    pub(crate) fn change_track(
        &mut self,
        parameter: MaskParameter,
        change: impl FnOnce(&mut KeyframeTrack) -> Result<(), KeyframeError>,
    ) -> Result<(), KeyframeError> {
        self.keyframes.change(parameter, change)?;
        // Дорожка кончилась — позы ещё нужны, чтобы оставить последнюю: см. `set_constant`.
        if parameter == MaskParameter::Path && self.keyframes.track(parameter).is_some() {
            self.match_poses();
        }
        Ok(())
    }

    /// Расставляет позы в порядке ключей: ключ мог переехать, исчезнуть или появиться.
    fn match_poses(&mut self) {
        let Some(track) = self.keyframes.track(MaskParameter::Path) else {
            return;
        };
        let numbers = track.keys().iter().map(|key| key.value as usize);
        self.poses = numbers.map(|number| self.poses[number].clone()).collect();
        self.keyframes.renumber(MaskParameter::Path);
    }

    /// Меняет число точек во всех позах сразу. `false` — правка невозможна.
    pub(crate) fn edit_contour(&mut self, edit: ContourEdit) -> bool {
        let changed = edit.apply(&self.contour);
        let poses: Option<Vec<_>> = self.poses.iter().map(|pose| edit.apply(pose)).collect();
        let (Some(contour), Some(poses)) = (changed, poses) else {
            return false;
        };
        self.contour = contour;
        self.poses = poses;
        true
    }

    pub(crate) fn keep_animation(&mut self, start: Time, end: Time) {
        let whole = self.clone();
        self.keyframes = self.keyframes.window(start, end);
        if let Some(track) = self.keyframes.track(MaskParameter::Path) {
            let moments = track
                .keys()
                .iter()
                .map(|key| Time::from_ticks(key.at.ticks().saturating_add(start.ticks())));
            self.poses = moments.map(|at| whole.contour_at(at)).collect();
            self.keyframes.renumber(MaskParameter::Path);
        }
    }

    pub(crate) fn scale_animation(&mut self, old_duration: Time, new_duration: Time) {
        self.keyframes.scale(old_duration, new_duration);
        self.match_poses();
    }

    pub(crate) fn shift_animation(&mut self, amount: Time) {
        self.keyframes.shift_right(amount);
    }

    /// Останавливает анимацию на том, что видно в момент `at` от начала клипа.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        let look = self.look_at(at);
        self.values = look.values;
        self.contour = look.contour;
        self.keyframes = MaskKeyframes::default();
        self.poses.clear();
    }
}

/// Те же место, поворот и размер на экране, но от другого начала отсчёта.
fn reanchored(values: &MaskValues, anchor: MaskAnchor, clip: &ClipStyle) -> MaskValues {
    let (scale_x, scale_y) = (clip.scale_x() / 100.0, clip.scale_y() / 100.0);
    if scale_x <= 0.0 || scale_y <= 0.0 {
        return *values;
    }
    // Растянутая неровно маска точно не пересчитывается: берём средний масштаб.
    let average = (scale_x * scale_y).sqrt();
    let (sin, cos) = clip.rotation.to_radians().sin_cos();
    let (x, y) = (
        values.get(MaskParameter::PositionX),
        values.get(MaskParameter::PositionY),
    );
    let (place, turn, growth) = match anchor {
        MaskAnchor::Frame => {
            let (x, y) = (x * scale_x, y * scale_y);
            let place = (
                cos * x - sin * y + clip.pos_x,
                sin * x + cos * y + clip.pos_y,
            );
            (place, clip.rotation, (scale_x, scale_y, average))
        }
        MaskAnchor::Clip => {
            let (x, y) = (x - clip.pos_x, y - clip.pos_y);
            let place = ((cos * x + sin * y) / scale_x, (cos * y - sin * x) / scale_y);
            let growth = (1.0 / scale_x, 1.0 / scale_y, 1.0 / average);
            (place, -clip.rotation, growth)
        }
    };
    let grown = |parameter, factor| values.get(parameter) * factor;
    values
        .with(MaskParameter::PositionX, place.0)
        .with(MaskParameter::PositionY, place.1)
        .with(
            MaskParameter::Rotation,
            values.get(MaskParameter::Rotation) + turn,
        )
        .with(MaskParameter::Width, grown(MaskParameter::Width, growth.0))
        .with(
            MaskParameter::Height,
            grown(MaskParameter::Height, growth.1),
        )
        .with(MaskParameter::Scale, grown(MaskParameter::Scale, growth.2))
        .with(
            MaskParameter::Feather,
            grown(MaskParameter::Feather, growth.2),
        )
        .with(
            MaskParameter::Expansion,
            grown(MaskParameter::Expansion, growth.2),
        )
}

#[cfg(test)]
mod tests;
