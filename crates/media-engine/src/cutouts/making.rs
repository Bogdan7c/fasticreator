//! Два слоя маски вместе: форма от трекера и мягкий край. Считается только то, чего ещё нет на плёнках.
use super::{
    Films,
    drift::{Drift, Order, Seen},
    film::{AFTER_ALL, BEFORE_ALL, Cover, Damaged, FilmWriter, OpenFilm},
    marks::Marks,
    scouts::{Crew, Edger, First, Holder, IsWanted},
    walk::{Shown, Walk, part},
};
use crate::{
    error::{EngineError, Result},
    fingerprint::SeenFile,
    render::study::{StudyDirection, StudyFit},
    time::{MediaRange, MediaTime},
    timeline::{Cutout, CutoutNeed, EdgeCare, FixedShape, PixelSize, Start},
};
use gpu::{Gpu, Size};
use std::path::Path;

/// Одному трекеру крупнее не нужно: он всё равно сжимает кадр в квадрат 1024 × 1024.
pub(super) const HOLDER_FIT: StudyFit = StudyFit::Shortest(1024);
/// Какую долю всей работы занимает первый проход, когда сначала идёт одна форма.
const ROUGH_SHARE: f32 = 0.25;

/// В каком порядке считать.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MakingOrder {
    /// Каждый кадр выходит сразу готовым.
    #[default]
    Whole,
    /// Сначала форма на весь отрезок, потом край.
    RoughFirst,
}

/// Насколько верить тому, что на плёнках уже лежит.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    /// Оглавлению: в нём видно, какие кадры есть. Обычно этого довольно, а сверка читала бы плёнку целиком.
    #[default]
    Index,
    /// Ничему: каждый кадр читают и сверяют, и испорченный считают заново. Так готовят файл, и так чинят плёнку, порчу которой заметил показ.
    EveryFrame,
}

/// Кто следит за работой.
pub(super) struct Watch<'a> {
    pub(super) is_wanted: IsWanted<'a>,
    /// Получает готовую долю, от нуля до единицы, после каждого кадра.
    pub(super) report: &'a dyn Fn(f32),
}

/// Досчитывает маску на отрезке.
pub(super) fn make(
    gpu: &Gpu,
    crew: &dyn Crew,
    need: &CutoutNeed,
    (order, check): (MakingOrder, Check),
    watch: &Watch<'_>,
) -> Result<()> {
    let CutoutNeed { cutout, span } = need;
    let file = SeenFile::of(&cutout.source)?;
    let films = Films::seen(&file, cutout);
    let care = cutout.edge.as_ref().zip(films.fine.as_deref());
    if order == MakingOrder::RoughFirst && care.is_some() {
        let report = |share: f32| (watch.report)(share * ROUGH_SHARE);
        let watch = Watch {
            is_wanted: watch.is_wanted,
            report: &report,
        };
        // Сдвиги нужны плёнке, которую покажут последней, а это не она.
        let pass = Pass::new(gpu, crew, (cutout, *span), check, &watch);
        pass.run((&file, &films), None, Moves::Needless)?;
    }
    let passed = match order {
        MakingOrder::RoughFirst if care.is_some() => ROUGH_SHARE,
        _ => 0.0,
    };
    let report = |share: f32| (watch.report)(passed + (1.0 - passed) * share);
    let watch = Watch {
        is_wanted: watch.is_wanted,
        report: &report,
    };
    let pass = Pass::new(gpu, crew, (cutout, *span), check, &watch);
    pass.run((&file, &films), care, Moves::Wanted)
}

/// Записывать ли сдвиги между соседними кадрами.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Moves {
    Wanted,
    Needless,
}

/// Плёнка мягкого края и тот, кто его рисует. `None` — весь край на отрезке уже есть.
struct Edges {
    film: FilmWriter,
    edger: Option<Box<dyn Edger>>,
}

/// Что на плёнках было до начала. Читают их без замка.
struct Known {
    /// `None` — плёнки ещё нет.
    rough: Option<OpenFilm>,
    /// Внешнее `None` — край не нужен вовсе.
    fine: Option<Option<OpenFilm>>,
}

/// Кадры, которые на плёнках есть, но прочесть их нельзя.
#[derive(Default)]
struct Spoiled {
    rough: Vec<Damaged>,
    fine: Vec<Damaged>,
}

impl Known {
    /// Сверяет каждый кадр отрезка: испорченного всё равно что нет.
    fn check(&mut self, span: MediaRange, is_wanted: IsWanted<'_>) -> Result<Spoiled> {
        let check = |film: Option<&mut OpenFilm>| {
            let damaged = film.map(|film| film.forget_damaged(span, is_wanted));
            damaged.transpose().map(Option::unwrap_or_default)
        };
        Ok(Spoiled {
            rough: check(self.rough.as_mut())?,
            fine: check(self.fine.as_mut().and_then(Option::as_mut))?,
        })
    }

    fn has_shape(&self, part: MediaRange) -> bool {
        let rough = self.rough.as_ref();
        rough.is_some_and(|film| film.covers(part))
    }

    fn has_edge(&self, part: MediaRange) -> bool {
        self.fine
            .as_ref()
            .is_none_or(|film| film.as_ref().is_some_and(|film| film.covers(part)))
    }

    /// Клеток в стороне готовой формы.
    fn cells_at(&self, moment: MediaTime) -> Result<Option<u32>> {
        let shape = self.rough.as_ref().map(|film| film.cover_at(moment));
        Ok(shape.transpose()?.flatten().map(|cover| cover.width))
    }
}

/// Один проход по отрезку: в обе стороны по очереди, чтобы готовое росло вокруг показанного кадра.
struct Pass<'a> {
    gpu: &'a Gpu,
    crew: &'a dyn Crew,
    cutout: &'a Cutout,
    span: MediaRange,
    check: Check,
    watch: &'a Watch<'a>,
}

/// Одна сторона прохода.
struct Side {
    walk: Walk,
    direction: StudyDirection,
    part: MediaRange,
    /// `None` — форма в этой стороне уже есть вся.
    holder: Option<Box<dyn Holder>>,
    /// Есть ли в этой стороне что рисовать по краю.
    lacks_edge: bool,
    is_started: bool,
    is_over: bool,
    /// Измеритель сдвигов; `None` — они не нужны.
    drift: Option<Drift>,
    /// Мазки человека там, где они на этом кадре.
    marks: Marks,
    /// Когда виден прошлый кадр прохода.
    last: Option<MediaRange>,
    /// Докуда дошли.
    reached: MediaTime,
}

impl<'a> Pass<'a> {
    fn new(
        gpu: &'a Gpu,
        crew: &'a dyn Crew,
        (cutout, span): (&'a Cutout, MediaRange),
        check: Check,
        watch: &'a Watch<'a>,
    ) -> Self {
        Self {
            gpu,
            crew,
            cutout,
            span,
            check,
            watch,
        }
    }

    /// `care` — каким быть краю и на какую плёнку его писать; `None` — нужна одна форма.
    ///
    /// Сети и файл открывают раньше плёнок: модель с диска загружается и две минуты, а плёнку всё это время ждал бы экспорт. По дороге её мог дописать кто-то другой, и
    /// готовые кадры просто пропустят.
    ///
    /// `file` — файл, каким он был до этого: заменили его — дальше на плёнку не ложится ничего.
    fn run(
        &self,
        (file, films): (&SeenFile, &Films),
        care: Option<(&EdgeCare, &Path)>,
        moves: Moves,
    ) -> Result<()> {
        let mut known = Known {
            rough: OpenFilm::open(&films.rough),
            fine: care.map(|(_, path)| OpenFilm::open(path)),
        };
        let spoiled = match self.check {
            Check::Index => Spoiled::default(),
            Check::EveryFrame => {
                // Предмет ведут от показанного кадра, поэтому нужны и кадры между ним и отрезком.
                let from = self.span.start.min(self.cutout.at);
                // И сам показанный: с него начинают обе стороны.
                let shown = self.cutout.at.saturating_add(MediaTime::from_ticks(1));
                let to = self.span.end.max(shown);
                known.check(MediaRange::new(from, to), self.watch.is_wanted)?
            }
        };
        let mut sides = Vec::new();
        for direction in [StudyDirection::Later, StudyDirection::Earlier] {
            let mut side = self.side(direction, &known, care.map(|(care, _)| care))?;
            if let Some(side) = side.as_mut().filter(|_| moves == Moves::Wanted) {
                let PixelSize { width, height } = side.walk.size();
                side.drift = Some(Drift::new(self.gpu.clone(), Size { width, height })?);
            }
            sides.extend(side);
        }
        if sides.is_empty() {
            return Ok(());
        }
        let edger = care.map(|(care, _)| self.edger(care, &sides, &known));
        let edger = edger.transpose()?.flatten();
        drop(known);
        let is_wanted = self.watch.is_wanted;
        let mut rough = FilmWriter::open(&films.rough, is_wanted)?;
        rough.forget(&spoiled.rough);
        let moves = (moves == Moves::Wanted).then(|| FilmWriter::open(&films.moves, is_wanted));
        let mut moves = moves.transpose()?;
        let fine = care.map(|(_, path)| FilmWriter::open(path, is_wanted));
        let mut edges = fine.transpose()?.map(|mut film| {
            film.forget(&spoiled.fine);
            Edges { film, edger }
        });
        while sides.iter().any(|side| !side.is_over) {
            for side in sides.iter_mut().filter(|side| !side.is_over) {
                if !is_wanted() {
                    return Err(EngineError::Cancelled);
                }
                let films = (&mut rough, edges.as_mut(), moves.as_mut());
                self.step(side, file, films)?;
            }
            (self.watch.report)(progress(&sides));
        }
        Ok(())
    }

    /// `None` — рисовать нечего: край есть весь.
    fn edger(
        &self,
        care: &EdgeCare,
        sides: &[Side],
        known: &Known,
    ) -> Result<Option<Box<dyn Edger>>> {
        let lacks_edge = sides.iter().any(|side| side.lacks_edge);
        let Some(side) = sides.first().filter(|_| lacks_edge) else {
            return Ok(None);
        };
        let holder = sides.iter().find_map(|side| side.holder.as_ref());
        let cells = match holder {
            Some(holder) => holder.side(),
            // Форма уже есть вся, и её клетки те же, что были у трекера.
            None => known
                .cells_at(self.cutout.at)?
                .ok_or(EngineError::NothingToTrack)?,
        };
        let ready = self
            .crew
            .edger(care, side.walk.size(), cells, self.watch.is_wanted);
        ready.map(Some)
    }

    /// `None` — в этой стороне всё готово.
    fn side(
        &self,
        direction: StudyDirection,
        known: &Known,
        care: Option<&EdgeCare>,
    ) -> Result<Option<Side>> {
        let Some(part) = part(self.cutout.at, self.span, direction) else {
            return Ok(None);
        };
        let has_shape = known.has_shape(part);
        // Край нужен только на самом отрезке: у половинки разрезанного клипа предмет показали не в ней.
        let wanted = MediaRange::new(part.start.max(self.span.start), part.end.min(self.span.end));
        let has_edge = known.has_edge(wanted);
        if has_shape && has_edge {
            return Ok(None);
        }
        let fit = care.map_or(HOLDER_FIT, |care| StudyFit::Shortest(care.detail));
        let holder = if has_shape {
            None
        } else {
            Some(self.crew.holder(self.watch.is_wanted)?)
        };
        // С кадра, на котором показали предмет, начинают обе стороны.
        let walk = Walk::open(self.gpu, self.cutout, self.cutout.at, direction, fit)?;
        let marks = match &self.cutout.start {
            Start::Hint(_) => &[][..],
            Start::Fixed(fixed) => &fixed.marks,
        };
        Ok(Some(Side {
            marks: Marks::new(marks, walk.size()),
            walk,
            direction,
            part,
            holder,
            lacks_edge: !has_edge,
            is_started: false,
            is_over: false,
            drift: None,
            last: None,
            reached: self.cutout.at,
        }))
    }

    fn step(
        &self,
        side: &mut Side,
        file: &SeenFile,
        (rough, mut edges, moves): (&mut FilmWriter, Option<&mut Edges>, Option<&mut FilmWriter>),
    ) -> Result<()> {
        let shown = side.walk.next()?;
        // Кадр прочитан, и файл всё ещё прежний — значит, кадр из него.
        file.check()?;
        let Some(shown) = shown else {
            // Дальше кадров нет: крайний стоит на экране и там.
            let edge = match side.direction {
                StudyDirection::Later => AFTER_ALL,
                StudyDirection::Earlier => BEFORE_ALL,
            };
            let last = side.last_seen();
            rough.stretch(last, edge)?;
            if let Some(edges) = edges {
                edges.film.stretch(last, edge)?;
            }
            side.is_over = true;
            return Ok(());
        };
        let seen = MediaRange::new(shown.from, shown.until.unwrap_or(AFTER_ALL));
        if let Some(drift) = &mut side.drift {
            drift.see(&shown.picture)?;
            if !side.marks.is_empty()
                && let Some(way) = drift.way()?
            {
                side.marks.follow(way);
            }
        }
        let shape = self.shape(side, &shown, rough)?;
        side.is_started = true;
        let edge = match &mut edges {
            Some(edges) if seen.intersects(self.span) && !edges.film.has(shown.from) => {
                Some(self.edge(side, &shown, &shape, edges)?)
            }
            _ => None,
        };
        if let Some(moves) = moves {
            // Лучшая маска кадра: она и её плёнка.
            let (film, cover) = match &edges {
                Some(edges) => (&edges.film, edge.as_ref()),
                None => (&*rough, Some(&shape)),
            };
            // Раньше самой маски: после обрыва по готовой маске видно, что сдвиги к ней уже есть.
            self.moves(side, seen, (film, cover), moves)?;
        }
        if !rough.has(shown.from) {
            rough.add(seen, &shape)?;
        }
        if let Some((edges, cover)) = edges.zip(edge) {
            edges.film.add(seen, &cover)?;
        }
        side.last = Some(seen);
        side.reached = match side.direction {
            StudyDirection::Later => seen.end,
            StudyDirection::Earlier => seen.start,
        };
        side.is_over = match side.direction {
            StudyDirection::Later => seen.end >= side.part.end,
            StudyDirection::Earlier => seen.start <= side.part.start,
        };
        Ok(())
    }

    /// Записывает сдвиги между прошлым кадром и этим. Лежат они у того из двух, что в файле раньше.
    fn moves(
        &self,
        side: &mut Side,
        seen: MediaRange,
        (film, cover): (&FilmWriter, Option<&Cover>),
        moves: &mut FilmWriter,
    ) -> Result<()> {
        let Some((drift, last)) = side.drift.as_mut().zip(side.last) else {
            return Ok(());
        };
        let (early, order) = match side.direction {
            StudyDirection::Later => (last, Order::Later),
            StudyDirection::Earlier => (seen, Order::Earlier),
        };
        if moves.has(early.start) {
            return Ok(());
        }
        let ready = match cover {
            Some(_) => None,
            None => film.cover_at(seen.start)?,
        };
        let (Some(old), Some(new)) = (film.cover_at(last.start)?, cover.or(ready.as_ref())) else {
            // За краем отрезка масок нет, и сравнивать нечего.
            return Ok(());
        };
        if let Some(pair) = drift.pair(Seen { old: &old, new }, order)? {
            moves.add(early, &pair.cover())?;
        }
        Ok(())
    }

    /// Форма предмета в кадре: от трекера или уже готовая.
    fn shape(&self, side: &mut Side, shown: &Shown, rough: &FilmWriter) -> Result<Cover> {
        let Some(holder) = &mut side.holder else {
            return rough
                .cover_at(shown.from)?
                .ok_or(EngineError::NothingToTrack);
        };
        let is_wanted = self.watch.is_wanted;
        if side.is_started {
            holder.find(&shown.picture, is_wanted)
        } else {
            let first = match &self.cutout.start {
                Start::Hint(hint) => First::Hint(*hint),
                Start::Fixed(fixed) => First::Shape(side.marks.shape(&seen_by_person(fixed))),
            };
            holder.show(&shown.picture, first, is_wanted)
        }
    }

    fn edge(&self, side: &Side, shown: &Shown, shape: &Cover, edges: &mut Edges) -> Result<Cover> {
        // Пока открывали файл, готовый край могли испортить или убрать: возьмутся снова.
        let edger = edges.edger.as_mut().ok_or(EngineError::NothingToTrack)?;
        if side.marks.is_empty() {
            return edger.draw(&shown.picture, shape, &[], self.watch.is_wanted);
        }
        let marked = side.marks.shape(shape);
        // На кадре правки форма уже исправлена, а что изменил человек, видно по прежней.
        let seen = match &self.cutout.start {
            Start::Fixed(fixed) if side.last.is_none() => Some(seen_by_person(fixed)),
            _ => None,
        };
        let before = match &seen {
            Some(seen) if seen.points.len() == shape.points.len() => seen,
            _ => shape,
        };
        let orders = side.marks.orders(before, &marked);
        let mut matte = edger.draw(&shown.picture, &marked, &orders, self.watch.is_wanted)?;
        side.marks.soften(&mut matte, shape.height);
        Ok(matte)
    }
}

/// Форма до мазков: такой её видел человек.
fn seen_by_person(fixed: &FixedShape) -> Cover {
    Cover {
        width: fixed.side,
        height: fixed.side,
        points: fixed.shares.clone(),
    }
}

impl Side {
    /// Момент, который точно лежит в последнем показанном кадре.
    fn last_seen(&self) -> MediaTime {
        match self.direction {
            StudyDirection::Later => self.reached.saturating_sub(MediaTime::from_ticks(1)),
            StudyDirection::Earlier => self.reached,
        }
    }

    fn passed(&self) -> i64 {
        let ticks = match self.direction {
            StudyDirection::Later => self.reached.saturating_sub(self.part.start),
            StudyDirection::Earlier => self.part.end.saturating_sub(self.reached),
        };
        ticks.ticks().clamp(0, self.whole())
    }

    fn whole(&self) -> i64 {
        self.part.duration().ticks().max(1)
    }
}

fn progress(sides: &[Side]) -> f32 {
    let passed = |side: &Side| {
        if side.is_over {
            side.whole()
        } else {
            side.passed()
        }
    };
    let whole: i64 = sides.iter().map(Side::whole).sum();
    let done: i64 = sides.iter().map(passed).sum();
    done as f32 / whole.max(1) as f32
}
