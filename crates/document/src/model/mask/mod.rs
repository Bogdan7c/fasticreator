//! Маски: какую часть клипа видно или где действует эффект.
//!
//! Список масок одинаков у клипа и у эффекта ([`MaskOwner`]). Маска хранит свои ключи сама,
//! поэтому переезжает при копировании, вставке и разрезе вместе с владельцем.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `parameter` | Числовые ручки: имена, пределы, значения |
//! | `anchor` | Смена привязки без прыжка на экране |
//! | `contour` | Точки контура и правка его формы |
//! | `object` | Предмет, который показал человек |
//! | `plane` | Перевод места между клипом и кадром |
//! | `stack` | Список масок одного владельца |
mod anchor;
mod contour;
mod object;
mod parameter;
mod plane;
mod stack;

pub(crate) use contour::keeps_point;
pub use contour::{Contour, ContourPoint, MaskVector};
pub use object::{
    ClueSide, FixAction, FixFigure, FixStroke, MaskObject, ObjectClue, ObjectEdge, ObjectFix,
    SeenCells,
};
pub use parameter::{MaskParameter, MaskValues, WHOLE_CIRCLE};
pub use plane::MaskPlane;
pub use stack::MaskStack;

use anchor::AnchorChange;

use crate::file_stamp::ContentMark;
use crate::model::inherit::inherits;
use crate::model::weight::weighs;
use crate::model::{
    clip_style::ClipStyle,
    difference::compares,
    ids::{EffectId, MaskId},
    keyframe::{KeyframeError, KeyframeTrack, ParameterTracks, Retime},
    time::Time,
    tracking::Follow,
};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaskShape {
    /// Вырезанный предмет: где он на каждом кадре, находит сеть. Нужен файл, поэтому у титра и слоя такой
    /// маски не бывает.
    Object,
    Ellipse,
    Rectangle,
    /// Делит кадр прямой: видно половину над ней.
    Line,
    Contour,
    /// Точки похожего цвета, где бы они ни были. Цвет берётся у картинки перед эффектом, поэтому
    /// такая маска бывает только у эффекта.
    Color,
}

impl MaskShape {
    pub const ALL: [Self; 6] = [
        Self::Object,
        Self::Ellipse,
        Self::Rectangle,
        Self::Line,
        Self::Contour,
        Self::Color,
    ];

    /// Каким бывает значение у нетронутой маски в кадре `frame`. `None` — возвращать не к чему:
    /// место контура и цвет выбрал человек.
    pub fn usual_value(self, parameter: MaskParameter, frame: (f32, f32)) -> Option<f32> {
        let is_chosen_by_hand = match self {
            Self::Contour => matches!(
                parameter,
                MaskParameter::PositionX | MaskParameter::PositionY | MaskParameter::Path
            ),
            Self::Color => parameter == MaskParameter::Hue,
            Self::Object | Self::Ellipse | Self::Rectangle | Self::Line => false,
        };
        let usual = MaskTemplate::centered(self, frame).values;
        (!is_chosen_by_hand).then(|| usual.get(parameter))
    }

    pub const fn fits(self, owner: MaskOwner) -> bool {
        match self {
            Self::Color => matches!(owner, MaskOwner::Effect(_)),
            Self::Object | Self::Ellipse | Self::Rectangle | Self::Line | Self::Contour => true,
        }
    }

    /// Стоит ли фигура в каком-то месте. Маска по цвету ищет своё по всему кадру, а предмет стоит там, где он есть.
    pub const fn has_place(self) -> bool {
        !matches!(self, Self::Color | Self::Object)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Object => "Object",
            Self::Ellipse => "Circle",
            Self::Rectangle => "Rectangle",
            Self::Line => "Line",
            Self::Contour => "Contour",
            Self::Color => "Color range",
        }
    }
}

/// Что маска делает с теми, что стоят в списке раньше неё.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MaskOperation {
    #[default]
    Add,
    Subtract,
    /// Остаётся только общее место.
    Intersect,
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
    /// Форма, которую клип показывает другим: на неё садятся частицы, за неё они уходят. Самого клипа не режет.
    Silhouette,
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

inherits!(MaskSettings { enabled, operation, anchor, inverted; });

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
    /// Есть только у вырезанного предмета.
    pub object: Option<MaskObject>,
}

impl MaskTemplate {
    /// Простая фигура посреди кадра такого размера, чтобы её было легко схватить.
    pub fn centered(shape: MaskShape, frame: (f32, f32)) -> Self {
        let half = (frame.0 * 0.5, frame.1 * 0.5);
        let size = match shape {
            MaskShape::Ellipse => (half.0.min(half.1), half.0.min(half.1)),
            MaskShape::Rectangle
            | MaskShape::Line
            | MaskShape::Contour
            | MaskShape::Color
            | MaskShape::Object => half,
        };
        Self {
            shape,
            settings: MaskSettings::default(),
            values: MaskValues::default()
                .with(MaskParameter::Width, size.0)
                .with(MaskParameter::Height, size.1),
            contour: Contour::default(),
            object: None,
        }
    }

    /// Вся картинка, сколько бы места она ни занимала. `share` — насколько она видна сквозь остальные маски.
    pub fn whole_picture(share: f32) -> Self {
        let most = MaskParameter::Width.described().limits().most;
        let mut template = Self::centered(MaskShape::Rectangle, (most, most));
        template.values = template.values.with(MaskParameter::Opacity, share * 100.0);
        template
    }

    /// Маска по цвету. Не названные ручки пропускают всё.
    pub fn of_color(values: impl IntoIterator<Item = (MaskParameter, f32)>) -> Self {
        let set = |all: MaskValues, (parameter, value)| all.with(parameter, value);
        Self {
            shape: MaskShape::Color,
            settings: MaskSettings::default(),
            values: values.into_iter().fold(MaskValues::default(), set),
            contour: Contour::default(),
            object: None,
        }
    }

    /// Та же маска для списка, где уже есть другие. Цвет и фигура вместе означают «такой цвет вот
    /// здесь», поэтому первая встреча цвета с фигурами — пересечение, а не сложение.
    #[must_use]
    pub fn joining(mut self, stack: &MaskStack) -> Self {
        let is_color = |shape| shape == MaskShape::Color;
        let mut others = stack.masks().iter().map(|mask| is_color(mask.shape));
        if !stack.masks().is_empty() && others.all(|other| other != is_color(self.shape)) {
            self.settings.operation = MaskOperation::Intersect;
        }
        self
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
            object: None,
        }
    }

    /// Предмет, который показал человек.
    pub fn cut_out(object: MaskObject) -> Self {
        Self {
            shape: MaskShape::Object,
            settings: MaskSettings::default(),
            values: MaskValues::default(),
            contour: Contour::default(),
            object: Some(object),
        }
    }

    /// Контур без точек и предмет, который не назвали, ничего не ограничивают: такую маску не добавить.
    pub fn is_complete(&self) -> bool {
        let is_named = self.object.as_ref().is_some_and(MaskObject::is_named);
        match self.shape {
            MaskShape::Contour => !self.contour.points().is_empty(),
            MaskShape::Object => is_named,
            MaskShape::Ellipse | MaskShape::Rectangle | MaskShape::Line | MaskShape::Color => true,
        }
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
    pub object: Option<MaskObject>,
    /// Насколько видна сама фигура, от нуля до единицы. Это не ручка «Mask strength»: с нулевой
    /// силой маска ничего не ограничивает, а без фигуры не показывает ничего.
    pub presence: f32,
}

#[derive(Clone, PartialEq)]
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
    /// Предмет, за которым маска едет.
    follow: Option<Follow>,
    /// Предмет, который вырезан; только у фигуры [`MaskShape::Object`].
    object: Option<MaskObject>,
    /// На каком содержимом файла этот предмет показали.
    made_from: Option<ContentMark>,
}

/// По этому виду зовут файлы посчитанной физики, которые лежат рядом с проектами: лишнее слово здесь — и у всех людей она посчитается заново.
impl fmt::Debug for Mask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            id,
            shape,
            settings,
            values,
            contour,
            keyframes,
            poses,
            follow,
            object,
            // Картинку не меняет: это память о том, по какому видео посчитано.
            made_from: _,
        } = self;
        formatter
            .debug_struct("Mask")
            .field("id", id)
            .field("shape", shape)
            .field("settings", settings)
            .field("values", values)
            .field("contour", contour)
            .field("keyframes", keyframes)
            .field("poses", poses)
            .field("follow", follow)
            .field("object", object)
            .finish()
    }
}

compares!(Mask { shape, settings, values, contour, keyframes, poses, follow, object, made_from; id });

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
            follow: None,
            object: template.object,
            made_from: None,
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

    pub const fn follow(&self) -> Option<&Follow> {
        self.follow.as_ref()
    }

    pub const fn object(&self) -> Option<&MaskObject> {
        self.object.as_ref()
    }

    /// На каком содержимом файла показали вырезанный предмет.
    pub const fn made_from(&self) -> Option<ContentMark> {
        self.made_from
    }

    pub(crate) const fn set_made_from(&mut self, content: Option<ContentMark>) {
        self.made_from = content;
    }

    /// Меняет предмет или его край. `content` — что в файле сейчас. `false` — это маска другого вида или предмет не назван.
    pub(crate) fn set_object(&mut self, object: MaskObject, content: Option<ContentMark>) -> bool {
        let is_possible = self.shape == MaskShape::Object && object.is_named();
        if is_possible {
            // Новый край и правки кистью не значат, что человек заново показал предмет.
            let before = self.object.as_ref();
            if before.is_none_or(|before| !before.is_shown_as(&object)) {
                self.made_from = content;
            }
            self.object = Some(object);
        }
        is_possible
    }

    pub(crate) fn set_follow(&mut self, follow: Option<Follow>) {
        self.follow = follow.filter(|_| self.shape.has_place());
    }

    /// Ставит ручки так, чтобы маска осталась там, где её показала привязка. Анимированные ручки
    /// не трогает: у них нет одного значения.
    pub(crate) fn settle(&mut self, shown: &MaskValues) {
        for parameter in MaskParameter::ALL {
            let is_free = self.keyframes.track(parameter).is_none();
            if is_free && !matches!(parameter, MaskParameter::Path | MaskParameter::Opacity) {
                self.set_constant(parameter, shown.get(parameter));
            }
        }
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

    pub(crate) const fn keyframes_mut(&mut self) -> &mut MaskKeyframes {
        &mut self.keyframes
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
        let own = self.values.get(parameter);
        let knob = parameter.described().knob();
        Some(self.keyframes.settle(parameter, knob, &own, at))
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
        for parameter in self.keyframes.moving() {
            if let Some(value) = self.value_at(parameter, at) {
                values = values.with(parameter, value);
            }
        }
        MaskLook {
            shape: self.shape,
            settings: self.settings,
            values,
            contour: self.contour_at(at),
            object: self.object.clone(),
            presence: 1.0,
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
        if settings.anchor != self.settings.anchor {
            let change = AnchorChange::new(settings.anchor, clip_look);
            self.keyframes = change.keys(&self.keyframes, &self.values);
            self.values = change.values(&self.values);
            if let Some(follow) = &mut self.follow {
                follow.home = change.pose(&follow.home);
                follow.home_corners = follow.home_corners.map(|corner| change.place(corner));
            }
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
        let track = self.keyframes.track(MaskParameter::Path);
        if let Some(key) = track.and_then(|track| track.key_at(at)) {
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

    /// Всё, кроме ключей, становится как у `other`.
    fn take_constants_of(&mut self, other: &Self) {
        if self.contour.points().len() != other.contour.points().len() {
            // Прежние позы к новому числу точек не подходят.
            self.keyframes
                .retain(|parameter| parameter != MaskParameter::Path);
            self.poses.clear();
        }
        self.shape = other.shape;
        self.settings = other.settings;
        self.values = other.values;
        self.contour = other.contour.clone();
        self.follow = other.follow;
    }

    fn forget_animation(&mut self) {
        self.keyframes = MaskKeyframes::default();
        self.poses.clear();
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

    pub(crate) fn retime_animation(&mut self, moved: &Retime<'_>) {
        self.keyframes.retime(moved);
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

weighs!(Mask {
    heap: [contour, keyframes, poses, object],
    lists: [],
    plain: [id, shape, settings, values, follow, made_from],
    shared: [],
});

#[cfg(test)]
mod tests;
