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
use color::Profile;
use std::{any::Any, sync::Arc};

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

essence::essence! {
    enum SteadyMode { Smooth, Tripod, Object(part) }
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

essence::essence! {
    enum EdgeCover { Neighbors, Zoom }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Steadiness {
    mode: SteadyMode,
    strength: f32,
    most_zoom: f32,
    edges: EdgeCover,
}

essence::essence! {
    struct Steadiness { mode, strength, most_zoom, edges }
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

essence::essence! {
    struct SteadyOrder { source, steadiness, span }
}

/// Куда выправленный кадр сдвинул точки снятого. Единица — ширина картинки, ноль — её середина;
/// время — время файла. Тот, кто ответ посчитал, узнаёт в нём свой (`Any`): документу о движке знать незачем.
pub trait SteadyPath: Any + std::fmt::Debug + essence::Essence + Send + Sync {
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

essence::essence! { struct SteadyPicture(path) }

impl SteadyPicture {
    pub fn new(path: Arc<dyn SteadyPath>) -> Self {
        Self(path)
    }

    pub fn path(&self) -> &(dyn SteadyPath + 'static) {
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
    /// Как читать цвет файла: движение ищут по картинке.
    pub profile: Option<Profile>,
    /// Путь предмета, который держат на месте.
    pub held: Option<MotionPath>,
}

impl SteadyQuestion {
    /// О том же ли материале речь, пусть и в другом отрезке или с другой силой. Прежний ответ о нём ближе к правде, чем снятый кадр.
    fn is_about_same(&self, other: &Self) -> bool {
        self.file == other.file && self.profile == other.profile && self.held == other.held
    }
}

/// Ответы на просьбы монтажа.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SteadyPictures(Arc<[(SteadyQuestion, Told<SteadyPicture>)]>);

impl SteadyPictures {
    /// Ответа ещё нет — отдаёт прежний о том же материале, самый свежий: он стоит на экране, пока считается новый. Такой помечен, и подтвердить по нему правку нельзя.
    pub fn told(&self, question: &SteadyQuestion) -> Told<SteadyPicture> {
        match self.answer(question) {
            None | Some(Told::NotReady) => {
                let known = self.0.iter().rev();
                let mut same = known.filter(|(known, _)| known.is_about_same(question));
                let earlier = same.find_map(|(_, told)| told.peek().cloned());
                earlier.map_or(Told::NotReady, Told::Rough)
            }
            Some(told) => told.clone(),
        }
    }

    /// Последнее слово именно об этом вопросе. Внешнее `None` — его ещё не сказали: ответ не посчитан или ему больше не верят. Внутреннее — убрать тряску не вышло.
    pub fn settled(&self, question: &SteadyQuestion) -> Option<Option<&SteadyPicture>> {
        match self.answer(question)? {
            Told::Exact(picture) => Some(picture.as_ref()),
            Told::Rough(_) | Told::NotReady => None,
        }
    }

    fn answer(&self, question: &SteadyQuestion) -> Option<&Told<SteadyPicture>> {
        let mut known = self.0.iter();
        let (_, told) = known.find(|(known, _)| known == question)?;
        Some(told)
    }

    /// Те же ответы вместе с этим: он свежее всех.
    #[must_use]
    pub fn with(&self, question: SteadyQuestion, told: Told<SteadyPicture>) -> Self {
        let known = self.0.iter().filter(|(known, _)| *known != question);
        let mut known: Vec<_> = known.cloned().collect();
        known.push((question, told));
        Self(known.into())
    }

    /// Только ответы на эти вопросы и те, что стоят на экране вместо ещё не посчитанных.
    #[must_use]
    pub fn only_for(&self, asked: &[SteadyQuestion]) -> Self {
        let waiting: Vec<_> = asked
            .iter()
            .filter(|asked| self.settled(asked).is_none())
            .collect();
        let is_needed = |known: &SteadyQuestion| {
            asked.contains(known) || waiting.iter().any(|asked| asked.is_about_same(known))
        };
        let known = self.0.iter();
        known
            .filter(|(known, _)| is_needed(known))
            .cloned()
            .collect()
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
