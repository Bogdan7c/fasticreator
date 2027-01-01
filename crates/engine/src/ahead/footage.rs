//! Чего не хватает клипам, которые просили убрать шум, прибавить деталей и сделать кадры плавными.
//!
//! Каждый шаг берёт готовое у прошлого: шум, детали, плавные кадры. Поэтому кусок следующего шага ждёт, пока на полке не окажется то, из чего его делают. А если с файлом не выходит,
//! ждать его незачем: следующий шаг берёт исходный.
use crate::{
    cache_kind::CacheKind, helper_channel::Shelved, model::project::Project, shelves::Shelves,
};
use media_engine::{
    copies::{CopyLook, CopyNeed, CopyPart, CopyShelf, away_from},
    denoise::{CleanPart, CleanShelf, NoiseLook},
    detail::{DetailLook, DetailPart, DetailQuality, DetailShelf},
    films::FilmFormat,
    smooth::{SmoothLook, SmoothNeed, SmoothPart, SmoothShelf, Wanted},
    time::{MediaRange, MediaTime},
    timeline::{PixelSize, RetouchMark, Timeline},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FootageJob {
    Clean(CleanPart),
    Detail(DetailPart),
    /// Сколько кадров по силам одному помощнику.
    Smooth(SmoothPart),
}

impl From<&FootageJob> for Shelved {
    fn from(job: &FootageJob) -> Self {
        match job {
            FootageJob::Clean(part) => Self::Clean(part.clone()),
            FootageJob::Detail(part) => Self::Detail(part.clone()),
            FootageJob::Smooth(part) => Self::Smooth(part.clone()),
        }
    }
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

/// Что не вышло. Неудача — об одном куске с его ручками и о формате, которым его писали: соседние куски тут ни при чём, и другим форматом его попробуют снова. Только беда самого файла
/// касается их всех.
#[derive(Default)]
pub(super) struct Hopeless {
    files: HashSet<(FootageKind, PathBuf)>,
    clean: HashSet<(CleanPart, FilmFormat)>,
    detail: HashSet<(DetailPart, FilmFormat)>,
    /// Кадры одного дела вместе: рисовал их один помощник.
    smooth: Vec<(SmoothPart, FilmFormat)>,
}

impl Hopeless {
    /// С файлом не вышло вообще: остальные его куски и пробовать незачем.
    pub fn add_file(&mut self, job: &FootageJob) {
        self.files.insert((job.kind(), job.source().to_owned()));
    }

    pub fn add(&mut self, job: FootageJob, format: FilmFormat) {
        match job {
            FootageJob::Clean(part) => {
                self.clean.insert((part, format));
            }
            FootageJob::Detail(part) => {
                self.detail.insert((part, format));
            }
            FootageJob::Smooth(part) => self.smooth.push((part, format)),
        }
    }

    /// Файл под этим именем теперь другой: прежние неудачи не о нём.
    pub fn forget_file(&mut self, source: &Path) {
        self.files.retain(|(_, file)| file != source);
        self.clean.retain(|(part, _)| part.source != source);
        self.detail.retain(|(part, _)| part.source != source);
        self.smooth.retain(|(part, _)| part.source != source);
    }

    fn has_file(&self, kind: FootageKind, source: &Path) -> bool {
        !self.files.is_empty() && self.files.contains(&(kind, source.to_owned()))
    }
}

/// Чего не ждут, если писать этим форматом.
#[derive(Clone, Copy)]
struct GivenUp<'a> {
    hopeless: &'a Hopeless,
    format: FilmFormat,
}

impl GivenUp<'_> {
    fn has_clean(self, part: &CleanPart) -> bool {
        let Self { hopeless, format } = self;
        hopeless.has_file(FootageKind::Clean, &part.source)
            || !hopeless.clean.is_empty() && hopeless.clean.contains(&(part.clone(), format))
    }

    fn has_detail(self, part: &DetailPart) -> bool {
        let Self { hopeless, format } = self;
        hopeless.has_file(FootageKind::Detail, &part.source)
            || !hopeless.detail.is_empty() && hopeless.detail.contains(&(part.clone(), format))
    }

    /// Кадры клипа, которые ещё стоит рисовать.
    fn left_of(self, need: &SmoothNeed, look: SmoothLook) -> Vec<Wanted> {
        let Self { hopeless, format } = self;
        if hopeless.has_file(FootageKind::Smooth, &need.source) {
            return Vec::new();
        }
        let lost = hopeless.smooth.iter().filter(|(part, with)| {
            let is_same_look = part.retouch == need.retouch && part.look == look;
            *with == format && is_same_look && part.source == need.source
        });
        let lost: HashSet<_> = lost.flat_map(|(part, _)| &part.frames).collect();
        let is_left = |frame: &Wanted| !lost.contains(frame);
        need.frames.iter().copied().filter(is_left).collect()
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

    /// Которые по счёту перемены на полках: стали другими — на диске прибавилось или убавилось.
    pub fn editions(&self) -> [u64; 3] {
        [
            self.clean.edition(),
            self.detail.edition(),
            self.smooth.edition(),
        ]
    }
}

/// Размер и частота кадров файлов монтажа: по ним судят, сколько труда прибавить деталей.
#[derive(Debug, Default, PartialEq)]
pub struct FileFrames(HashMap<PathBuf, (PixelSize, f64)>);

impl FileFrames {
    /// Файла, о кадре которого ничего не известно, здесь нет.
    pub fn of(document: &Project) -> Self {
        let known = document.media_sources().iter().filter_map(|source| {
            let (size, rate) = (source.frame_size()?, source.frame_rate()?);
            let size = PixelSize {
                width: size.width(),
                height: size.height(),
            };
            let path = PathBuf::from(source.asset_path()?);
            Some((path, (size, rate.ratio().as_f64())))
        });
        Self(known.collect())
    }

    /// Сколько труда прибавить деталей одному куску этого файла. `None` — о кадре файла ничего не известно.
    pub fn detail_effort(&self, file: &Path, look: DetailLook) -> Option<f64> {
        let (size, rate) = self.0.get(file)?;
        Some(look.effort(*size, *rate))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartState {
    Ready,
    Missing,
    /// Делать пока нельзя: не готово то, из чего его делают, или файла нет на месте.
    Waits,
    /// Не вышел, и этим форматом его больше не пробуют.
    Lost,
}

/// Клип, который просил копию.
#[derive(Debug, PartialEq)]
struct Copied<L> {
    need: CopyNeed<L>,
    /// В порядке кусков.
    states: Vec<PartState>,
}

/// Клип, который просил плавности.
#[derive(Debug, PartialEq)]
struct Smoothed {
    need: SmoothNeed,
    ready: usize,
    /// Сколько кадров не вышло.
    lost: usize,
    /// Следующие кадры, если рисовать их уже можно.
    next: Option<SmoothPart>,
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
    files: Arc<FileFrames>,
}

/// Как идут дела у одного клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipState<'a> {
    pub source: &'a Path,
    /// Готовая доля, от нуля до единицы.
    pub share: f32,
    /// Сколько всего ему нужно: кусков или кадров.
    pub count: usize,
    /// Больше делать нечего, а вышло не всё: на этих местах файл показывают без улучшения.
    pub is_hopeless: bool,
}

/// Сколько готово у всего монтажа.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FootageTotals {
    pub ready: usize,
    pub missing: usize,
    /// У скольких клипов вышло не всё.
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
        match kind {
            FootageKind::Clean => state_in(&self.clean, clip),
            FootageKind::Detail => state_in(&self.detail, clip),
            FootageKind::Smooth => {
                let own = self.smooth.iter().find(|own| own.need.clip == clip);
                own.map(Smoothed::state)
            }
        }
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

    /// Сколько труда прибавить деталей одному куску этого файла монтажа. `None` — о кадре файла ничего не известно.
    pub fn detail_effort(&self, file: &Path, look: DetailLook) -> Option<f64> {
        self.files.detail_effort(file, look)
    }

    pub fn totals(&self, kind: FootageKind) -> FootageTotals {
        match kind {
            FootageKind::Clean => totals_of(&self.clean),
            FootageKind::Detail => totals_of(&self.detail),
            FootageKind::Smooth => {
                let mut totals = FootageTotals::default();
                for clip in &self.smooth {
                    totals.ready += clip.ready;
                    totals.missing += clip.left();
                    totals.hopeless_clips += usize::from(clip.lost > 0);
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
        let has = |state| self.states.contains(&state);
        ClipState {
            // Кусок у клипа есть всегда: без отрезка файла он о копии не просит.
            source: first.map_or(Path::new(""), |part| &part.source),
            share: ready as f32 / count.max(1) as f32,
            count,
            is_hopeless: has(PartState::Lost) && !has(PartState::Missing) && !has(PartState::Waits),
        }
    }
}

impl Smoothed {
    /// Сколько кадров ещё не нарисовано, не считая тех, что не вышли.
    const fn left(&self) -> usize {
        let settled = self.ready + self.lost;
        self.need.frames.len().saturating_sub(settled)
    }

    fn state(&self) -> ClipState<'_> {
        let count = self.need.frames.len();
        ClipState {
            source: &self.need.source,
            share: self.ready as f32 / count.max(1) as f32,
            count,
            is_hopeless: self.lost > 0 && self.left() == 0,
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

fn state_in<L: CopyLook>(clips: &[Copied<L>], clip: u64) -> Option<ClipState<'_>> {
    let own = clips.iter().find(|own| own.need.clip == clip);
    own.map(Copied::state)
}

fn has_part<L: CopyLook>(clips: &[Copied<L>], part: &CopyPart<L>) -> bool {
    clips.iter().any(|clip| clip.need.parts.contains(part))
}

fn totals_of<L: CopyLook>(clips: &[Copied<L>]) -> FootageTotals {
    let mut totals = FootageTotals::default();
    let mut seen = HashSet::new();
    for clip in clips {
        totals.hopeless_clips += usize::from(clip.states.contains(&PartState::Lost));
        for (part, state) in clip.need.parts.iter().zip(&clip.states) {
            if !seen.insert(part) {
                continue;
            }
            match state {
                PartState::Ready => totals.ready += 1,
                PartState::Missing | PartState::Waits => totals.missing += 1,
                PartState::Lost => {}
            }
        }
    }
    totals
}

/// Составляет план отрезка `within`. Ходит на диск: на месте ли файл и лежит ли кусок.
pub(super) fn plan(
    (montage, within): (&Timeline, MediaRange),
    files: &Arc<FileFrames>,
    shelves: &FootageShelves,
    format: FilmFormat,
    hopeless: &Hopeless,
) -> FootagePlan {
    let FootageShelves {
        clean,
        detail,
        smooth,
    } = shelves;
    let given_up = GivenUp { hopeless, format };
    // Чего не вышло, того и не ждут: следующий шаг берёт это место из файла.
    let is_clean = |part: &CleanPart| clean.has(part) || given_up.has_clean(part);
    let is_detailed = |part: &DetailPart| detail.has(part) || given_up.has_detail(part);
    let cleaned = montage.footage_to_clean(within).into_iter();
    let cleaned = cleaned.map(|need| {
        let is_lost = |part: &CleanPart| given_up.has_clean(part);
        copied(need, clean, &is_lost, &|_| true)
    });
    let detailed = montage.footage_to_detail(within).into_iter();
    let detailed: Vec<_> = detailed
        .map(|need| {
            let is_lost = |part: &DetailPart| given_up.has_detail(part);
            let can_make = |part: &DetailPart| part.made_from().iter().all(is_clean);
            copied(need, detail, &is_lost, &can_make)
        })
        .collect();
    let smoothed = montage.frames_to_smooth(within).into_iter();
    let smoothed = smoothed.map(|need| {
        let left = SmoothNeed {
            frames: given_up.left_of(&need, smooth.look()),
            ..need.clone()
        };
        let can_draw = |need: &SmoothNeed| is_retouched(need, &is_clean, &is_detailed);
        Smoothed {
            ready: (smooth.share(&need) * need.frames.len() as f32).round() as usize,
            lost: need.frames.len() - left.frames.len(),
            // Который из клипов ближе, решают потом, а внутри клипа кадры идут подряд.
            next: smooth.lacking(&[left], MediaTime::ZERO, can_draw),
            need,
        }
    });
    let left = detailed.iter();
    let left = left.map(|clip| left_in_each_quality(&clip.need, detail));
    FootagePlan {
        format: Some(format),
        clean: cleaned.collect(),
        detail_left: left.collect(),
        detail: detailed,
        smooth: smoothed.collect(),
        files: Arc::clone(files),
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
        &Arc::default(),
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
    is_lost: &dyn Fn(&CopyPart<L>) -> bool,
    can_make: &dyn Fn(&CopyPart<L>) -> bool,
) -> Copied<L> {
    let states = need.parts.iter().map(|part| {
        if shelf.has(part) {
            PartState::Ready
        } else if is_lost(part) {
            PartState::Lost
        } else if shelf.is_missing(part) && can_make(part) {
            PartState::Missing
        } else {
            PartState::Waits
        }
    });
    Copied {
        states: states.collect(),
        need,
    }
}

/// Готов ли материал, по которому рисуют кадры клипа. Клип без ретуши ничего не ждёт.
fn is_retouched(
    need: &SmoothNeed,
    is_clean: &dyn Fn(&CleanPart) -> bool,
    is_detailed: &dyn Fn(&DetailPart) -> bool,
) -> bool {
    let moments = || need.frames.iter().map(|frame| frame.at);
    let (Some(first), Some(last)) = (moments().min(), moments().max()) else {
        return true;
    };
    let used = MediaRange::new(
        MediaTime::from_ticks(first),
        MediaTime::from_ticks(last + 1),
    );
    let RetouchMark { clean, detail } = need.retouch;
    let clean = clean.map(|mark| CleanPart::covering(&need.source, mark.look, used));
    let detail = detail.map(|mark| DetailPart::covering(&need.source, mark.look, used));
    clean.iter().flatten().all(is_clean) && detail.iter().flatten().all(is_detailed)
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
        #[expect(dead_code, reason = "папка живёт, пока жив стенд")]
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
            let files = Arc::new(FileFrames::of(&self.film));
            plan((&montage, whole), &files, &shelves, HEVC, &self.hopeless)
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

    /// Готовое не просят. Не вышедшее — тоже, пока его пишут тем же форматом, и неудача эта только о нём: соседний кусок и другие ручки ни при чём.
    #[test]
    fn ready_and_hopeless_parts_are_not_asked_for() {
        let mut bench = Bench::of("footage-states", &["a.mov", "b.mov"]);
        let jobs = bench.plan().in_order(MediaTime::ZERO);
        let FootageJob::Clean(part) = jobs[0].clone() else {
            panic!("ждали чистки");
        };
        bench.shelves.clean.keep_unmade(&part).unwrap();
        bench.hopeless.add(jobs[2].clone(), HEVC);
        assert_eq!(bench.order(0), named(&[("a.mov", 1), ("b.mov", 1)]));
        let share_of_second = |bench: &Bench| {
            let plan = bench.plan();
            let (.., state) = plan.clips().nth(1).unwrap();
            (state.share, state.is_hopeless)
        };
        assert_eq!(share_of_second(&bench), (0.0, false), "ещё делают");
        let totals = |ready, missing| FootageTotals {
            ready,
            missing,
            hopeless_clips: 1,
        };
        let plan = bench.plan();
        assert_eq!(plan.totals(FootageKind::Clean), totals(1, 2));
        assert!(plan.still_wants(&FootageJob::Clean(part.clone())));
        let FootageJob::Clean(last) = &jobs[3] else {
            panic!("ждали чистки");
        };
        bench.shelves.clean.keep_unmade(last).unwrap();
        assert_eq!(share_of_second(&bench), (0.5, true), "делать больше нечего");
        assert_eq!(bench.plan().totals(FootageKind::Clean), totals(2, 1));
        // Чистят иначе — это уже другой кусок.
        bench.shelves.clean = bench.shelves.clean.with_look(NoiseLook {
            neighbours: part.look.neighbours + 1,
        });
        assert_eq!(bench.order(0).len(), 4);
    }

    /// Файл не открыть — и остальные его куски пробовать незачем. Другого файла это не касается.
    #[test]
    fn a_broken_file_is_given_up_whole() {
        let mut bench = Bench::of("footage-broken", &["a.mov", "b.mov"]);
        let jobs = bench.plan().in_order(MediaTime::ZERO);
        bench.hopeless.add_file(&jobs[0]);
        assert_eq!(bench.order(0), named(&[("b.mov", 0), ("b.mov", 1)]));
        let plan = bench.plan();
        let (.., state) = plan.clips().next().unwrap();
        assert!(state.is_hopeless);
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
