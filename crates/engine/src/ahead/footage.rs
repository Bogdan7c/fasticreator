//! Чего не хватает клипам, которые просили убрать шум, прибавить деталей и сделать кадры плавными.
//!
//! Каждый шаг берёт готовое у прошлого: шум, детали, плавные кадры. Поэтому кусок следующего шага ждёт, пока на полке не окажется то, из чего его делают. А если с файлом не выходит,
//! ждать его незачем: следующий шаг берёт исходный.
use crate::{cache_kind::CacheKind, model::project::Project, shelves::Shelves};
use media_engine::{
    copies::{CopyLook, CopyNeed, CopyPart, CopyShelf, away_from},
    denoise::{CleanPart, CleanShelf, NoiseLook},
    detail::{DetailLook, DetailPart, DetailQuality, DetailShelf},
    films::FilmFormat,
    smooth::{SmoothNeed, SmoothPart, SmoothShelf},
    time::{MediaRange, MediaTime},
    timeline::{PixelSize, RetouchShelves, Timeline},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Как улучшают кадры файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FootageKind {
    Clean,
    Detail,
    Smooth,
}

impl FootageKind {
    /// На какую полку кеша ложится готовое. Именем полки это называют и чужим программам.
    pub const fn shelf(self) -> CacheKind {
        match self {
            Self::Clean => CacheKind::CleanFootage,
            Self::Detail => CacheKind::DetailedFootage,
            Self::Smooth => CacheKind::SmoothFrames,
        }
    }
}

/// Что сделать.
#[derive(Debug, Clone, PartialEq)]
pub enum FootageJob {
    Clean(CleanPart),
    Detail(DetailPart),
    /// Сколько кадров по силам одному помощнику.
    Smooth(SmoothPart),
}

impl FootageJob {
    pub const fn kind(&self) -> FootageKind {
        match self {
            Self::Clean(_) => FootageKind::Clean,
            Self::Detail(_) => FootageKind::Detail,
            Self::Smooth(_) => FootageKind::Smooth,
        }
    }

    pub fn source(&self) -> &Path {
        match self {
            Self::Clean(part) => &part.source,
            Self::Detail(part) => &part.source,
            Self::Smooth(part) => &part.source,
        }
    }

    /// Сколько в этом деле того, чем меряют готовность клипа: кусков копии или плавных кадров.
    pub fn size(&self) -> usize {
        match self {
            Self::Clean(_) | Self::Detail(_) => 1,
            Self::Smooth(part) => part.frames.len(),
        }
    }
}

/// С какими файлами не вышло и каким форматом их писали. Не вышло с одним куском файла — не выйдет и с остальными.
#[derive(Default)]
pub(super) struct Hopeless(HashSet<(FootageKind, PathBuf, FilmFormat)>);

impl Hopeless {
    pub fn add(&mut self, kind: FootageKind, source: PathBuf, format: FilmFormat) {
        self.0.insert((kind, source, format));
    }

    fn of(&self, wanted: FootageKind, format: FilmFormat) -> Vec<PathBuf> {
        let own = self.0.iter();
        let own = own.filter(|(kind, _, with)| *kind == wanted && *with == format);
        own.map(|(_, source, _)| source.clone()).collect()
    }
}

/// Полки, на которых лежит улучшенное, и то, как его делают.
#[derive(Clone, PartialEq)]
pub(super) struct FootageShelves {
    pub clean: CleanShelf,
    pub detail: DetailShelf,
    pub smooth: SmoothShelf,
}

impl FootageShelves {
    pub fn of(shelves: &Shelves) -> Self {
        Self {
            clean: shelves.clean.clone(),
            detail: shelves.detail.clone(),
            smooth: shelves.smooth.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartState {
    Ready,
    Missing,
    /// Делать пока нельзя: не готово то, из чего его делают, с файлом не выходит или его нет на месте.
    Waits,
}

/// Клип, который просил копию.
#[derive(Debug, PartialEq)]
struct Copied<L> {
    need: CopyNeed<L>,
    /// В порядке кусков.
    states: Vec<PartState>,
    is_hopeless: bool,
}

/// Клип, который просил плавности.
#[derive(Debug, PartialEq)]
struct Smoothed {
    need: SmoothNeed,
    ready: usize,
    /// Следующие кадры, если рисовать их уже можно.
    next: Option<SmoothPart>,
    is_hopeless: bool,
}

/// Чего не хватает одному монтажу.
#[derive(Debug, Default, PartialEq)]
pub struct FootagePlan {
    /// Чем писать недостающее. `None` — ни о чём ещё не спрашивали.
    format: Option<FilmFormat>,
    clean: Vec<Copied<NoiseLook>>,
    detail: Vec<Copied<DetailLook>>,
    /// Скольких кусков клипу не хватает в каждом качестве, в порядке [`DetailQuality::ALL`]. Клипы те же, что в `detail`.
    detail_left: Vec<[u32; 2]>,
    smooth: Vec<Smoothed>,
}

/// Как идут дела у одного клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipState<'a> {
    pub source: &'a Path,
    /// Готовая доля, от нуля до единицы.
    pub share: f32,
    /// Сколько всего ему нужно: кусков или кадров.
    pub count: usize,
    /// С файлом не вышло, и показывают его без улучшения.
    pub is_hopeless: bool,
}

/// Сколько готово у всего монтажа.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FootageTotals {
    pub ready: usize,
    pub missing: usize,
    /// У скольких клипов не вышло.
    pub hopeless_clips: usize,
}

impl FootagePlan {
    /// Чем писать недостающее.
    pub const fn format(&self) -> Option<FilmFormat> {
        self.format
    }

    /// Всё, что можно сделать сейчас, по срочности: сперва весь шум, потом детали и плавные кадры, а внутри — ближнее к плейхеду.
    pub fn in_order(&self, playhead: MediaTime) -> Vec<FootageJob> {
        let clean = in_order(&self.clean, playhead).into_iter();
        let detail = in_order(&self.detail, playhead).into_iter();
        let mut smooth: Vec<_> = self.smooth.iter().collect();
        smooth.sort_by_key(|clip| away_from(playhead, clip.need.shown));
        let smooth = smooth.into_iter().filter_map(|clip| clip.next.clone());
        clean
            .map(FootageJob::Clean)
            .chain(detail.map(FootageJob::Detail))
            .chain(smooth.map(FootageJob::Smooth))
            .collect()
    }

    /// Можно ли что-нибудь сделать прямо сейчас.
    pub fn has_work(&self) -> bool {
        let is_missing = |states: &[PartState]| states.contains(&PartState::Missing);
        self.clean.iter().any(|clip| is_missing(&clip.states))
            || self.detail.iter().any(|clip| is_missing(&clip.states))
            || self.smooth.iter().any(|clip| clip.next.is_some())
    }

    /// Нужно ли ещё начатое. Клип могли подрезать: пока нужен хоть один плавный кадр, дорисовать дешевле, чем начинать снова.
    pub fn still_wants(&self, job: &FootageJob) -> bool {
        match job {
            FootageJob::Clean(part) => has_part(&self.clean, part),
            FootageJob::Detail(part) => has_part(&self.detail, part),
            FootageJob::Smooth(part) => self.smooth.iter().any(|clip| {
                let need = &clip.need;
                let is_same = need.source == part.source && need.retouch == part.retouch;
                is_same && part.frames.iter().any(|frame| need.frames.contains(frame))
            }),
        }
    }

    /// `None` — клип об этом не просил.
    pub fn state_of(&self, kind: FootageKind, clip: u64) -> Option<ClipState<'_>> {
        let mut clips = self.clips();
        let own = clips.find(|(of, number, _)| *of == kind && *number == clip);
        own.map(|(.., state)| state)
    }

    /// Каждый клип, который о чём-нибудь просил.
    pub fn clips(&self) -> impl Iterator<Item = (FootageKind, u64, ClipState<'_>)> {
        let clean = self.clean.iter();
        let clean = clean.map(|own| (FootageKind::Clean, own.need.clip, own.state()));
        let detail = self.detail.iter();
        let detail = detail.map(|own| (FootageKind::Detail, own.need.clip, own.state()));
        let smooth = self.smooth.iter();
        let smooth = smooth.map(|own| (FootageKind::Smooth, own.need.clip, own.state()));
        clean.chain(detail).chain(smooth)
    }

    /// Какие детали прибавляют клипу и скольких кусков не хватает в каждом качестве. `None` — клип о них не просил.
    pub fn detail_of(&self, clip: u64) -> Option<(&DetailPart, [u32; 2])> {
        let place = self.detail.iter().position(|own| own.need.clip == clip)?;
        let first = self.detail[place].need.parts.first()?;
        Some((first, self.detail_left.get(place).copied()?))
    }

    pub fn totals(&self, kind: FootageKind) -> FootageTotals {
        match kind {
            FootageKind::Clean => totals_of(&self.clean),
            FootageKind::Detail => totals_of(&self.detail),
            FootageKind::Smooth => {
                let mut totals = FootageTotals::default();
                for clip in &self.smooth {
                    totals.ready += clip.ready;
                    if clip.is_hopeless {
                        totals.hopeless_clips += 1;
                    } else {
                        totals.missing += clip.need.frames.len() - clip.ready;
                    }
                }
                totals
            }
        }
    }
}

impl<L: CopyLook> Copied<L> {
    fn state(&self) -> ClipState<'_> {
        let ready = self.states.iter();
        let ready = ready.filter(|state| **state == PartState::Ready).count();
        let count = self.states.len();
        let first = self.need.parts.first();
        ClipState {
            // Кусок у клипа есть всегда: без отрезка файла он о копии не просит.
            source: first.map_or(Path::new(""), |part| &part.source),
            share: ready as f32 / count.max(1) as f32,
            count,
            is_hopeless: self.is_hopeless,
        }
    }
}

impl Smoothed {
    fn state(&self) -> ClipState<'_> {
        let count = self.need.frames.len();
        ClipState {
            source: &self.need.source,
            share: self.ready as f32 / count.max(1) as f32,
            count,
            is_hopeless: self.is_hopeless,
        }
    }
}

/// Недостающие куски клипов: сначала того клипа, который ближе к плейхеду, а внутри него — с того места, где плейхед стоит.
fn in_order<L: CopyLook>(clips: &[Copied<L>], playhead: MediaTime) -> Vec<CopyPart<L>> {
    let mut clips: Vec<_> = clips.iter().collect();
    clips.sort_by_key(|clip| away_from(playhead, clip.need.shown));
    let missing = clips.into_iter().flat_map(|clip| {
        let places = clip.need.in_order(playhead);
        let places = places.filter(|place| clip.states[*place] == PartState::Missing);
        places.map(|place| &clip.need.parts[place])
    });
    // Один файл бывает нарезан на сотни клипов, а кусок у них общий.
    let mut seen = HashSet::new();
    missing.filter(|part| seen.insert(*part)).cloned().collect()
}

fn has_part<L: CopyLook>(clips: &[Copied<L>], part: &CopyPart<L>) -> bool {
    clips.iter().any(|clip| clip.need.parts.contains(part))
}

fn totals_of<L: CopyLook>(clips: &[Copied<L>]) -> FootageTotals {
    let mut totals = FootageTotals::default();
    let mut seen = HashSet::new();
    for clip in clips {
        totals.hopeless_clips += usize::from(clip.is_hopeless);
        for (part, state) in clip.need.parts.iter().zip(&clip.states) {
            if !seen.insert(part) {
                continue;
            }
            match state {
                PartState::Ready => totals.ready += 1,
                PartState::Missing | PartState::Waits if clip.is_hopeless => {}
                PartState::Missing | PartState::Waits => totals.missing += 1,
            }
        }
    }
    totals
}

/// Составляет план отрезка `within`. Ходит на диск: на месте ли файл и лежит ли кусок.
pub(super) fn plan(
    (montage, within): (&Timeline, MediaRange),
    shelves: &FootageShelves,
    format: FilmFormat,
    hopeless: &Hopeless,
) -> FootagePlan {
    let FootageShelves {
        clean,
        detail,
        smooth,
    } = shelves;
    let noisy = hopeless.of(FootageKind::Clean, format);
    let plain = hopeless.of(FootageKind::Detail, format);
    let jerky = hopeless.of(FootageKind::Smooth, format);
    let is_clean = |part: &DetailPart| {
        noisy.contains(&part.source) || part.made_from().iter().all(|part| clean.has(part))
    };
    let cleaned = montage.footage_to_clean(within).into_iter();
    let cleaned = cleaned.map(|need| copied(need, clean, &noisy, &|_| true));
    let detailed = montage.footage_to_detail(within).into_iter();
    let detailed: Vec<_> = detailed
        .map(|need| copied(need, detail, &plain, &is_clean))
        .collect();
    let ready = RetouchShelves { clean, detail };
    let can_draw = |need: &SmoothNeed| {
        !jerky.contains(&need.source) && is_retouched(need, ready, [&noisy, &plain])
    };
    let smoothed = montage.frames_to_smooth(within).into_iter();
    let smoothed = smoothed.map(|need| Smoothed {
        ready: (smooth.share(&need) * need.frames.len() as f32).round() as usize,
        // Который из клипов ближе, решают потом, а внутри клипа кадры идут подряд.
        next: smooth.lacking(std::slice::from_ref(&need), MediaTime::ZERO, can_draw),
        is_hopeless: jerky.contains(&need.source),
        need,
    });
    let left = detailed.iter();
    let left = left.map(|clip| left_in_each_quality(&clip.need, detail));
    FootagePlan {
        format: Some(format),
        clean: cleaned.collect(),
        detail_left: left.collect(),
        detail: detailed,
        smooth: smoothed.collect(),
    }
}

/// Каким клипам отрезка так и не досталось того, о чём они просили, и чего именно. Каждый назван один раз. Ходит на диск.
pub(crate) fn left_unimproved(
    (montage, within): (&Timeline, MediaRange),
    shelves: &Shelves,
) -> Vec<(u64, Vec<FootageKind>)> {
    let shelves = FootageShelves::of(shelves);
    // Чем писали бы недостающее, здесь не важно: смотрят только на то, что лежит.
    let plan = plan(
        (montage, within),
        &shelves,
        FilmFormat::default(),
        &Hopeless::default(),
    );
    let mut left: Vec<(u64, Vec<FootageKind>)> = Vec::new();
    for (kind, clip, state) in plan.clips() {
        if state.share >= 1.0 {
            continue;
        }
        match left.iter_mut().find(|(known, _)| *known == clip) {
            Some((_, lacks)) if lacks.contains(&kind) => {}
            Some((_, lacks)) => lacks.push(kind),
            None => left.push((clip, vec![kind])),
        }
    }
    left
}

fn copied<L: CopyLook>(
    need: CopyNeed<L>,
    shelf: &CopyShelf<L>,
    hopeless: &[PathBuf],
    can_make: &dyn Fn(&CopyPart<L>) -> bool,
) -> Copied<L> {
    let is_hopeless = |part: &CopyPart<L>| hopeless.contains(&part.source);
    let states = need.parts.iter().map(|part| {
        if shelf.has(part) {
            PartState::Ready
        } else if !is_hopeless(part) && shelf.is_missing(part) && can_make(part) {
            PartState::Missing
        } else {
            PartState::Waits
        }
    });
    Copied {
        states: states.collect(),
        is_hopeless: need.parts.first().is_some_and(is_hopeless),
        need,
    }
}

/// Готов ли материал, по которому рисуют кадры клипа. Клип без ретуши ничего не ждёт.
fn is_retouched(need: &SmoothNeed, ready: RetouchShelves<'_>, refused: [&[PathBuf]; 2]) -> bool {
    let moments = || need.frames.iter().map(|frame| frame.at);
    let (Some(first), Some(last)) = (moments().min(), moments().max()) else {
        return true;
    };
    let used = MediaRange::new(
        MediaTime::from_ticks(first),
        MediaTime::from_ticks(last + 1),
    );
    ready.is_ready(need.retouch, &need.source, used, refused)
}

/// Точная сеть считает минутами и часами, и сколько её ждать, говорят до того, как её включили.
fn left_in_each_quality(need: &CopyNeed<DetailLook>, shelf: &DetailShelf) -> [u32; 2] {
    DetailQuality::ALL.map(|quality| {
        let lacking = need.parts.iter().filter(|part| {
            let look = DetailLook {
                quality,
                ..part.look
            };
            !shelf.has(&CopyPart {
                look,
                ..(*part).clone()
            })
        });
        u32::try_from(lacking.count()).unwrap_or(u32::MAX)
    })
}

/// Сколько труда прибавить деталей одному куску этого файла. `None` — о кадре файла ничего не известно.
pub fn detail_effort(document: &Project, file: &Path, look: DetailLook) -> Option<f64> {
    let mut sources = document.media_sources().iter();
    let source = sources.find(|source| source.asset_path().map(Path::new) == Some(file))?;
    let size = source.frame_size()?;
    let original = PixelSize {
        width: size.width(),
        height: size.height(),
    };
    Some(look.effort(original, source.frame_rate()?.ratio().as_f64()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ahead::timeline_of,
        model::{
            clip_style::ClipStyle,
            knowledge::Knowledge,
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            project::{ClipSpec, Speed, TrackKind},
            time::{Time, TimeRange},
        },
        test_support::{DirectEdits as _, TempDir},
    };
    use media_engine::time::TICKS_PER_SECOND;

    const HEVC: FilmFormat = FilmFormat::Hevc;

    fn seconds(at: i64) -> Time {
        Time::from_ticks(at * TICKS_PER_SECOND)
    }

    struct Bench {
        home: TempDir,
        shelves: Shelves,
        film: Project,
        hopeless: Hopeless,
    }

    impl Bench {
        /// Клипы по восемь секунд, по два куска, один за другим, и каждый просит убрать шум.
        fn of(name: &str, files: &[&str]) -> Self {
            let home = TempDir::new(name);
            let mut film = Project::new(Default::default());
            let track = film.add_track(TrackKind::Video, "V1");
            for (place, file) in files.iter().enumerate() {
                let path = home.path().join(file);
                std::fs::write(&path, file).unwrap();
                let streams = MediaStreams::only(MediaKind::Video);
                let source = MediaSourceSpec::new(file, streams, seconds(60));
                let source = source.with_path(path.to_str().unwrap());
                let media = film.add_source(source).unwrap();
                let start = place as i64 * 8;
                let range = TimeRange::new(seconds(start), seconds(start + 8)).unwrap();
                let clip = ClipSpec::media(file, media, range, Time::ZERO, Speed::NORMAL);
                let clip = film.add_clip(track, clip).unwrap();
                let mut style = ClipStyle::default();
                style.denoise = 100;
                film.set_clip_style(clip, style, &Knowledge::default())
                    .unwrap();
            }
            Self {
                shelves: Shelves::within(home.path().join("shelves")),
                home,
                film,
                hopeless: Hopeless::default(),
            }
        }

        fn plan(&self) -> FootagePlan {
            let shelves = FootageShelves::of(&self.shelves);
            let montage = timeline_of(&self.film, &self.shelves).unwrap();
            let whole = MediaRange::new(MediaTime::ZERO, montage.duration);
            plan((&montage, whole), &shelves, HEVC, &self.hopeless)
        }

        /// Имя файла и номер куска каждого дела, по порядку.
        fn order(&self, second: i64) -> Vec<(String, u32)> {
            let playhead = MediaTime::from_ticks(second * TICKS_PER_SECOND);
            let jobs = self.plan().in_order(playhead).into_iter();
            let names = jobs.map(|job| match job {
                FootageJob::Clean(part) => {
                    let name = part.source.file_name().unwrap().to_str().unwrap();
                    (name.to_owned(), part.number)
                }
                other => panic!("просили только чистить: {other:?}"),
            });
            names.collect()
        }
    }

    fn named(parts: &[(&str, u32)]) -> Vec<(String, u32)> {
        let parts = parts.iter();
        parts
            .map(|(name, part)| ((*name).to_owned(), *part))
            .collect()
    }

    /// Первым делают то, что под плейхедом: и клип, и место внутри него. Остальное тоже названо: не выйдет первое — возьмутся за него.
    #[test]
    fn what_is_near_the_playhead_goes_first() {
        let bench = Bench::of("footage-order", &["a.mov", "b.mov"]);
        let all = [("a.mov", 0), ("a.mov", 1), ("b.mov", 0), ("b.mov", 1)];
        assert_eq!(bench.order(0), named(&all));
        let from_there = [("b.mov", 1), ("b.mov", 0), ("a.mov", 0), ("a.mov", 1)];
        assert_eq!(bench.order(13), named(&from_there));
    }

    /// Готовое не просят. С файлом не вышло — о нём не просят тоже, пока пишут тем же форматом, а человеку говорят правду.
    #[test]
    fn ready_and_hopeless_parts_are_not_asked_for() {
        let mut bench = Bench::of("footage-states", &["a.mov", "b.mov"]);
        let FootageJob::Clean(part) = bench.plan().in_order(MediaTime::ZERO).remove(0) else {
            panic!("ждали чистки");
        };
        bench.shelves.clean.keep_unmade(&part).unwrap();
        let hopeless = bench.home.path().join("b.mov");
        bench.hopeless.add(FootageKind::Clean, hopeless, HEVC);
        assert_eq!(bench.order(0), named(&[("a.mov", 1)]));
        let plan = bench.plan();
        let states: Vec<_> = plan.clips().map(|(.., state)| state).collect();
        assert_eq!((states[0].share, states[0].is_hopeless), (0.5, false));
        assert_eq!((states[1].share, states[1].is_hopeless), (0.0, true));
        let totals = FootageTotals {
            ready: 1,
            missing: 1,
            hopeless_clips: 1,
        };
        assert_eq!(plan.totals(FootageKind::Clean), totals);
        assert!(plan.still_wants(&FootageJob::Clean(part)));
        // Другой формат ещё не подводил.
        bench.hopeless = Hopeless::default();
        assert_eq!(bench.order(0).len(), 3);
    }

    /// Готовому файлу важно только одно: лежит ли улучшенное. Половины клипу мало, и назван он один раз.
    #[test]
    fn a_clip_without_all_of_its_parts_is_left_unimproved() {
        let bench = Bench::of("footage-left", &["a.mov", "b.mov"]);
        let left = |bench: &Bench| {
            let montage = timeline_of(&bench.film, &bench.shelves).unwrap();
            let whole = MediaRange::new(MediaTime::ZERO, montage.duration);
            left_unimproved((&montage, whole), &bench.shelves)
        };
        let clips: Vec<u64> = bench
            .film
            .clips_everywhere()
            .map(|clip| clip.id().value())
            .collect();
        let noisy = |clip: u64| (clip, vec![FootageKind::Clean]);
        assert_eq!(left(&bench), [noisy(clips[0]), noisy(clips[1])]);
        for (number, job) in bench.plan().in_order(MediaTime::ZERO).iter().enumerate() {
            let FootageJob::Clean(part) = job else {
                panic!("ждали чистки");
            };
            bench.shelves.clean.keep_unmade(part).unwrap();
            let expected = if number == 0 {
                vec![noisy(clips[0]), noisy(clips[1])]
            } else if number < 3 {
                vec![noisy(clips[1])]
            } else {
                Vec::new()
            };
            assert_eq!(left(&bench), expected);
        }
    }
}
