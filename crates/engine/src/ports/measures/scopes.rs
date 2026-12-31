//! Чтение `color.scopes`: цветовые приборы числами. Считают их те же счётчики видеокарты, по которым приборы рисует окно.
use super::{FrameTold, described as measured, told};
use crate::{
    model::project::Place,
    ports::{
        asker::Asker,
        frames::{ColourNotes, FrameCraft, FrameInput, FrameOrder, Handing, IfLacking, Look},
        frames::{Quality, Room, frame_of, shown_color},
        input,
        studio::go_on,
        workshop::Kit,
    },
};
use kernel::ReadingAsked;
use media_engine::scopes::{Direction, ScopeNumbers, Subject, WaveColumn};
use operations::wire::{
    ids::{ClipRef, EffectRef},
    time::Moment,
};
use protocol::{Capability, ColorMeaning, Refusal, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    num::{NonZeroU16, NonZeroUsize},
    sync::atomic::AtomicBool,
};

pub(in crate::ports) const SCOPES: &str = "color.scopes";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ScopesInput {
    /// Момент монтажа.
    at: Moment,
    /// Размер, в котором кадр рисуют и считают. Не назван — кадр проекта.
    #[serde(default)]
    within: Option<Room>,
    #[serde(default)]
    quality: Quality,
    #[serde(default)]
    if_lacking: IfLacking,
    /// Стадия: готовый кадр, без правок, до или после одной из них. Стадии называет `color.path`.
    #[serde(default)]
    look: Look,
    /// Считать только место, на которое действует клип или его правка. Не названо — весь кадр.
    #[serde(default)]
    place: Option<PlaceInput>,
    /// На сколько частей делить шкалу гистограммы. Чем больше, тем подробнее.
    #[serde(default = "usual_levels")]
    #[schemars(range(min = 1, max = 256))]
    levels: NonZeroU16,
    /// На сколько столбцов делить кадр в волне. У узкого кадра их может выйти меньше.
    #[serde(default = "usual_columns")]
    #[schemars(range(min = 1, max = 512))]
    columns: NonZeroU16,
}

#[derive(Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlaceInput {
    clip: ClipRef,
    #[serde(default)]
    effect: Option<EffectRef>,
}

/// Подробностей, которых хватает на вопрос «что с картинкой», а ответ остаётся коротким.
const USUAL: NonZeroU16 = NonZeroU16::new(32).unwrap();
/// Карта различает столько ступеней яркости: подробнее делить нечего.
const MOST_LEVELS: NonZeroU16 = NonZeroU16::new(256).unwrap();
/// Больше столбцов волны в ответе не бывает: он обязан остаться коротким.
const MOST_COLUMNS: NonZeroU16 = NonZeroU16::new(512).unwrap();

const fn usual_levels() -> NonZeroU16 {
    USUAL
}

const fn usual_columns() -> NonZeroU16 {
    USUAL
}

#[derive(Serialize, JsonSchema)]
struct ScopesTold {
    frame: FrameTold,
    /// Цвет, который считали: сигнал экрана.
    color: ColorMeaning,
    /// Посчитано ли только место, которое назвали в `place`.
    is_only_place: bool,
    /// Сколько точек посчитано. Большой кадр считают не каждой точкой.
    points: u32,
    /// Доля точек, где в белое упёрлись все три цвета.
    burnt: f32,
    /// Доля точек, где в чёрное упёрлись все три цвета.
    crushed: f32,
    /// Доли точек по шкале от чёрного к белому.
    histogram: Planes<Vec<f32>>,
    /// Нижний и верхний край следа в каждом столбце, слева направо, от 0 до 1. Сотая часть точек с каждого края не считается. Пусто — в
    /// столбце считать было нечего.
    waveform: Planes<Vec<Option<[f32; 2]>>>,
    vectorscope: Vectorscope,
}

#[derive(Serialize, JsonSchema)]
struct Planes<T> {
    red: T,
    green: T,
    blue: T,
    luma: T,
}

impl<T> Planes<T> {
    fn of<From>(planes: &[From; 4], told: impl Fn(&From) -> T) -> Self {
        let [red, green, blue, luma] = planes.each_ref().map(told);
        Self {
            red,
            green,
            blue,
            luma,
        }
    }
}

#[derive(Serialize, JsonSchema)]
struct Vectorscope {
    /// Доля точек без цвета.
    neutral: f32,
    /// Направления, в которых есть цвет.
    directions: Vec<DirectionTold>,
}

/// Сектор прибора.
#[derive(Serialize, JsonSchema)]
struct DirectionTold {
    /// Где сектор начинается, градусы против часовой стрелки от «вправо», как на приборе.
    from_degrees: f32,
    to_degrees: f32,
    /// Доля точек.
    share: f32,
    /// Насыщенность: расстояние от середины прибора в долях его ширины.
    mean: f32,
    most: f32,
}

/// Разобранная просьба.
pub(in crate::ports) struct Question {
    picture: FrameOrder,
    place: Option<FrameOrder>,
    levels: usize,
    columns: NonZeroUsize,
}

impl Question {
    pub fn read(asked: &ReadingAsked<'_>, asker: Asker) -> Result<Self, Refusal> {
        let input: ScopesInput = input::read(asked.input)?;
        let about = (&asked.frozen, Place::MAIN);
        let order = |look, asker| {
            let frame = FrameInput {
                at: input.at.clone(),
                within: input.within,
                quality: input.quality,
                if_lacking: input.if_lacking,
                look,
            };
            frame_of(frame, about, Handing::Texture, asker).map(|(_, order)| order)
        };
        let place = input.place.clone().map(|own| Look::Reach {
            clip: own.clip,
            effect: own.effect,
        });
        Ok(Self {
            // Кадр места нужен только счёту: в снимки просившему он попасть не должен.
            place: place
                .map(|place| order(place, Asker::nobody()))
                .transpose()
                .map_err(in_own_words)?,
            picture: order(input.look, asker)?,
            levels: usize::from(input.levels.min(MOST_LEVELS).get()),
            columns: input.columns.min(MOST_COLUMNS).into(),
        })
    }

    pub fn answer(
        self,
        craft: &mut FrameCraft,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Value, Refusal> {
        let place = self
            .place
            .map(|order| craft.draw(order, ColourNotes::Skip, kit, stop));
        let place = place.transpose()?;
        let drawn = craft.draw(self.picture, ColourNotes::Skip, kit, stop)?;
        go_on(stop)?;
        let subject = Subject {
            within: place.as_ref().map(|place| &place.frame.texture),
            ..Subject::from(&drawn.frame.texture)
        };
        let pending = craft.scopes(kit).measure(subject);
        let numbers = pending.and_then(|pending| pending.wait());
        let numbers = numbers.map_err(|error| input::engine_failed(&error))?;
        let is_only_place = place.is_some();
        // Место, которое нашли не до конца, портит числа так же, как и сама картинка.
        let facts = match place {
            Some(place) => drawn.facts.along_with(place.facts),
            None => drawn.facts,
        };
        told(&ScopesTold {
            frame: FrameTold::of(&facts),
            color: shown_color(),
            is_only_place,
            points: numbers.points,
            burnt: numbers.extremes.burnt,
            crushed: numbers.extremes.crushed,
            histogram: Planes::of(&numbers.histogram, |plane| {
                in_parts(plane, self.levels, numbers.points)
            }),
            waveform: Planes::of(&numbers.wave, |plane| in_columns(plane, self.columns)),
            vectorscope: vectorscope(&numbers),
        })
    }
}

/// Место — это кадр с особым видом, но просивший назвал его в `place`.
fn in_own_words(refusal: Refusal) -> Refusal {
    match refusal.field.as_deref() {
        Some("look.clip") => refusal.in_field("place.clip"),
        Some("look.effect") => refusal.in_field("place.effect"),
        _ => refusal,
    }
}

fn share(points: u32, of: u32) -> f32 {
    points as f32 / of.max(1) as f32
}

/// Складывает ступени шкалы в столько равных частей.
fn in_parts(levels: &[u32], parts: usize, points: u32) -> Vec<f32> {
    let edge = |part: usize| part * levels.len() / parts;
    (0..parts)
        .map(|part| {
            let own = &levels[edge(part)..edge(part + 1)];
            share(own.iter().sum(), points)
        })
        .collect()
}

/// Соседние столбцы вместе: от самого низкого края до самого высокого.
fn in_columns(columns: &[Option<WaveColumn>], parts: NonZeroUsize) -> Vec<Option<[f32; 2]>> {
    let parts = parts.get().min(columns.len());
    let edge = |part: usize| part * columns.len() / parts;
    (0..parts)
        .map(|part| {
            let own = columns[edge(part)..edge(part + 1)].iter().flatten();
            own.map(|column| [column.low, column.high])
                .reduce(|[low, high], own| [low.min(own[0]), high.max(own[1])])
        })
        .collect()
}

fn vectorscope(numbers: &ScopeNumbers) -> Vectorscope {
    let turn = 360.0 / numbers.directions.len().max(1) as f32;
    let told = |(place, own): (usize, &Direction)| DirectionTold {
        from_degrees: place as f32 * turn,
        to_degrees: (place + 1) as f32 * turn,
        share: share(own.points, numbers.points),
        mean: own.mean,
        most: own.most,
    };
    let directions = numbers.directions.iter().enumerate();
    Vectorscope {
        neutral: share(numbers.neutral, numbers.points),
        directions: directions
            .filter(|(_, own)| own.points > 0)
            .map(told)
            .collect(),
    }
}

pub(super) fn described() -> Capability {
    measured::<ScopesInput, ScopesTold>(
        SCOPES,
        "Цветовые приборы числами: гистограмма, волна, векторскоп и доля обрезанного. Стадию выбирает look, место — place. Считает \
         видеокарта, теми же счётчиками, по которым приборы рисует окно.",
        Right::ReadFrames,
        &super::ABOUT_FRAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_columns_are_joined_without_losing_anything() {
        let levels: Vec<u32> = (0..256).collect();
        let whole: u32 = levels.iter().sum();
        for parts in [1, 3, 32, 256] {
            let shares = in_parts(&levels, parts, whole);
            assert_eq!(shares.len(), parts);
            assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        }
        let column = |low, high| Some(WaveColumn { low, high });
        let columns = [column(0.2, 0.4), None, column(0.1, 0.3), None, None, None];
        let joined = in_columns(&columns, NonZeroUsize::new(2).unwrap());
        assert_eq!(joined, [Some([0.1, 0.4]), None]);
        let more = in_columns(&columns, NonZeroUsize::new(100).unwrap());
        assert_eq!(more.len(), 6, "лишних столбцов не придумывают");
    }
}
