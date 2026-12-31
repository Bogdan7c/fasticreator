//! Починка пути: какой кусок пересчитать и как вшить новый, не тронув остального.
//!
//! Положения всегда отсчитываются от самой первой рамки предмета. Рамка, поправленная позже, —
//! это только место, с которого ищут заново, поэтому привязанное от починки не прыгает.
use super::{
    Corners, MotionPath, Outline, PathPoint, Pose, Trust, WhenHidden,
    path::{BLINK, Blend, NOWHERE},
};
use crate::model::time::{Time, TimeSpan};
use projection::Projection;

/// Кусок пути вокруг одного кадра.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    /// Что трекер думает о кадре. `None` — он его не смотрел.
    pub trust: Option<Trust>,
    pub span: TimeSpan,
}

/// Новый кусок для старого пути.
#[derive(Debug, Clone, Copy)]
pub struct Patch<'a> {
    pub span: TimeSpan,
    /// Найденное от поправленной рамки и отсчитанное от неё же. Кадры по краям `span`, которые
    /// старый путь тоже знает, служат для стыковки.
    pub found: &'a MotionPath,
    /// Где поправленная рамка относительно первой.
    pub start: Pose,
    /// Первая рамка: её шириной меряется, сошлись ли старый путь с новым.
    pub outline: &'a Outline,
    pub beginning: Beginning,
}

/// Как новый кусок начинается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beginning {
    /// Подвинуться к старому пути: до куска он был верен.
    Joined,
    /// Встать ровно туда, куда рамку поставил человек: старый путь здесь уже уплыл.
    Placed,
}

/// Насколько старый путь отличается от нового на общем кадре.
#[derive(Clone, Copy)]
struct Seam {
    at: Time,
    shift: Shift,
}

/// Поправка места и углов поверхности.
#[derive(Clone, Copy)]
struct Shift {
    pose: Pose,
    corners: Corners,
}

impl Shift {
    const NONE: Self = Self {
        pose: NOWHERE,
        corners: Corners::ZERO,
    };

    fn toward(&self, other: &Self, share: f32) -> Self {
        Self {
            pose: self.pose.toward(&other.pose, share),
            corners: self.corners.toward(&other.corners, share),
        }
    }

    /// Поправленная точка. Если углы после поправки перекрутились, наклон остаётся найденным.
    fn applied(&self, point: PathPoint) -> PathPoint {
        let corners = point.surface.plus(self.corners);
        PathPoint {
            pose: point.pose.shifted(&self.pose),
            surface: corners.sound().unwrap_or(point.surface),
            ..point
        }
    }
}

impl Patch<'_> {
    /// Найденная точка, отсчитанная от первой рамки предмета, а не от поправленной.
    ///
    /// `tilt` — углы первой рамки на поправленном кадре. Рамку рукой ставят прямо, а предмет в
    /// этот момент мог быть наклонён: новый наклон прибавляется к известному.
    fn counted(&self, point: &PathPoint, tilt: Corners) -> PathPoint {
        let placed = self.outline.corners_at(&self.start);
        let moved = Projection::between(&placed.into(), &point.surface.into());
        let corners = moved.and_then(|moved| moved.apply_quad(&tilt.into()));
        PathPoint {
            pose: point.pose.counted_from(&self.start),
            surface: corners
                .map(Corners::from)
                .and_then(Corners::sound)
                .unwrap_or(point.surface),
            ..*point
        }
    }
}

impl MotionPath {
    /// Настоящее место предмета на кадре, без сглаживания.
    pub fn pose_at(&self, at: Time) -> Pose {
        self.shown_pose(at, 0.0, WhenHidden::Continue)
    }

    /// Что пересчитывать, если рамку поправили в момент файла `at`. `watched` — часть файла,
    /// которую показывает клип.
    ///
    /// Сомнительное место чинится само по себе. Уверенное, но неверное — до конца пути: дальше
    /// трекер вёл уже не то. Кадры из `checked` человек уже проверил: дальше ближайшего из них
    /// уверенный путь не трогаем. За краем пути досматриваем остаток клипа.
    pub fn stretch_at(&self, at: Time, watched: TimeSpan, checked: &[Time]) -> Stretch {
        let points = self.points();
        let trust = self.trust_at(at);
        let last = points[points.len() - 1].from;
        let span = match trust {
            None if at < points[0].from => TimeSpan::new(watched.start().min(at), points[0].from),
            None => {
                let end = watched.end().max(after(at));
                TimeSpan::new(after(last), end)
            }
            Some(Trust::Sure) => {
                let shown = points.partition_point(|point| point.from <= at) - 1;
                let start = points[shown].from;
                let known = checked.iter().find(|known| **known > start);
                TimeSpan::new(start, known.map_or(self.end(), |known| *known))
            }
            Some(_) => self.shaky_around(at),
        };
        Stretch { trust, span }
    }

    /// Все кадры подряд, которым нельзя верить. Короткий проблеск уверенности их не разделяет.
    fn shaky_around(&self, at: Time) -> TimeSpan {
        let points = self.points();
        let shown = points.partition_point(|point| point.from <= at).max(1) - 1;
        let is_near = |a: usize, b: usize| {
            (points[a].from.ticks() - points[b].from.ticks()).abs() < BLINK.ticks()
        };
        let is_shaky = |index: &usize| points[*index].trust != Trust::Sure;
        let (mut first, mut last) = (shown, shown);
        while let Some(index) = (0..first)
            .rev()
            .take_while(|index| is_near(first, *index))
            .find(is_shaky)
        {
            first = index;
        }
        while let Some(index) = (last + 1..points.len())
            .take_while(|index| is_near(*index, last))
            .find(is_shaky)
        {
            last = index;
        }
        let end = points.get(last + 1).map_or(self.end(), |next| next.from);
        TimeSpan::new(points[first].from, end)
    }

    /// Тот же кусок и по одному известному кадру с каждой стороны: по ним сойдутся стыки.
    pub fn with_neighbours(&self, span: TimeSpan) -> TimeSpan {
        let points = self.points();
        let (before, next) = self.around(span);
        let end = next.map(|index| points.get(index + 1).map_or(self.end(), |point| point.from));
        TimeSpan::new(
            before.map_or(span.start(), |index| points[index].from),
            end.unwrap_or(span.end()),
        )
    }

    /// Последний кадр до куска и первый после него.
    fn around(&self, span: TimeSpan) -> (Option<usize>, Option<usize>) {
        let points = self.points();
        let first = points.partition_point(|point| point.from < span.start());
        let next = points.partition_point(|point| point.from < span.end());
        (
            first.checked_sub(1),
            Some(next).filter(|it| *it < points.len()),
        )
    }

    /// Места, где стоит посмотреть самому: трекер сомневался или потерял предмет. Если на предмете
    /// что-то лежит (`needs_surface`), плохое место — и неуверенный наклон. Мгновения и куски, где
    /// человек уже был, не в счёт.
    pub fn troubles(&self, needs_surface: bool, checked: &[Time]) -> Vec<TimeSpan> {
        let is_good = |point: &PathPoint| {
            point.trust == Trust::Sure && (point.is_surface_sure || !needs_surface)
        };
        let mut found: Vec<TimeSpan> = Vec::new();
        let points = self.points();
        for (index, point) in points.iter().enumerate() {
            if is_good(point) {
                continue;
            }
            let end = points.get(index + 1).map_or(self.end(), |next| next.from);
            match found.last_mut() {
                Some(last) if point.from.ticks() - last.end().ticks() < BLINK.ticks() => {
                    *last = TimeSpan::new(last.start(), end);
                }
                _ => found.push(TimeSpan::new(point.from, end)),
            }
        }
        found.retain(|span| {
            let is_long = span.end().ticks() - span.start().ticks() >= BLINK.ticks();
            is_long && !checked.iter().any(|known| contains(*span, *known))
        });
        found
    }

    /// Ровный ход через кусок, по кадрам вокруг него. `None` — опереться не на что: вокруг куска
    /// пути нет.
    pub fn glided(&self, span: TimeSpan) -> Option<Self> {
        let points = self.points();
        let (before, next) = self.around(span);
        let (before, next) = (before.map(|it| points[it]), next.map(|it| points[it]));
        let place = |at: Time| match (before, next) {
            (Some(before), Some(next)) => {
                let share = share_between(before.from, next.from, at);
                let pose = before.pose.toward(&next.pose, share);
                Some((pose, before.surface.toward(&next.surface, share)))
            }
            (Some(only), None) | (None, Some(only)) => Some((only.pose, only.surface)),
            (None, None) => None,
        };
        let glided = points.iter().map(|point| {
            if !contains(span, point.from) {
                return Some(*point);
            }
            let (pose, surface) = place(point.from)?;
            Some(PathPoint {
                pose,
                surface,
                is_surface_sure: true,
                trust: Trust::Sure,
                ..*point
            })
        });
        Self::new(glided.collect::<Option<_>>()?)
    }

    /// Считает, что на этом куске предмета не видно: привязанное поступит так, как ему велено
    /// без предмета.
    pub fn hidden_in(&self, span: TimeSpan) -> Option<Self> {
        let hidden = self.points().iter().map(|point| {
            let trust = if contains(span, point.from) {
                Trust::Hidden
            } else {
                point.trust
            };
            PathPoint { trust, ..*point }
        });
        Self::new(hidden.collect())
    }

    /// Вшивает новый кусок. Меняется только то, что действительно нашли: недосчитанное остаётся
    /// прежним.
    ///
    /// Рамку поправили рукой, и на пару точек она мимо. Чтобы привязанное не дёрнулось на стыке,
    /// новый кусок подвигается к старому пути там, где оба уверены и говорят об одном месте.
    ///
    /// `drawn_at` — кадр файла, на котором рамку поправили.
    pub fn mended(&self, patch: Patch<'_>, drawn_at: Time) -> Option<Self> {
        let tilt = self.tilt_at(drawn_at, &patch);
        let found = patch.found.points();
        let known = self.points();
        let (first, last) = (found[0].from, found[found.len() - 1].from);
        let (before, next) = self.around(patch.span);
        let seam = |index: Option<usize>| self.seam(index?, &patch, tilt);
        let start = match patch.beginning {
            Beginning::Joined => seam(before),
            Beginning::Placed => Some(Seam {
                at: found[0].from,
                shift: Shift::NONE,
            }),
        };
        let seams = (start, seam(next));
        let is_kept = |point: &&PathPoint| {
            !contains(patch.span, point.from) || point.from < first || last < point.from
        };
        let mut points: Vec<PathPoint> = known.iter().filter(is_kept).copied().collect();
        let fresh = found
            .iter()
            .filter(|point| contains(patch.span, point.from))
            .map(|point| shift_at(seams, point.from).applied(patch.counted(point, tilt)));
        points.extend(fresh);
        points.sort_by_key(|point| point.from);
        Self::new(points)
    }

    /// Углы первой рамки там, куда её поставили. Наклон берётся из прежнего пути, если он там был
    /// подтверждён.
    fn tilt_at(&self, drawn_at: Time, patch: &Patch<'_>) -> Corners {
        let placed = patch.outline.corners_at(&patch.start);
        if self.trust_at(drawn_at).is_none() || !self.is_surface_sure_at(drawn_at) {
            return placed;
        }
        let known = self.shown_surface(drawn_at, 0.0, WhenHidden::Continue);
        let was = patch.outline.corners_at(&self.pose_at(drawn_at));
        let moved = Projection::between(&was.into(), &placed.into());
        moved
            .and_then(|moved| moved.apply_quad(&known.into()))
            .map(Corners::from)
            .and_then(Corners::sound)
            .unwrap_or(placed)
    }

    fn seam(&self, index: usize, patch: &Patch<'_>, tilt: Corners) -> Option<Seam> {
        let old = self.points()[index];
        let found = patch.found.points();
        let new = found
            .binary_search_by_key(&old.from, |point| point.from)
            .ok()
            .map(|index| found[index])?;
        let counted = patch.counted(&new, tilt);
        let pose = counted.pose;
        let shift = Shift {
            pose: Pose {
                place: old.pose.place.minus(pose.place),
                scale: old.pose.scale / pose.scale,
                rotation: (old.pose.rotation - pose.rotation + 180.0).rem_euclid(360.0) - 180.0,
            },
            corners: old.surface.minus(counted.surface),
        };
        let away = shift.pose.place.length();
        let is_same_place = away < patch.outline.size.x * old.pose.scale / 2.0;
        let are_sure = old.trust == Trust::Sure && new.trust == Trust::Sure;
        (are_sure && is_same_place).then_some(Seam {
            at: old.from,
            shift,
        })
    }
}

/// Поправка между стыками меняется плавно, а с одной стороны остаётся постоянной.
fn shift_at(seams: (Option<Seam>, Option<Seam>), at: Time) -> Shift {
    match seams {
        (Some(before), Some(after)) => {
            let share = share_between(before.at, after.at, at);
            before.shift.toward(&after.shift, share)
        }
        (Some(only), None) | (None, Some(only)) => only.shift,
        (None, None) => Shift::NONE,
    }
}

fn share_between(start: Time, end: Time, at: Time) -> f32 {
    let whole = (end.ticks() - start.ticks()) as f64;
    ((at.ticks() - start.ticks()) as f64 / whole) as f32
}

const fn after(at: Time) -> Time {
    Time::from_ticks(at.ticks() + 1)
}

fn contains(span: TimeSpan, at: Time) -> bool {
    span.start() <= at && at < span.end()
}

impl Pose {
    /// Положение, отсчитанное от рамки `start`, — от того же, от чего отсчитана она сама.
    pub fn counted_from(self, start: &Self) -> Self {
        Self {
            // Место трекер и так отсчитывает от середины картинки.
            place: self.place,
            scale: self.scale * start.scale,
            rotation: self.rotation + start.rotation,
        }
    }

    fn shifted(self, shift: &Self) -> Self {
        Self {
            place: self.place.plus(shift.place),
            scale: self.scale * shift.scale,
            rotation: self.rotation + shift.rotation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scene::{HIDDEN, OUTLINE, path, pose, seconds};
    use super::*;
    use crate::model::mask::MaskVector;

    fn span(start: f64, end: f64) -> TimeSpan {
        TimeSpan::new(seconds(start), seconds(end))
    }

    /// Что нашёл бы трекер от рамки, поставленной в момент `drawn` с ошибкой `slip`.
    fn found(watched: TimeSpan, drawn: f64, slip: f32) -> (MotionPath, Pose) {
        let mut start = pose(drawn);
        start.place.x += slip;
        let points = (0..900).map(|frame| f64::from(frame) / 30.0);
        let points = points.filter(|at| contains(watched, seconds(*at)));
        let points = points.map(|at| {
            let known = pose(at);
            let away = MaskVector::new(slip, 0.0);
            PathPoint {
                from: seconds(at),
                pose: Pose {
                    place: known.place.plus(away),
                    scale: known.scale / start.scale,
                    rotation: known.rotation - start.rotation,
                },
                surface: OUTLINE.corners_at(&known).map(|it| it.plus(away)),
                is_surface_sure: true,
                trust: Trust::Sure,
            }
        });
        (MotionPath::new(points.collect()).unwrap(), start)
    }

    fn mend(old: &MotionPath, at: f64, watched: TimeSpan, slip: f32) -> MotionPath {
        let stretch = old.stretch_at(seconds(at), watched, &[]);
        let around = match stretch.trust {
            Some(Trust::Sure) => stretch.span,
            _ => old.with_neighbours(stretch.span),
        };
        let (found, start) = found(around, at, slip);
        let beginning = match stretch.trust {
            Some(Trust::Sure) => Beginning::Placed,
            _ => Beginning::Joined,
        };
        let patch = Patch {
            span: stretch.span,
            found: &found,
            start,
            outline: &OUTLINE,
            beginning,
        };
        old.mended(patch, seconds(at)).unwrap()
    }

    /// Ошибка на кадре, который виден в момент `at`.
    fn miss(path: &MotionPath, at: f64) -> f32 {
        let at = (at * 30.0 + 1e-6).floor() / 30.0;
        let (shown, known) = (path.pose_at(seconds(at)), pose(at));
        let away = shown.place.minus(known.place);
        away.x.hypot(away.y)
            + (shown.scale - known.scale).abs()
            + (shown.rotation - known.rotation).abs()
            + corner_miss(path, at)
    }

    /// Насколько углы поверхности разошлись с углами рамки: этот предмет камере не наклоняется.
    fn corner_miss(path: &MotionPath, at: f64) -> f32 {
        let shown = path.shown_surface(seconds(at), 0.0, WhenHidden::Continue);
        let away = shown.minus(OUTLINE.corners_at(&pose(at)));
        away.0
            .map(MaskVector::length)
            .into_iter()
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_bad_stretch_is_found_whole_even_with_a_glimpse_inside() {
        let mut points = path().points().to_vec();
        points[130].trust = Trust::Sure;
        points[118].trust = Trust::Doubtful;
        let path = MotionPath::new(points).unwrap();
        let stretch = path.stretch_at(seconds(4.6), span(0.0, 10.0), &[]);
        assert_eq!(stretch.trust, Some(Trust::Hidden));
        assert_eq!(stretch.span.start(), path.points()[118].from);
        assert_eq!(stretch.span.end(), seconds(HIDDEN.end));
    }

    /// Путь уплыл с пятой секунды; на восьмой человек уже всё поправил, и дальше путь верен.
    #[test]
    fn a_new_search_stops_at_the_frame_a_human_has_checked() {
        let mut points = path().points().to_vec();
        for point in &mut points[180..240] {
            point.pose.place.x += 0.03;
            let away = MaskVector::new(0.03, 0.0);
            point.surface = point.surface.map(|corner| corner.plus(away));
        }
        let old = MotionPath::new(points).unwrap();
        let checked = [seconds(2.0), seconds(8.0), seconds(12.0)];
        let stretch = old.stretch_at(seconds(6.0), span(0.0, 20.0), &checked);
        assert_eq!(stretch.span, span(6.0, 8.0));
        let around = TimeSpan::new(seconds(6.0), old.with_neighbours(stretch.span).end());
        // Рамку поставили точно, а трекер к восьмой секунде снова немного уплыл.
        let (exact, start) = found(around, 6.0, 0.0);
        let drifted = exact.points().iter().map(|point| {
            let passed = (point.from.ticks() - seconds(6.0).ticks()) as f32;
            let away = 0.004 * passed / (seconds(8.0).ticks() - seconds(6.0).ticks()) as f32;
            let away = MaskVector::new(away, 0.0);
            PathPoint {
                pose: Pose {
                    place: point.pose.place.plus(away),
                    ..point.pose
                },
                surface: point.surface.map(|corner| corner.plus(away)),
                ..*point
            }
        });
        let found = MotionPath::new(drifted.collect()).unwrap();
        let patch = Patch {
            span: stretch.span,
            found: &found,
            start,
            outline: &OUTLINE,
            beginning: Beginning::Placed,
        };
        let mended = old.mended(patch, seconds(6.0)).unwrap();
        assert_eq!(mended.points().len(), old.points().len());
        // Кадр поправки стоит точно, стык сошёлся, увод между ними убран.
        for at in [6.0, 6.5, 7.0, 7.9, 8.0, 9.0] {
            assert!(miss(&mended, at) < 1e-3, "{at}: {}", miss(&mended, at));
        }
        assert_eq!(mended.points()[240..], old.points()[240..]);
        assert_eq!(mended.points()[..180], old.points()[..180]);
    }

    #[test]
    fn troubles_are_long_unchecked_and_joined() {
        let mut points = path().points().to_vec();
        // Мгновение сомнения; длинное сомнение с проблеском внутри; потерянный наклон.
        points[30].trust = Trust::Doubtful;
        for point in &mut points[60..90] {
            point.trust = Trust::Doubtful;
        }
        points[75].trust = Trust::Sure;
        for point in &mut points[200..220] {
            point.is_surface_sure = false;
        }
        let path = MotionPath::new(points).unwrap();
        let frame = |index: usize| path.points()[index].from;
        let doubt = TimeSpan::new(frame(60), frame(90));
        let hidden = span(HIDDEN.start, HIDDEN.end);
        let tilt = TimeSpan::new(frame(200), frame(220));
        assert_eq!(path.troubles(false, &[]), [doubt, hidden]);
        assert_eq!(path.troubles(true, &[]), [doubt, hidden, tilt]);
        assert_eq!(
            path.troubles(true, &[frame(70), seconds(9.0)]),
            [hidden, tilt]
        );
    }

    #[test]
    fn a_hidden_stretch_is_mended_without_jumps_at_its_ends() {
        let old = path();
        let mended = mend(&old, 4.5, span(0.0, 10.0), 0.004);
        assert_eq!(mended.points().len(), old.points().len());
        for frame in 0..599 {
            let at = f64::from(frame) / 30.0 + 0.001;
            assert!(miss(&mended, at) < 2e-3, "{at}: {}", miss(&mended, at));
        }
        assert!(mended.points().iter().all(|it| it.trust == Trust::Sure));
    }

    #[test]
    fn a_confident_mistake_is_replaced_up_to_the_end_and_not_smoothed_away() {
        let mut points = path().points().to_vec();
        for point in &mut points[180..] {
            point.pose.place.x += 0.02;
            let away = MaskVector::new(0.02, 0.0);
            point.surface = point.surface.map(|corner| corner.plus(away));
        }
        let old = MotionPath::new(points).unwrap();
        let mended = mend(&old, 6.0, span(0.0, 10.0), 0.0);
        assert!(miss(&mended, 5.9) < 1e-3 && miss(&mended, 6.0) < 1e-3);
        assert!(miss(&mended, 15.0) < 1e-3, "и за концом клипа тоже");
    }

    #[test]
    fn a_path_is_continued_past_both_its_ends() {
        let short = MotionPath::new(path().points()[60..90].to_vec()).unwrap();
        let later = mend(&short, 7.0, span(0.0, 10.0), 0.003);
        assert_eq!(later.points()[0].from, seconds(2.0));
        assert_eq!(later.points().len(), 240);
        let whole = mend(&later, 0.5, span(0.0, 10.0), 0.0);
        assert_eq!(whole.points().len(), 300);
        for at in [0.0, 1.9, 2.0, 2.95, 3.01, 9.9] {
            assert!(miss(&whole, at) < 1e-3, "{at}: {}", miss(&whole, at));
        }
    }

    #[test]
    fn a_search_that_stopped_early_leaves_the_rest_as_it_was() {
        let old = path();
        let stretch = old.stretch_at(seconds(4.5), span(0.0, 10.0), &[]);
        let (found, start) = found(span(4.2, 4.7), 4.5, 0.0);
        let patch = Patch {
            span: stretch.span,
            found: &found,
            start,
            outline: &OUTLINE,
            beginning: Beginning::Joined,
        };
        let mended = old.mended(patch, seconds(4.5)).unwrap();
        assert_eq!(mended.points().len(), old.points().len());
        assert_eq!(mended.trust_at(seconds(4.5)), Some(Trust::Sure));
        assert_eq!(mended.trust_at(seconds(4.9)), Some(Trust::Hidden));
    }

    #[test]
    fn an_old_path_on_another_thing_does_not_pull_the_new_one() {
        let mut points = path().points().to_vec();
        for point in &mut points[150..] {
            point.pose.place.x += 0.4;
            let away = MaskVector::new(0.4, 0.0);
            point.surface = point.surface.map(|corner| corner.plus(away));
        }
        let old = MotionPath::new(points).unwrap();
        let mended = mend(&old, 4.5, span(0.0, 10.0), 0.0);
        assert!(miss(&mended, 4.9) < 1e-3);
    }

    #[test]
    fn a_stretch_is_glided_across_or_declared_hidden() {
        let old = path();
        let bad = old.stretch_at(seconds(4.5), span(0.0, 10.0), &[]).span;
        let glided = old.glided(bad).unwrap();
        assert!(miss(&glided, 4.5) < 1e-2);
        assert_eq!(glided.trust_at(seconds(4.5)), Some(Trust::Sure));
        assert!(old.glided(span(0.0, 30.0)).is_none(), "опереться не на что");

        let hidden = old.hidden_in(span(6.0, 7.0)).unwrap();
        assert_eq!(hidden.trust_at(seconds(6.5)), Some(Trust::Hidden));
        assert_eq!(hidden.trust_at(seconds(7.0)), Some(Trust::Sure));
    }
}
