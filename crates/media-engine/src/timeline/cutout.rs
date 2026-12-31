//! Вырезанный предмет в описании монтажа: что показал человек и как смотреть на край. Сами вычисления — в
//! [`crate::cutouts`].
use super::{
    Mask, MaskShape, Material, MediaSegment, Plate, Timeline, VisualClip, VisualContent,
    VisualTrack,
};
use crate::{
    fingerprint::Fingerprint,
    time::{FrameRate, MediaRange, MediaTime},
};
use color::Profile;
use neural::{follow::Hint, matte::Band};
use std::{
    collections::HashSet,
    fmt,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Папка, где лежат готовые маски. Копия дешёвая.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CutoutShelf(Arc<Path>);

impl CutoutShelf {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder.into())
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.0
    }
}

/// Как смотреть на край предмета.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeCare {
    /// Папка сети мягкого края.
    pub model: PathBuf,
    /// Насколько широкую полосу вдоль края она разбирает.
    pub band: Band,
    /// Короткая сторона кадра, в котором смотрят на край. Крупнее исходника он не бывает.
    pub detail: u32,
}

/// С чего начинается предмет на своём кадре.
#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    /// Человек показал его точкой или рамкой.
    Hint(Hint),
    /// Человек поправил то, что вышло.
    Fixed(Arc<FixedShape>),
}

/// Форма, которую видел человек, и что он с ней сделал.
#[derive(Clone, PartialEq)]
pub struct FixedShape {
    /// Клеток в стороне формы. Она накрывает весь кадр, какими бы ни были его стороны.
    pub side: u32,
    /// Доля предмета в каждой клетке, строка за строкой: 128 и больше — предмет.
    pub shares: Vec<u8>,
    pub marks: Vec<Mark>,
}

impl fmt::Debug for FixedShape {
    /// Вместо десятков тысяч чисел формы — её отпечаток: по записи отличают одну маску от другой.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut hasher = DefaultHasher::new();
        self.shares.hash(&mut hasher);
        formatter
            .debug_struct("FixedShape")
            .field("side", &self.side)
            .field("shares", &hasher.finish())
            .field("marks", &self.marks)
            .finish()
    }
}

/// Мазок. Места — в долях сторон кадра.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub does: Does,
    pub figure: Figure,
    pub points: Vec<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Add,
    Remove,
    /// Здесь тонкие волосы или ветки: пусть сеть посмотрит внимательно.
    Look,
}

/// Чем проведён мазок. Все длины — в долях высоты кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Figure {
    /// Кисть: `reach` — половина её ширины.
    Stroke { reach: f32 },
    /// Всё внутри кольца: так запоминается край, который потянули мышью.
    Area { line: Line },
}

/// Насколько край вправе отойти от проведённой линии.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// Найдёт настоящий край не дальше `reach` от неё.
    Snaps { reach: f32 },
    /// Встанет ровно на неё.
    Exact,
}

/// Предмет, который вырезают из файла. Маска живёт во времени файла, поэтому монтаж её не портит: половинки
/// разрезанного клипа пользуются одной.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutout {
    pub source: PathBuf,
    /// Профиль съёмки, который назвал владелец.
    pub profile: Option<Profile>,
    /// Кадр файла, на котором показали предмет, и как показали.
    pub at: MediaTime,
    pub start: Start,
    /// Папка сети, которая держит предмет.
    pub follower: PathBuf,
    /// `None` — край остаётся грубым.
    pub edge: Option<EdgeCare>,
    pub shelf: CutoutShelf,
}

impl Cutout {
    /// Всё, что меняет грубую форму, кроме самого файла.
    pub(crate) fn add_shape(&self, print: &mut Fingerprint) {
        print.add(format!("{:?}", self.profile).as_bytes());
        print.add(&self.at.ticks().to_le_bytes());
        match &self.start {
            Start::Hint(hint) => print.add(format!("{hint:?}").as_bytes()),
            Start::Fixed(fixed) => {
                print.add(&fixed.side.to_le_bytes());
                print.add(&fixed.shares);
                print.add(format!("{:?}", fixed.marks).as_bytes());
            }
        }
        print.add(self.follower.as_os_str().as_encoded_bytes());
    }

    /// Всё, что меняет мягкий край той же формы.
    pub(crate) fn add_edge(&self, print: &mut Fingerprint) {
        let Some(edge) = &self.edge else {
            return;
        };
        print.add(edge.model.as_os_str().as_encoded_bytes());
        print.add(format!("{:?}", edge.band).as_bytes());
        print.add(&edge.detail.to_le_bytes());
    }
}

/// Один и тот же предмет, показанный на разных кадрах: сначала человек его выбрал, потом местами поправил. Каждый показ
/// виден в полную силу до середины пути к соседнему, а там одна форма быстро перетекает в другую: растянутый переход
/// оставлял бы добавленное полупрозрачным. За соседними показами правка не трогает ничего. Копия дешёвая.
#[derive(Clone, Debug, PartialEq)]
pub struct Takes {
    /// По порядку времени файла.
    takes: Arc<[Arc<Cutout>]>,
    /// Предмет, каким его выбрали до всех правок. Его маска бывает готова раньше остальных.
    first: Option<Arc<Cutout>>,
    /// Сколько длится переход между соседними показами.
    blend: MediaTime,
}

impl Takes {
    /// `None` — показов нет.
    pub fn new(mut takes: Vec<Arc<Cutout>>) -> Option<Self> {
        takes.sort_by_key(|take| take.at);
        (!takes.is_empty()).then(|| Self {
            takes: takes.into(),
            first: None,
            blend: MediaTime::ZERO,
        })
    }

    /// Тот же предмет вместе с тем, каким он был до правок.
    pub fn picked_as(self, first: Arc<Cutout>) -> Self {
        Self {
            first: Some(first),
            ..self
        }
    }

    /// С переходом такой длины между соседними показами. Без него одна форма сменяет другую за один кадр.
    pub fn blended(self, blend: MediaTime) -> Self {
        Self { blend, ..self }
    }

    /// Есть ли среди них этот.
    pub fn has(&self, cutout: &Cutout) -> bool {
        self.takes.iter().any(|own| **own == *cutout)
    }

    /// Те же показы, у каждого поменяли одно и то же: полку или сети.
    #[must_use]
    pub fn each(&self, change: impl Fn(&mut Cutout)) -> Self {
        let changed = |take: &Arc<Cutout>| {
            let mut take = Cutout::clone(take);
            change(&mut take);
            Arc::new(take)
        };
        Self {
            takes: self.takes.iter().map(changed).collect(),
            first: self.first.as_ref().map(changed),
            blend: self.blend,
        }
    }

    /// Чем маска одного предмета отличается от другой: по нему её узнают, не ходя на диск. Полка в него не входит.
    pub fn print(&self) -> u64 {
        let mut print = Fingerprint::default();
        for take in self.takes.iter().chain(&self.first) {
            print.add(take.source.as_os_str().as_encoded_bytes());
            take.add_shape(&mut print);
            take.add_edge(&mut print);
        }
        print.add(&self.blend.ticks().to_le_bytes());
        print.number()
    }

    /// Чем заменить показ, пока он считается: он же без последних мазков, соседний показ или предмет до всех правок.
    /// Человек только что видел именно это. Самый похожий первый.
    pub(crate) fn stand_ins(&self, moment: MediaTime) -> Vec<Arc<Cutout>> {
        let mut stand_ins = Vec::new();
        if let Some(main) = self.main_at(moment)
            && let Start::Fixed(fixed) = &main.start
        {
            for count in (1..fixed.marks.len()).rev() {
                let before = FixedShape {
                    marks: fixed.marks[..count].to_vec(),
                    ..FixedShape::clone(fixed)
                };
                stand_ins.push(Arc::new(Cutout {
                    start: Start::Fixed(Arc::new(before)),
                    ..Cutout::clone(main)
                }));
            }
        }
        stand_ins.extend(self.first.clone());
        let mut others: Vec<_> = self.takes.iter().collect();
        others.sort_by_key(|take| (take.at.ticks() - moment.ticks()).abs());
        stand_ins.extend(others.into_iter().cloned());
        stand_ins
    }

    pub fn all(&self) -> &[Arc<Cutout>] {
        &self.takes
    }

    /// Показ, который в этот момент файла виден лучше всех.
    pub fn main_at(&self, moment: MediaTime) -> Option<&Arc<Cutout>> {
        let mut takes = self.at(moment);
        let first = takes.next()?;
        let main = takes.fold(
            first,
            |main, other| if other.1 > main.1 { other } else { main },
        );
        Some(main.0)
    }

    /// Какие показы видны в этот момент файла и с какой долей. Их один или два, вместе — единица.
    pub(crate) fn at(&self, moment: MediaTime) -> impl Iterator<Item = (&Arc<Cutout>, f32)> {
        let after = self.takes.partition_point(|take| take.at <= moment);
        let before = after.checked_sub(1).map(|place| &self.takes[place]);
        let (first, second) = match (before, self.takes.get(after)) {
            (Some(before), Some(after)) => {
                let joint = self.joint(before, after);
                let share = if moment < joint.start {
                    0.0
                } else if moment >= joint.end {
                    1.0
                } else {
                    let passed = moment.saturating_sub(joint.start).ticks() as f64;
                    let whole = joint.end.saturating_sub(joint.start).ticks() as f64;
                    (passed / whole) as f32
                };
                (Some((before, 1.0 - share)), Some((after, share)))
            }
            (before, after) => (before.or(after).map(|only| (only, 1.0)), None),
        };
        first
            .into_iter()
            .chain(second)
            .filter(|(_, share)| *share > 0.0)
    }

    /// Где один показ сменяет соседний: посередине между ними, но не дальше самих показов.
    fn joint(&self, before: &Cutout, after: &Cutout) -> MediaRange {
        let whole = after.at.saturating_sub(before.at).ticks();
        let blend = self.blend.ticks().clamp(0, whole);
        let start = before.at.ticks() + (whole - blend) / 2;
        MediaRange::new(
            MediaTime::from_ticks(start),
            MediaTime::from_ticks(start + blend),
        )
    }

    /// Чего от масок этого предмета ждёт отрезок файла. `frame_rate` — у монтажа, который его показывает.
    pub fn needs_for(
        &self,
        span: MediaRange,
        frame_rate: FrameRate,
    ) -> impl Iterator<Item = CutoutNeed> {
        self.parts(span, spare_around(frame_rate))
            .map(|(cutout, span)| CutoutNeed { cutout, span })
    }

    /// Какая часть отрезка файла нужна от каждого показа. `spare` — запас за место, где его сменяет соседний.
    fn parts(
        &self,
        span: MediaRange,
        spare: MediaTime,
    ) -> impl Iterator<Item = (Arc<Cutout>, MediaRange)> {
        self.takes
            .iter()
            .enumerate()
            .filter_map(move |(place, take)| {
                let before = place.checked_sub(1).map(|place| &self.takes[place]);
                let start = before.map(|it| self.joint(it, take).start.saturating_sub(spare));
                let after = self.takes.get(place + 1);
                let end = after.map(|it| self.joint(take, it).end.saturating_add(spare));
                let start = start.map_or(span.start, |start| start.max(span.start));
                let end = end.map_or(span.end, |end| end.min(span.end));
                (start < end).then(|| (take.clone(), MediaRange::new(start, end)))
            })
    }
}

/// Какая часть маски нужна монтажу.
#[derive(Clone, Debug, PartialEq)]
pub struct CutoutNeed {
    pub cutout: Arc<Cutout>,
    pub span: MediaRange,
}

/// Вырезанный предмет и всё, что монтаж показывает из его файла.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownTakes {
    pub takes: Takes,
    /// По отрезку на клип: у разрезанного их несколько.
    pub spans: Vec<MediaRange>,
    pub frame_rate: FrameRate,
}

impl ShownTakes {
    pub(super) fn note(
        found: &mut Vec<Self>,
        takes: Takes,
        span: MediaRange,
        frame_rate: FrameRate,
    ) {
        let mut known = found.iter_mut();
        let known = known.find(|own| own.takes == takes && own.frame_rate == frame_rate);
        match known {
            Some(own) if own.spans.contains(&span) => {}
            Some(own) => own.spans.push(span),
            None => found.push(Self {
                takes,
                spans: vec![span],
                frame_rate,
            }),
        }
    }

    /// Чего от масок этого предмета ждёт монтаж, каждое один раз.
    pub fn needs(&self) -> Vec<CutoutNeed> {
        let mut needs = Vec::new();
        for span in &self.spans {
            for need in self.takes.needs_for(*span, self.frame_rate) {
                if !needs.contains(&need) {
                    needs.push(need);
                }
            }
        }
        needs
    }
}

/// Столько кадров монтажа запаса по краям: смесь кадров на замедлении заглядывает в соседний, а край успокаивают ещё
/// по одному с каждой стороны. У редкой съёмки кадр файла длиннее кадра монтажа.
const SPARE_FRAMES: i64 = 4;

/// На сколько раньше и позже самого клипа нужны его маски.
pub fn spare_around(frame_rate: FrameRate) -> MediaTime {
    frame_rate.frame_start(SPARE_FRAMES)
}

impl Timeline {
    /// Все вырезанные предметы монтажа вместе с составными клипами, каждый один раз: где бы его ни показывали, маска у него одна.
    pub fn takes_to_make(&self) -> Vec<ShownTakes> {
        let mut found = Vec::new();
        self.collect_takes(&mut HashSet::new(), &mut found);
        found
    }

    /// То же по кадрам, на которых предмет показали: за каждый берутся отдельно.
    pub fn cutouts_to_make(&self) -> Vec<CutoutNeed> {
        let mut needs = Vec::new();
        for need in self.takes_to_make().iter().flat_map(ShownTakes::needs) {
            if !needs.contains(&need) {
                needs.push(need);
            }
        }
        needs
    }

    fn collect_takes(&self, seen: &mut HashSet<(u64, bool)>, found: &mut Vec<ShownTakes>) {
        for track in self.drawn_tracks().into_iter().chain(&self.felt_tracks) {
            for clip in &track.clips {
                // Один составной клип бывает показан много раз. Его силуэт для частиц — отдельный показ.
                let is_plate = matches!(clip.content, VisualContent::Plate(_));
                if !seen.insert((clip.id, is_plate)) {
                    continue;
                }
                let (VisualContent::Media(segment) | VisualContent::Plate(Plate { segment, .. })) =
                    &clip.content
                else {
                    continue;
                };
                if let Material::Montage(inner) = &segment.material {
                    inner.collect_takes(seen, found);
                    continue;
                }
                let span = self.span_of(track, clip, segment);
                for takes in cutouts_of(clip) {
                    ShownTakes::note(found, takes, span, self.frame_rate);
                }
            }
        }
    }

    /// Какую часть файла показывает клип, считая переходы, которые заглядывают за его края.
    fn span_of(
        &self,
        track: &VisualTrack,
        clip: &VisualClip,
        segment: &MediaSegment,
    ) -> MediaRange {
        let seen = track.seen_range(clip);
        let spare = spare_around(self.frame_rate);
        let shown = MediaRange::new(
            seen.start.saturating_sub(spare),
            seen.end.saturating_add(spare),
        );
        segment.part_shown(clip.range.start, shown)
    }
}

impl MediaSegment {
    /// Какую часть файла показывает клип с началом `start`, пока идёт отрезок монтажа `shown`.
    pub(super) fn part_shown(&self, start: MediaTime, shown: MediaRange) -> MediaRange {
        // Скорость клипа меняется, но идёт он всегда в одну сторону.
        let ends = [shown.start, shown.end].map(|at| self.source_time(at.saturating_sub(start)));
        let first = ends[0].min(ends[1]).max(MediaTime::ZERO);
        // У стоп-кадра отрезок пуст, а кадр в нём есть.
        let least = first.saturating_add(MediaTime::from_ticks(1));
        MediaRange::new(first, ends[0].max(ends[1]).max(least))
    }
}

/// Предметы, которые вырезаны в клипе и в его эффектах. Набор масок от времени не зависит.
pub(crate) fn cutouts_of(clip: &VisualClip) -> Vec<Takes> {
    let mut cutouts: Vec<Takes> = Vec::new();
    let mut take = |masks: &[Mask]| {
        for mask in masks {
            if let MaskShape::Object(object) = &mask.shape
                && !cutouts.contains(&object.takes)
            {
                cutouts.push(object.takes.clone());
            }
        }
    };
    take(&clip.masks.at(clip.range.start));
    for effect in clip.effects.at(clip.range.start).iter() {
        effect.each(&mut |masked| take(&masked.masks));
    }
    cutouts
}
