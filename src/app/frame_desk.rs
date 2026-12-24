//! Готовые кадры монтажа: какие куски стоит нарисовать впрок и в каком порядке.
//!
//! Стол знает, что лежит на полке, сколько стоит каждый кусок и о чём просили. Саму работу ведёт
//! [`super::cache_desk`]: помощник у всех расчётов один.
use crate::{
    cache_making::FramesShelf,
    engine::{
        frame_costs::{Footage, FrameCosts, Pace, SeenAs},
        to_media_time, to_project_time,
    },
    model::time::TimeRange,
    state::ready_strip::{Readiness, ReadyStrip},
    workspace::{FrameChoice, RenderCacheSettings},
};
use media_engine::{
    films::FilmStyle,
    playback::PaceNews,
    stacks::{StackGrid, StackOrder, StackPrint, StackShelf, Survey, SurveyedPart, Surveyor},
    time::{MediaRange, MediaTime},
    timeline::{PixelSize, Timeline},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

/// Столько кадров нужно увидеть, чтобы судить о куске.
const ENOUGH_FRAMES: usize = 15;
/// Сколько кадров куска может пропасть случайно.
const FORGIVEN: u64 = 2;
/// Столько кусков взвешивает один помощник: чаще отвечать незачем, реже — долго ждать.
const WEIGHED_AT_ONCE: usize = 8;

/// Кто разбирает монтаж на куски.
pub(super) enum Surveying {
    /// Свой поток: окно не ждёт.
    Thread(Surveyor),
    /// Сразу, не сходя с места.
    #[cfg(test)]
    AtOnce(Option<Arc<Survey>>),
    /// Кадров впрок в этом окне нет.
    #[cfg(test)]
    Absent,
}

impl Surveying {
    fn look(&mut self, timeline: &Arc<Timeline>) {
        match self {
            Self::Thread(surveyor) => surveyor.look(timeline.clone()),
            #[cfg(test)]
            Self::AtOnce(answer) => *answer = Some(Arc::new(Survey::of(timeline))),
            #[cfg(test)]
            Self::Absent => {}
        }
    }

    fn news(&mut self) -> Option<Arc<Survey>> {
        match self {
            Self::Thread(surveyor) => surveyor.news(),
            #[cfg(test)]
            Self::AtOnce(answer) => answer.take(),
            #[cfg(test)]
            Self::Absent => None,
        }
    }
}

/// Работа, которую стол просит сделать.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FrameJob {
    Render(FramesShelf, StackOrder),
    /// Узнать, сколько стоят кадры этих кусков, если показывать их в таком размере.
    Weigh {
        parts: Vec<i64>,
        shown: Shown,
    },
}

/// Как монтаж показывают в окне.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) size: PixelSize,
    pub(super) footage: Footage,
}

impl Shown {
    pub(super) const fn seen(self) -> SeenAs {
        SeenAs {
            width: self.size.width,
            footage: self.footage,
        }
    }
}

/// Что стол учитывает, выбирая работу.
#[derive(Clone, Copy)]
pub(super) struct Circumstances<'a> {
    pub(super) settings: &'a RenderCacheSettings,
    pub(super) style: FilmStyle,
    pub(super) shown: Shown,
    pub(super) playhead: MediaTime,
    /// Какие куски этим форматом не вышли: второй раз за них не берёмся.
    pub(super) has_failed: &'a dyn Fn(StackPrint) -> bool,
}

pub(super) struct FrameDesk {
    surveying: Surveying,
    shelf: StackShelf,
    costs: FrameCosts,
    montage: Option<Arc<Timeline>>,
    /// Разбор монтажа. Пока идёт новый, здесь лежит прежний.
    survey: Option<Arc<Survey>>,
    /// Разбор до последней правки: по нему видно, какой слой меняют.
    before: Option<Arc<Survey>>,
    is_fresh: bool,
    /// Что было известно о кусках до правок, по номерам. Тяжёлый кусок после правки почти всегда
    /// остаётся тяжёлым: взвешивать его заново — только терять время.
    known: HashMap<i64, Pace>,
    /// Как монтаж показывали последним.
    seen: Option<SeenAs>,
    /// Куски, о которых попросили сами.
    asked: HashSet<StackPrint>,
    /// Куски, цену которых узнать не удалось: играют вживую, пока сами себя не покажут.
    unweighed: HashSet<StackPrint>,
    /// Замеры проигрывания по кускам, пока их мало для вывода.
    played: HashMap<StackPrint, Vec<Duration>>,
    missed: HashMap<StackPrint, u64>,
    /// Какую перемену полки уже учли.
    shelf_edition: u64,
}

impl FrameDesk {
    pub(super) fn new(surveying: Surveying, shelf: StackShelf, costs: FrameCosts) -> Self {
        Self {
            surveying,
            shelf,
            costs,
            montage: None,
            survey: None,
            before: None,
            is_fresh: false,
            known: HashMap::new(),
            seen: None,
            asked: HashSet::new(),
            unweighed: HashSet::new(),
            played: HashMap::new(),
            missed: HashMap::new(),
            shelf_edition: 0,
        }
    }

    pub(super) const fn shelf(&self) -> &StackShelf {
        &self.shelf
    }

    /// Открыли другой проект.
    pub(super) fn forget_project(&mut self) {
        self.montage = None;
        self.survey = None;
        self.before = None;
        self.is_fresh = false;
        self.known.clear();
        self.asked.clear();
        self.played.clear();
        self.missed.clear();
        self.shelf.forget_montage();
    }

    /// Кеш почистили: полка перечитывает папку, а неудачи забываются.
    pub(super) fn look_at_disk(&mut self) {
        self.shelf.look_again();
        self.unweighed.clear();
    }

    /// Следит за монтажом. `None` — на экране сейчас не документ, а правка под мышью или проба.
    /// Отвечает, стал ли известен новый разбор.
    pub(super) fn follow(&mut self, montage: Option<&Arc<Timeline>>) -> bool {
        match montage {
            None => self.is_fresh = false,
            Some(montage) => {
                let is_known = self.montage.as_ref();
                if is_known.is_none_or(|known| !Arc::ptr_eq(known, montage)) {
                    self.montage = Some(montage.clone());
                    self.is_fresh = false;
                    self.surveying.look(montage);
                }
            }
        }
        let news = self.surveying.news();
        let has_news = news.is_some();
        if let Some(survey) = news {
            self.remember_paces();
            let known = self.survey.take();
            if known.as_ref() != Some(&survey) {
                self.before = known;
            }
            self.survey = Some(survey);
        }
        // Разбор готов, а на экране всё тот же монтаж.
        self.is_fresh |= has_news && montage.is_some();
        let edition = self.shelf.edition();
        if let Some(survey) = &self.survey
            && self.is_fresh
            && (has_news || edition != self.shelf_edition)
        {
            self.shelf_edition = edition;
            self.shelf.keep_needed(survey);
        }
        has_news && self.is_fresh
    }

    fn remember_paces(&mut self) {
        for part in self.survey.iter().flat_map(|survey| &survey.parts) {
            let pace = part
                .whole()
                .and_then(|print| self.costs.of(print, self.seen?));
            if let Some(pace) = pace {
                self.known.insert(part.number, pace);
            }
        }
    }

    /// Свежий разбор. `None` — монтаж ещё меняется.
    pub(super) fn survey(&self) -> Option<&Survey> {
        self.survey.as_deref().filter(|_| self.is_fresh)
    }

    /// Запоминает, как шли кадры проигрывания.
    pub(super) fn learn(&mut self, news: &PaceNews, seen: SeenAs) {
        // Стали показывать иначе: что тяжёлым было, могло полегчать.
        if self
            .seen
            .is_some_and(|before| before.footage != seen.footage)
        {
            self.known.clear();
        }
        self.seen = Some(seen);
        let (Some(survey), Some(montage)) = (&self.survey, &self.montage) else {
            return;
        };
        if !self.is_fresh {
            return;
        }
        let grid = StackGrid::of(montage);
        let print_at = |at| {
            let (part, _) = grid.place(at);
            survey.parts.get(usize::try_from(part).ok()?)?.whole()
        };
        for cost in &news.costs {
            let Some(print) = print_at(cost.at) else {
                continue;
            };
            let times = self.played.entry(print).or_default();
            times.push(cost.time);
            if times.len() >= ENOUGH_FRAMES {
                self.costs.played(print, seen, typical(times));
            }
        }
        for missed in &news.missed {
            let Some(print) = print_at(missed.at) else {
                continue;
            };
            let count = self.missed.entry(print).or_default();
            *count += missed.frames;
            if *count > FORGIVEN {
                self.costs.played(print, seen, Pace::Stumbles);
            }
        }
    }

    /// Проигрывание кончилось: замеры пора записать.
    pub(super) fn save_costs(&mut self) {
        self.played.clear();
        self.missed.clear();
        self.costs.save_played();
    }

    /// Помощник закончил взвешивать эти куски.
    pub(super) fn weighed(&mut self, parts: &[i64], seen: SeenAs) {
        self.costs.refresh();
        let Some(survey) = &self.survey else {
            return;
        };
        let prints = parts.iter().filter_map(|part| {
            let part = survey.parts.get(usize::try_from(*part).ok()?)?;
            part.whole()
        });
        let unknown = prints.filter(|print| self.costs.of(*print, seen).is_none());
        self.unweighed.extend(unknown);
    }

    /// Просит приготовить всё, что попало в отрезок. Отвечает, есть ли там что готовить.
    pub(super) fn ask(&mut self, range: TimeRange) -> bool {
        let parts = self.parts_within(range);
        let wanted: Vec<_> = parts.filter_map(SurveyedPart::whole).collect();
        let is_any = !wanted.is_empty();
        self.asked.extend(wanted);
        is_any
    }

    pub(super) fn parts_within(&self, range: TimeRange) -> impl Iterator<Item = &SurveyedPart> {
        let range = MediaRange::new(to_media_time(range.start()), to_media_time(range.end()));
        let parts = self.survey().into_iter().flat_map(|survey| &survey.parts);
        parts.filter(move |part| part.range.start < range.end && range.start < part.range.end)
    }

    /// Нужен ли ещё ролик, который сейчас пишут. Пока монтаж разбирают, решать рано.
    pub(super) fn still_wants(&self, print: StackPrint) -> bool {
        self.survey()
            .is_none_or(|survey| survey.parts.iter().any(|part| part.contains(print)))
    }

    /// Следующая работа. `None` — всё готово или решать рано.
    pub(super) fn next(&self, now: Circumstances<'_>) -> Option<FrameJob> {
        let survey = self.survey()?;
        let montage = self.montage.as_ref()?;
        if now.settings.frames == FrameChoice::Off {
            return None;
        }
        let order = |part: &SurveyedPart, print| {
            let order = StackOrder {
                part: part.number,
                print,
                size: now.settings.frame_size(montage.canvas),
                style: now.style,
            };
            FrameJob::Render(FramesShelf::Playback, order)
        };
        let is_doable = |print: &StackPrint| !self.shelf.has(*print) && !(now.has_failed)(*print);
        let here = StackGrid::of(montage).place(now.playhead).0;
        // О чём попросили сами, то идёт вперёд всего остального.
        let is_asked = |part: &&SurveyedPart| {
            part.whole()
                .is_some_and(|print| self.asked.contains(&print))
        };
        let asked = in_order(survey, here).filter(is_asked);
        for part in asked.chain(in_order(survey, here)) {
            match self.need_of(part, &now) {
                Need::Nothing => {}
                Need::Weigh => {
                    let unknown = in_order(survey, here)
                        .filter(|part| self.need_of(part, &now) == Need::Weigh)
                        .map(|part| part.number);
                    return Some(FrameJob::Weigh {
                        parts: unknown.take(WEIGHED_AT_ONCE).collect(),
                        shown: now.shown,
                    });
                }
                Need::Render(whole) => {
                    // Под плейхедом сначала то, что лежит под правкой: её, скорее всего, продолжат.
                    let before = self.before.as_ref().filter(|_| part.number == here);
                    let known = before.and_then(|before| before.parts.get(here as usize));
                    let lower = known.and_then(|known| part.below_change(known));
                    let wanted = [lower, Some(whole)].into_iter().flatten();
                    if let Some(print) = wanted.into_iter().find(is_doable) {
                        return Some(order(part, print));
                    }
                }
            }
        }
        None
    }

    fn need_of(&self, part: &SurveyedPart, now: &Circumstances<'_>) -> Need {
        let Some(whole) = part.whole().filter(|_| !part.is_waiting) else {
            return Need::Nothing;
        };
        if self.shelf.has(whole) || (now.has_failed)(whole) {
            return Need::Nothing;
        }
        if self.asked.contains(&whole) {
            return Need::Render(whole);
        }
        if !now.settings.in_background {
            return Need::Nothing;
        }
        match now.settings.frames {
            FrameChoice::Off | FrameChoice::ByHand => Need::Nothing,
            FrameChoice::Everything => Need::Render(whole),
            FrameChoice::Smart => {
                let is_slow = |pace: &Pace| self.is_slow(*pace, now.settings);
                match self.costs.of(whole, now.shown.seen()) {
                    Some(pace) if is_slow(&pace) => Need::Render(whole),
                    Some(_) => Need::Nothing,
                    None if self.known.get(&part.number).is_some_and(is_slow) => {
                        Need::Render(whole)
                    }
                    None if self.unweighed.contains(&whole) => Need::Nothing,
                    None => Need::Weigh,
                }
            }
        }
    }

    fn is_slow(&self, pace: Pace, settings: &RenderCacheSettings) -> bool {
        let Some(montage) = &self.montage else {
            return false;
        };
        let rate = montage.frame_rate;
        let frame = Duration::from_secs(rate.denominator.into()) / rate.numerator.max(1);
        match pace {
            Pace::Stumbles => true,
            Pace::Takes(cost) => Duration::from_micros(cost) > settings.slow_after(frame),
        }
    }

    /// Полоса над линейкой. `rendering` — что пишут прямо сейчас и какая доля готова.
    pub(super) fn strip(
        &self,
        now: Circumstances<'_>,
        rendering: Option<(StackPrint, f32)>,
    ) -> ReadyStrip {
        let mut strip = ReadyStrip::default();
        if now.settings.frames == FrameChoice::Off {
            return strip;
        }
        for part in self.survey.iter().flat_map(|survey| &survey.parts) {
            let Some(whole) = part.whole() else {
                continue;
            };
            let current = rendering.filter(|(print, _)| *print == whole);
            let readiness = if self.shelf.has(whole) {
                Readiness::Ready
            } else if let Some((_, done)) = current {
                Readiness::Rendering(done)
            } else if matches!(self.need_of(part, &now), Need::Render(_)) {
                Readiness::Waiting
            } else {
                continue;
            };
            strip.add(project_range(part.range), readiness);
        }
        strip
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    Nothing,
    /// Неизвестно, успевает ли кусок сам.
    Weigh,
    Render(StackPrint),
}

/// Куски от плейхеда до конца, а потом назад от него: ближнее нужнее.
fn in_order(survey: &Survey, here: i64) -> impl Iterator<Item = &SurveyedPart> {
    let here = usize::try_from(here)
        .unwrap_or_default()
        .min(survey.parts.len());
    let (behind, ahead) = survey.parts.split_at(here);
    ahead.iter().chain(behind.iter().rev())
}

pub(super) fn project_range(range: MediaRange) -> TimeRange {
    TimeRange::assume(to_project_time(range.start), to_project_time(range.end))
}

/// Цена куска: не средняя, а та, в которую укладываются три кадра из четырёх.
fn typical(costs: &[Duration]) -> Pace {
    let mut sorted = costs.to_vec();
    sorted.sort_unstable();
    let place = (sorted.len() * 3 / 4).min(sorted.len().saturating_sub(1));
    Pace::Takes(sorted.get(place).map_or(0, |cost| cost.as_micros() as u64))
}

#[cfg(test)]
#[path = "frame_desk_tests.rs"]
pub(super) mod tests;
