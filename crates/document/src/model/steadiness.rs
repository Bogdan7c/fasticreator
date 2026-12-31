//! Стабилизация клипа: чего от неё хотят и что от неё получили.
//!
//! Сам расчёт — дело движка. Документ хранит только просьбу, а готовый ответ знает как перевод точек:
//! по нему титры, маски и ручки на экране едут вместе с выправленным кадром.
use super::{
    ids::{MediaId, ObjectId},
    knowledge::{Joining, Told},
    mask::MaskVector,
    media::MediaContentKey,
    time::{Time, TimeSpan},
    tracking::MotionPath,
};
use crate::model::inherit::inherits;
use std::sync::Arc;

/// Как должна вести себя камера.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SteadyMode {
    /// Едет плавно.
    #[default]
    Smooth,
    /// Стоит как на штативе.
    Tripod,
    /// Держит на месте отслеженный предмет.
    Object(ObjectId),
}

/// Чем закрыть края, которые открывает поправка.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EdgeCover {
    /// Тем, что камера сняла там чуть раньше или позже. Чего не сняла — приближением.
    #[default]
    Neighbors,
    /// Только приближением.
    Zoom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Steadiness {
    mode: SteadyMode,
    strength: f32,
    most_zoom: f32,
    edges: EdgeCover,
}

inherits!(Steadiness { mode, strength, most_zoom, edges; });

impl Default for Steadiness {
    fn default() -> Self {
        Self {
            mode: SteadyMode::Smooth,
            strength: Self::USUAL_STRENGTH,
            most_zoom: Self::USUAL_ZOOM,
            edges: EdgeCover::default(),
        }
    }
}

impl Steadiness {
    pub const USUAL_STRENGTH: f32 = 50.0;
    pub const USUAL_ZOOM: f32 = 15.0;
    /// Слабее — всё равно что выключено: для этого есть выключатель.
    pub const STRENGTHS: std::ops::RangeInclusive<f32> = 1.0..=100.0;
    pub const ZOOMS: std::ops::RangeInclusive<f32> = 1.0..=60.0;

    pub const fn mode(&self) -> SteadyMode {
        self.mode
    }

    /// Плавность в процентах. Важна только плавной камере.
    pub const fn strength(&self) -> f32 {
        self.strength
    }

    /// На сколько процентов самое большее приблизить картинку, чтобы спрятать края.
    pub const fn most_zoom(&self) -> f32 {
        self.most_zoom
    }

    pub const fn edges(&self) -> EdgeCover {
        self.edges
    }

    pub const fn with_edges(self, edges: EdgeCover) -> Self {
        Self { edges, ..self }
    }

    pub const fn with_mode(self, mode: SteadyMode) -> Self {
        Self { mode, ..self }
    }

    pub const fn with_strength(self, percent: f32) -> Self {
        let strength = within(percent, Self::STRENGTHS, Self::USUAL_STRENGTH);
        Self { strength, ..self }
    }

    pub const fn with_most_zoom(self, percent: f32) -> Self {
        let most_zoom = within(percent, Self::ZOOMS, Self::USUAL_ZOOM);
        Self { most_zoom, ..self }
    }
}

const fn within(percent: f32, range: std::ops::RangeInclusive<f32>, usual: f32) -> f32 {
    if percent.is_nan() {
        return usual;
    }
    percent.clamp(*range.start(), *range.end())
}

/// Просьба целиком: чей файл и как выровнять. Клипы с одинаковой просьбой получают один ответ.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SteadyOrder {
    pub source: MediaId,
    pub steadiness: Steadiness,
    /// Какой отрезок файла нужен. Куски одного ролика, которые стоят вплотную, просят его вместе:
    /// тогда на стыке кадр не прыгает, а приближение у них одно.
    pub span: TimeSpan,
}

/// Куда выправленный кадр сдвинул точки снятого. Единица — ширина картинки, ноль — её середина;
/// время — время файла.
pub trait SteadyPath: std::fmt::Debug + Send + Sync {
    /// Где теперь точка снятого кадра.
    fn place(&self, moment: Time, point: MaskVector) -> MaskVector;
    /// Какая точка снятого кадра теперь здесь.
    fn origin(&self, moment: Time, point: MaskVector) -> MaskVector;
    /// Во сколько раз кадр стал крупнее и на сколько градусов повёрнут.
    fn turn(&self, moment: Time) -> (f32, f32);
    /// Адрес самого ответа: по нему узнают один и тот же. Обёртка вокруг чужого ответа обязана назвать
    /// его адрес, а не свой: иначе повторённый ответ выглядел бы новым и сбрасывал план.
    fn address(&self) -> *const () {
        std::ptr::from_ref(self).cast()
    }
}

/// Готовый ответ. Копия дешёвая, а равны только копии одного и того же.
#[derive(Debug, Clone)]
pub struct SteadyPicture(Arc<dyn SteadyPath>);

impl SteadyPicture {
    pub fn new(path: Arc<dyn SteadyPath>) -> Self {
        Self(path)
    }

    pub fn path(&self) -> &dyn SteadyPath {
        self.0.as_ref()
    }
}

impl PartialEq for SteadyPicture {
    fn eq(&self, other: &Self) -> bool {
        // Адрес данных, а не таблицы методов: у одного типа таблиц бывает несколько.
        self.0.address() == other.0.address()
    }
}

/// Вопрос к стабилизации вместе с тем, от чего зависит ответ: с другим файлом или с поправленным путём предмета та же
/// просьба значит другое. Задаёт его [`Project::steady_question`](super::project::Project::steady_question).
#[derive(Debug, Clone, PartialEq)]
pub struct SteadyQuestion {
    pub order: SteadyOrder,
    pub file: MediaContentKey,
    /// Путь предмета, который держат на месте.
    pub held: Option<MotionPath>,
}

/// Ответы на просьбы монтажа.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SteadyPictures(Arc<[(SteadyQuestion, Told<SteadyPicture>)]>);

impl SteadyPictures {
    pub fn told(&self, question: &SteadyQuestion) -> Told<SteadyPicture> {
        let mut known = self.0.iter();
        known
            .find(|(known, _)| known == question)
            .map_or(Told::NotReady, |(_, told)| told.clone())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::model) fn in_words(&self) -> impl Iterator<Item = String> {
        let known = self.0.iter();
        known.map(|(question, told)| format!("{question:?}: {told:?}"))
    }

    /// Эти ответы вместе с тем, что выяснила служба, глядя на `seen`: принесла она `told`. `None` — нового ничего.
    pub(in crate::model) fn joined_by(&self, seen: &Self, told: &Self) -> Option<Self> {
        let joining = Joining {
            now: &self.0,
            seen: &seen.0,
            told: &told.0,
        };
        Some(Self(joining.joined(Told::eq)?.into()))
    }
}

impl FromIterator<(SteadyQuestion, Told<SteadyPicture>)> for SteadyPictures {
    fn from_iter<T>(told: T) -> Self
    where
        T: IntoIterator<Item = (SteadyQuestion, Told<SteadyPicture>)>,
    {
        Self(told.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_keeps_sane_numbers() {
        let wish = Steadiness::default()
            .with_strength(f32::NAN)
            .with_most_zoom(900.0);
        assert_eq!(wish.strength(), Steadiness::USUAL_STRENGTH);
        assert_eq!(wish.most_zoom(), 60.0);
    }
}
