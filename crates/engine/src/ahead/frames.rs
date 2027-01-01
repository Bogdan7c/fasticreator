//! Готовые кадры монтажа: какие куски стоит нарисовать впрок и в каком порядке.
//!
//! Кусок узнают по отпечатку того, что в нём нарисовано: поправили монтаж — у тронутых кусков отпечатки другие, а остальные по-прежнему готовы. Тяжёлым кусок считают по замеру, и
//! пока его нет, сперва взвешивают.
use crate::{
    cache_folder::cache_folder,
    cache_kind::CacheKind,
    frame_costs::{Footage, FrameCosts, Pace, SeenAs},
    model::{
        project::{Place, Project},
        time::TimeRange,
    },
    timeline::to_project_time,
};
use media_engine::{
    films::{FilmFormat, FilmQuality, FilmStyle},
    stacks::{StackGrid, StackOrder, StackPrint, StackShelf, Survey, SurveyedPart},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::PixelSize,
};
use protocol::{Revision, VariantId};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

/// Столько кусков взвешивает один помощник: чаще отвечать незачем, реже — долго ждать.
const WEIGHED_AT_ONCE: usize = 8;

/// На какую полку класть кадры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FramesShelf {
    /// Для обычного показа.
    Playback,
    /// Для проверки по исходникам.
    Originals,
}

impl FramesShelf {
    pub const fn kind(self) -> CacheKind {
        match self {
            Self::Playback => CacheKind::Frames,
            Self::Originals => CacheKind::Originals,
        }
    }

    pub fn folder(self) -> PathBuf {
        cache_folder(self.kind().folder())
    }
}

/// Какие куски монтажа рисовать впрок, пока о них не просили.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhichFrames {
    /// Никакие, и готовые не показывать.
    Nothing,
    /// Те, что компьютер не успевает показать вживую.
    WhatIsSlow,
    Everything,
    /// Только те, о которых попросили.
    OnlyAsked,
}

/// Размер готовых кадров.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameScale {
    AsMontage,
    Half,
}

/// Какие кадры человек велел готовить и когда считать, что компьютер не успевает.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRules {
    pub which: WhichFrames,
    /// С какой доли времени кадра, в процентах, компьютер считается не успевающим.
    pub slow_percent: u32,
    pub scale: FrameScale,
}

impl FrameRules {
    /// Дольше этого кадр рисоваться не должен. `frame` — сколько он стоит на экране.
    pub fn slow_after(&self, frame: Duration) -> Duration {
        frame * self.slow_percent / 100
    }

    /// Размер готового кадра для монтажа с кадром `montage`.
    pub fn frame_size(&self, montage: PixelSize) -> PixelSize {
        // Половинки цвета кодеру не нужны: стороны остаются чётными.
        let side = |side: u32| match self.scale {
            FrameScale::AsMontage => side,
            FrameScale::Half => (side / 4 * 2).max(2),
        };
        PixelSize {
            width: side(montage.width),
            height: side(montage.height),
        }
    }

    /// Не успевает ли компьютер показать такой кадр.
    fn is_slow(&self, pace: Pace, rate: FrameRate) -> bool {
        let frame = Duration::from_secs(rate.denominator.into()) / rate.numerator.max(1);
        match pace {
            Pace::Stumbles => true,
            Pace::Takes(cost) => Duration::from_micros(cost) > self.slow_after(frame),
        }
    }
}

/// Как монтаж показывают.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub size: PixelSize,
    pub footage: Footage,
}

impl Shown {
    pub const fn seen(self) -> SeenAs {
        SeenAs {
            width: self.size.width,
            footage: self.footage,
        }
    }
}

/// Какой монтаж какой версии на экране. По ней просьба об отрезке узнаёт, о нём ли она.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenVersion {
    pub variant: VariantId,
    pub revision: Revision,
    /// Главный монтаж или содержимое графики, в каком виде и формате.
    pub place: Place,
}

impl SeenVersion {
    /// Тот же монтаж, хотя бы и другой версии.
    pub fn is_same_montage(&self, other: &Self) -> bool {
        self.variant == other.variant && self.place == other.place
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FrameJob {
    Render(FramesShelf, StackOrder),
    /// Узнать, сколько стоят кадры этих кусков, если показывать их в таком размере.
    Weigh {
        parts: Vec<(i64, StackPrint)>,
        shown: Shown,
    },
}

/// Как обстоят дела у места монтажа. Место, которое и так играет плавно, сюда не попадает.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Readiness {
    /// Идёт с диска.
    Ready,
    /// Готовится прямо сейчас; доля от 0 до 1.
    Rendering(f32),
    /// Дойдёт очередь.
    Waiting,
}

/// Что решили о куске для обычного показа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ready,
    /// Его стоит нарисовать.
    Wanted,
    /// Неизвестно, успевает ли он сам.
    Unweighed,
    /// Играет и так, ещё не досчитан или не вышел.
    Nothing,
}

/// Кадры куска для проверки по исходникам.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginalState {
    Ready,
    Missing,
    /// Таким форматом не вышло: играет вживую.
    Failed,
}

/// Кусок, в котором что-то нарисовано.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlannedPart {
    pub number: i64,
    pub range: MediaRange,
    pub whole: StackPrint,
    /// Не всё, что должно быть в кадре, посчитано: рисовать его рано.
    pub is_waiting: bool,
    /// Самая высокая склейка под тем слоем, который сейчас правят, если её ещё нет.
    lower: Option<StackPrint>,
    pub verdict: Verdict,
    pub original: OriginalState,
}

/// Что решили о монтаже на экране.
#[derive(Clone, Debug)]
struct About {
    version: SeenVersion,
    /// Документ, каким он на экране: его отдают помощнику.
    document: Arc<Project>,
    /// Все склейки монтажа, на любой высоте.
    survey: Arc<Survey>,
    grid: StackGrid,
    canvas: PixelSize,
    rules: FrameRules,
    style: FilmStyle,
    shown: Shown,
}

/// Какие куски готовы и каких не хватает.
#[derive(Clone, Debug, Default)]
pub struct FramesPlan {
    /// `None` — ни о чём ещё не спрашивали.
    about: Option<About>,
    /// По порядку.
    parts: Vec<PlannedPart>,
    strip: Strip,
}

/// Полоса готового: места по порядку, без наложений. Соседние в одном состоянии слиты.
pub type Strip = Arc<[(TimeRange, Readiness)]>;

impl PartialEq for FramesPlan {
    fn eq(&self, other: &Self) -> bool {
        let is_same = match (&self.about, &other.about) {
            (None, None) => true,
            (Some(own), Some(other)) => {
                own.version == other.version
                    && Arc::ptr_eq(&own.document, &other.document)
                    && Arc::ptr_eq(&own.survey, &other.survey)
                    && own.rules == other.rules
                    && own.style == other.style
                    && own.shown == other.shown
            }
            _ => false,
        };
        is_same && self.parts == other.parts
    }
}

impl FramesPlan {
    /// Всё, что стоит сделать, по срочности: от плейхеда до конца, а потом назад от него.
    pub fn in_order(&self, playhead: MediaTime) -> Vec<FrameJob> {
        let Some(about) = &self.about else {
            return Vec::new();
        };
        let here = about.grid.place(playhead).0;
        let mut weighing = self.weighing(about, here);
        let mut jobs = Vec::new();
        for part in self.around(here) {
            match part.verdict {
                Verdict::Ready | Verdict::Nothing => {}
                // Взвешивают сразу по нескольку, начиная с этого.
                Verdict::Unweighed => jobs.append(&mut weighing),
                Verdict::Wanted => {
                    // Под плейхедом сначала то, что лежит под правкой: её, скорее всего, продолжат.
                    let lower = part.lower.filter(|_| part.number == here);
                    let prints = [lower, Some(part.whole)].into_iter().flatten();
                    jobs.extend(prints.map(|print| about.playback(part.number, print)));
                }
            }
        }
        jobs
    }

    fn around(&self, here: i64) -> impl Iterator<Item = &PlannedPart> {
        let split = self.parts.partition_point(|part| part.number < here);
        let (behind, ahead) = self.parts.split_at(split);
        ahead.iter().chain(behind.iter().rev())
    }

    fn weighing(&self, about: &About, here: i64) -> Vec<FrameJob> {
        let unknown = self.around(here);
        let unknown = unknown.filter(|part| part.verdict == Verdict::Unweighed);
        let unknown: Vec<_> = unknown.map(|part| (part.number, part.whole)).collect();
        let jobs = unknown
            .chunks(WEIGHED_AT_ONCE)
            .map(|parts| FrameJob::Weigh {
                parts: parts.to_vec(),
                shown: about.shown,
            });
        jobs.collect()
    }

    /// Куски отрезка, которых ещё нет на полке проверки по исходникам, по порядку: их и посмотрят подряд.
    pub fn originals_within(&self, range: MediaRange) -> Vec<FrameJob> {
        let Some(about) = &self.about else {
            return Vec::new();
        };
        let missing = self.within(range);
        let missing = missing.filter(|part| part.original == OriginalState::Missing);
        let jobs = missing.map(|part| {
            let order = StackOrder {
                part: part.number,
                print: part.whole,
                size: about.canvas,
                style: checking(about.style),
            };
            FrameJob::Render(FramesShelf::Originals, order)
        });
        jobs.collect()
    }

    /// Куски, которые попали в отрезок хоть краем.
    pub fn within(&self, range: MediaRange) -> impl Iterator<Item = &PlannedPart> {
        // Спрашивают об этом и под кадром окна, а кусков у длинного монтажа тысячи: до первого нужного их не обходят.
        let first = self
            .parts
            .partition_point(|part| part.range.end <= range.start);
        let parts = self.parts[first..].iter();
        parts.take_while(move |part| part.range.start < range.end)
    }

    /// Кусок по его номеру. `None` — в нём ничего не нарисовано.
    pub fn part(&self, number: i64) -> Option<&PlannedPart> {
        let place = self.parts.binary_search_by_key(&number, |part| part.number);
        place.ok().map(|place| &self.parts[place])
    }

    /// Нужно ли ещё начатое ради обычного показа.
    pub fn still_wants(&self, job: &FrameJob) -> bool {
        let Some(about) = &self.about else {
            return false;
        };
        match job {
            FrameJob::Render(_, order) => {
                about.rules.which != WhichFrames::Nothing && self.has(order.print)
            }
            // Правка меняет и отпечатки: взвешенное после неё ничего бы не сказало.
            FrameJob::Weigh { parts, .. } => {
                let mut parts = parts.iter();
                about.rules.which == WhichFrames::WhatIsSlow
                    && parts.all(|(number, print)| {
                        self.part(*number).is_some_and(|part| part.whole == *print)
                    })
            }
        }
    }

    /// Есть ли в монтаже такая склейка, на любой высоте.
    pub fn has(&self, print: StackPrint) -> bool {
        let about = self.about.as_ref();
        about.is_some_and(|about| about.survey.parts.iter().any(|part| part.contains(print)))
    }

    /// Чем и как рисовать: документ, каким он на экране. `None` — ни о чём ещё не спрашивали.
    pub fn document(&self) -> Option<&Arc<Project>> {
        self.about.as_ref().map(|about| &about.document)
    }

    pub fn version(&self) -> Option<&SeenVersion> {
        self.about.as_ref().map(|about| &about.version)
    }

    /// Что видно на полосе над линейкой, не считая того, что рисуют прямо сейчас: об этом скажет [`Self::place_of`]. Составлена она заранее, вместе с планом: окно спрашивает о ней в каждом
    /// кадре.
    pub const fn strip(&self) -> &Strip {
        &self.strip
    }

    /// Где на полосе кусок, который рисуют прямо сейчас. `None` — там его не показывают: он уже готов, или рисуют не его, а то, что под ним.
    pub fn place_of(&self, order: &StackOrder) -> Option<TimeRange> {
        let is_shown = |about: &About| about.rules.which != WhichFrames::Nothing;
        self.about.as_ref().filter(|about| is_shown(about))?;
        let part = self.part(order.part)?;
        let is_drawn = part.whole == order.print && part.verdict != Verdict::Ready;
        is_drawn.then(|| project_range(part.range))
    }

    /// То же о проверке отрезка `range` по исходникам. `None` — рисуют не его.
    pub fn checked_place_of(&self, order: &StackOrder, range: MediaRange) -> Option<TimeRange> {
        let mut parts = self.within(range);
        let part = parts.find(|part| part.number == order.part)?;
        let is_drawn = part.whole == order.print && part.original != OriginalState::Ready;
        is_drawn.then(|| project_range(part.range))
    }

    /// То же по кускам: так об этом рассказывают программам. `rendering` — что рисуют прямо сейчас и какая доля готова.
    pub fn readiness(&self, rendering: Option<(StackPrint, f32)>) -> Vec<(MediaRange, Readiness)> {
        let is_off = |about: &About| about.rules.which == WhichFrames::Nothing;
        if self.about.as_ref().is_none_or(is_off) {
            return Vec::new();
        }
        let parts = self.parts.iter().filter_map(|part| {
            let current = rendering.filter(|(print, _)| *print == part.whole);
            let current = current.filter(|_| part.verdict != Verdict::Ready);
            let readiness = current.map(|(_, done)| Readiness::Rendering(done));
            Some((part.range, readiness.or_else(|| part.readiness())?))
        });
        parts.collect()
    }

    /// То же о проверке отрезка по исходникам. Куска, который не вышел, здесь нет: он играет вживую.
    pub fn originals_readiness(
        &self,
        range: MediaRange,
        rendering: Option<(StackPrint, f32)>,
    ) -> Vec<(MediaRange, Readiness)> {
        let parts = self.within(range).filter_map(|part| {
            let current = rendering.filter(|(print, _)| *print == part.whole);
            let readiness = match (part.original, current) {
                (OriginalState::Ready, _) => Readiness::Ready,
                (_, Some((_, done))) => Readiness::Rendering(done),
                (OriginalState::Failed, None) => return None,
                (OriginalState::Missing, None) => Readiness::Waiting,
            };
            Some((part.range, readiness))
        });
        parts.collect()
    }

    /// О скольких кусках решили именно так.
    pub fn count(&self, verdict: Verdict) -> usize {
        let parts = self.parts.iter();
        parts.filter(|part| part.verdict == verdict).count()
    }
}

impl PlannedPart {
    /// Что о нём видно на полосе. `None` — ничего: играет и так.
    const fn readiness(&self) -> Option<Readiness> {
        match self.verdict {
            Verdict::Ready => Some(Readiness::Ready),
            Verdict::Wanted => Some(Readiness::Waiting),
            Verdict::Unweighed | Verdict::Nothing => None,
        }
    }
}

fn project_range(range: MediaRange) -> TimeRange {
    TimeRange::assume(to_project_time(range.start), to_project_time(range.end))
}

/// Сливает соседние места в одном состоянии: полоса не рябит стыками.
pub fn merged(spans: impl IntoIterator<Item = (MediaRange, Readiness)>) -> Strip {
    let mut strip: Vec<(TimeRange, Readiness)> = Vec::new();
    for (range, readiness) in spans {
        let range = project_range(range);
        match strip.last_mut() {
            Some((last, known)) if *known == readiness && last.end() == range.start() => {
                *last = TimeRange::assume(last.start(), range.end());
            }
            _ => strip.push((range, readiness)),
        }
    }
    strip.into()
}

impl About {
    fn playback(&self, part: i64, print: StackPrint) -> FrameJob {
        let order = StackOrder {
            part,
            print,
            size: self.rules.frame_size(self.canvas),
            style: self.style,
        };
        FrameJob::Render(FramesShelf::Playback, order)
    }
}

/// Проверяют цвет: на качестве здесь не экономят.
pub const fn checking(style: FilmStyle) -> FilmStyle {
    FilmStyle {
        quality: FilmQuality::High,
        ..style
    }
}

/// Полки готовых кадров. Копия указывает на те же полки.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameShelves {
    pub playback: StackShelf,
    pub originals: StackShelf,
}

impl FrameShelves {
    /// Полки этой программы. Читают их папки: открывать не в кадре окна.
    pub fn of_system() -> Self {
        Self {
            playback: StackShelf::open(FramesShelf::Playback.folder()),
            originals: StackShelf::open(FramesShelf::Originals.folder()),
        }
    }

    /// Полки, на которых ничего нет.
    pub fn absent() -> Self {
        Self {
            playback: StackShelf::open("/nonexistent".into()),
            originals: StackShelf::open("/nonexistent".into()),
        }
    }

    pub const fn of(&self, shelf: FramesShelf) -> &StackShelf {
        match shelf {
            FramesShelf::Playback => &self.playback,
            FramesShelf::Originals => &self.originals,
        }
    }
}

/// Монтаж и всё, что решают о нём в вопросе.
pub(super) struct Montage<'a> {
    pub version: SeenVersion,
    pub document: &'a Arc<Project>,
    pub survey: &'a Arc<Survey>,
    /// Разбор до последней правки: по нему видно, какой слой меняют.
    pub before: Option<&'a Survey>,
    pub grid: StackGrid,
    pub rate: FrameRate,
    pub canvas: PixelSize,
}

/// Как велели готовить.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wish {
    pub rules: FrameRules,
    /// Готовить ли, пока не просили.
    pub in_background: bool,
    pub style: FilmStyle,
    pub shown: Shown,
}

/// Что известно о кусках.
pub(super) struct Learned<'a> {
    pub shelves: &'a FrameShelves,
    pub costs: &'a FrameCosts,
    /// Что было известно о кусках до правок, по номерам. Тяжёлый кусок после правки почти всегда остаётся тяжёлым: взвешивать его заново — только терять время.
    pub paces: &'a HashMap<i64, Pace>,
    /// Куски, о которых попросили.
    pub asked: &'a HashSet<StackPrint>,
    /// Куски, цену которых узнать не удалось: играют вживую, пока сами себя не покажут.
    pub unweighed: &'a HashSet<StackPrint>,
    /// Что не вышло и каким форматом. Второй раз тем же не пишут: итог был бы прежним.
    pub failed: &'a HashSet<(StackPrint, FilmFormat)>,
}

/// Составляет план. Диска здесь нет: полки помнят, что на них лежит.
pub(super) fn plan(montage: &Montage<'_>, wish: &Wish, learned: &Learned<'_>) -> FramesPlan {
    let format = wish.style.format;
    let has_failed = |print: StackPrint| learned.failed.contains(&(print, format));
    let is_doable =
        |print: &StackPrint| !learned.shelves.playback.has(*print) && !has_failed(*print);
    let parts = montage.survey.parts.iter().filter_map(|part| {
        let whole = part.whole()?;
        let before = usize::try_from(part.number).ok();
        let before = before.and_then(|number| montage.before?.parts.get(number));
        let lower = before.and_then(|before| part.below_change(before));
        Some(PlannedPart {
            number: part.number,
            range: part.range,
            whole,
            is_waiting: part.is_waiting(),
            lower: lower.filter(is_doable),
            verdict: verdict_on(part, whole, montage.rate, (wish, learned)),
            original: if learned.shelves.originals.has(whole) {
                OriginalState::Ready
            } else if has_failed(whole) {
                OriginalState::Failed
            } else {
                OriginalState::Missing
            },
        })
    });
    let parts: Vec<_> = parts.collect();
    let is_off = wish.rules.which == WhichFrames::Nothing;
    let shown = parts.iter().filter(|_| !is_off);
    let shown = shown.filter_map(|part| Some((part.range, part.readiness()?)));
    FramesPlan {
        strip: merged(shown),
        parts,
        about: Some(About {
            version: montage.version,
            document: Arc::clone(montage.document),
            survey: Arc::clone(montage.survey),
            grid: montage.grid,
            canvas: montage.canvas,
            rules: wish.rules,
            style: wish.style,
            shown: wish.shown,
        }),
    }
}

fn verdict_on(
    part: &SurveyedPart,
    whole: StackPrint,
    rate: FrameRate,
    (wish, learned): (&Wish, &Learned<'_>),
) -> Verdict {
    if learned.shelves.playback.has(whole) {
        return Verdict::Ready;
    }
    let which = wish.rules.which;
    let is_settled = !part.is_waiting() && !learned.failed.contains(&(whole, wish.style.format));
    if !is_settled || which == WhichFrames::Nothing {
        return Verdict::Nothing;
    }
    if learned.asked.contains(&whole) {
        return Verdict::Wanted;
    }
    if !wish.in_background {
        return Verdict::Nothing;
    }
    let is_slow = |pace: &Pace| wish.rules.is_slow(*pace, rate);
    match which {
        WhichFrames::Nothing | WhichFrames::OnlyAsked => Verdict::Nothing,
        WhichFrames::Everything => Verdict::Wanted,
        WhichFrames::WhatIsSlow => match learned.costs.of(whole, wish.shown.seen()) {
            Some(pace) if is_slow(&pace) => Verdict::Wanted,
            Some(_) => Verdict::Nothing,
            None if learned.paces.get(&part.number).is_some_and(is_slow) => Verdict::Wanted,
            None if learned.unweighed.contains(&whole) => Verdict::Nothing,
            None => Verdict::Unweighed,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Полоса не рябит стыками: соседние места в одном состоянии — одно место. А через промежуток не сливаются и одинаковые.
    #[test]
    fn neighbours_in_the_same_state_become_one_span() {
        let range =
            |start, end| MediaRange::new(MediaTime::from_ticks(start), MediaTime::from_ticks(end));
        let (ready, waiting) = (Readiness::Ready, Readiness::Waiting);
        let strip = merged([
            (range(0, 3), ready),
            (range(3, 6), ready),
            (range(6, 9), waiting),
            (range(12, 15), waiting),
        ]);
        let expected = [
            (project_range(range(0, 6)), ready),
            (project_range(range(6, 9)), waiting),
            (project_range(range(12, 15)), waiting),
        ];
        assert_eq!(strip[..], expected);
    }
}
