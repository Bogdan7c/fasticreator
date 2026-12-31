//! Два слоя маски вместе: форма от трекера и мягкий край. Считается только то, чего ещё нет на плёнках.
use super::{
    Films,
    drift::{Drift, Order, Seen},
    film::{AFTER_ALL, BEFORE_ALL, Cover, FilmWriter},
    marks::Marks,
    scouts::{Crew, Edger, First, Holder, IsWanted},
    walk::{Shown, Walk, part},
};
use crate::{
    error::{EngineError, Result},
    render::study::{StudyDirection, StudyFit},
    time::{MediaRange, MediaTime},
    timeline::{Cutout, CutoutNeed, EdgeCare, FixedShape, PixelSize, Start},
};
use gpu::{Gpu, Size};

/// Одному трекеру крупнее не нужно: он всё равно сжимает кадр в квадрат 1024 × 1024.
const HOLDER_FIT: StudyFit = StudyFit::Shortest(1024);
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
    order: MakingOrder,
    watch: &Watch<'_>,
) -> Result<()> {
    let CutoutNeed { cutout, span } = need;
    let films = Films::of(cutout)?;
    let mut rough = FilmWriter::open(&films.rough, watch.is_wanted)?;
    let care = cutout.edge.as_ref().zip(films.fine.as_ref());
    if order == MakingOrder::RoughFirst && care.is_some() {
        let report = |share: f32| (watch.report)(share * ROUGH_SHARE);
        let watch = Watch {
            is_wanted: watch.is_wanted,
            report: &report,
        };
        // Сдвиги нужны плёнке, которую покажут последней, а это не она.
        Pass::new(gpu, crew, cutout, *span, &watch).run(&mut rough, None, None)?;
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
    let pass = Pass::new(gpu, crew, cutout, *span, &watch);
    let mut moves = FilmWriter::open(&films.moves, watch.is_wanted)?;
    let Some((care, path)) = care else {
        return pass.run(&mut rough, None, Some(&mut moves));
    };
    let mut fine = FilmWriter::open(path, watch.is_wanted)?;
    pass.run(
        &mut rough,
        Some(Edges {
            film: &mut fine,
            care,
            edger: None,
        }),
        Some(&mut moves),
    )
}

/// Плёнка мягкого края и тот, кто его рисует. Сеть заводим, только когда дошло до дела.
struct Edges<'a> {
    film: &'a mut FilmWriter,
    care: &'a EdgeCare,
    edger: Option<Box<dyn Edger>>,
}

/// Один проход по отрезку: в обе стороны по очереди, чтобы готовое росло вокруг показанного кадра.
struct Pass<'a> {
    gpu: &'a Gpu,
    crew: &'a dyn Crew,
    cutout: &'a Cutout,
    span: MediaRange,
    watch: &'a Watch<'a>,
}

/// Одна сторона прохода.
struct Side {
    walk: Walk,
    direction: StudyDirection,
    part: MediaRange,
    /// `None` — форма в этой стороне уже есть вся.
    holder: Option<Box<dyn Holder>>,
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
        cutout: &'a Cutout,
        span: MediaRange,
        watch: &'a Watch<'a>,
    ) -> Self {
        Self {
            gpu,
            crew,
            cutout,
            span,
            watch,
        }
    }

    fn run(
        &self,
        rough: &mut FilmWriter,
        mut edges: Option<Edges<'_>>,
        mut moves: Option<&mut FilmWriter>,
    ) -> Result<()> {
        let mut sides = Vec::new();
        for direction in [StudyDirection::Later, StudyDirection::Earlier] {
            let mut side = self.side(direction, rough, edges.as_ref())?;
            if let Some(side) = side.as_mut().filter(|_| moves.is_some()) {
                let PixelSize { width, height } = side.walk.size();
                side.drift = Some(Drift::new(self.gpu.clone(), Size { width, height })?);
            }
            sides.extend(side);
        }
        while sides.iter().any(|side| !side.is_over) {
            for side in sides.iter_mut().filter(|side| !side.is_over) {
                if !(self.watch.is_wanted)() {
                    return Err(EngineError::Cancelled);
                }
                self.step(side, rough, edges.as_mut(), moves.as_deref_mut())?;
            }
            (self.watch.report)(progress(&sides));
        }
        Ok(())
    }

    /// `None` — в этой стороне всё готово.
    fn side(
        &self,
        direction: StudyDirection,
        rough: &FilmWriter,
        edges: Option<&Edges<'_>>,
    ) -> Result<Option<Side>> {
        let Some(part) = part(self.cutout.at, self.span, direction) else {
            return Ok(None);
        };
        let has_shape = rough.covers(part);
        // Край нужен только на самом отрезке: у половинки разрезанного клипа предмет показали не в ней.
        let wanted = MediaRange::new(part.start.max(self.span.start), part.end.min(self.span.end));
        let has_edge = edges.is_none_or(|edges| edges.film.covers(wanted));
        if has_shape && has_edge {
            return Ok(None);
        }
        let fit = edges.map_or(HOLDER_FIT, |edges| StudyFit::Shortest(edges.care.detail));
        let holder = if has_shape {
            None
        } else {
            Some(self.crew.holder()?)
        };
        let walk = Walk::open(self.gpu, self.cutout, direction, fit)?;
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
        rough: &mut FilmWriter,
        mut edges: Option<&mut Edges<'_>>,
        moves: Option<&mut FilmWriter>,
    ) -> Result<()> {
        let Some(shown) = side.walk.next()? else {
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
                Some(edges) => (&*edges.film, edge.as_ref()),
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

    fn edge(
        &self,
        side: &Side,
        shown: &Shown,
        shape: &Cover,
        edges: &mut Edges<'_>,
    ) -> Result<Cover> {
        let edger = match &mut edges.edger {
            Some(edger) => edger,
            None => {
                let size = side.walk.size();
                let ready = self.crew.edger(edges.care, size, shape.width)?;
                edges.edger.insert(ready)
            }
        };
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
