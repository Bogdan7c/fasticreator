//! Направляющие в кадре: края, середины и равные промежутки, к которым липнет то, что ведут рукой.
//!
//! | Кто | За что отвечает |
//! | --- | --- |
//! | [`Guides`] | Всё, к чему можно прилипнуть: кадр и другие клипы |
//! | [`Snapped`] | Насколько сдвинуть руку и какие линии показать |
//!
//! Счёт идёт в точках проекта от середины кадра, по каждой оси отдельно и одинаково.
use super::canvas::ViewportTransform;
use crate::{
    config::AppConfig,
    engine::visible_area,
    model::{
        clip_style::ClipStyle,
        ids::ClipId,
        mask::MaskVector,
        project::{Clip, LaidArea, Project, TrackKind},
        settings::FrameSize,
        time::Time,
        tracking::projected,
    },
    state::{UiState, canvas::ProjectPoint},
    workspace::FrameSnapSettings,
};
use egui::{Painter, Pos2, Stroke, Ui, Vec2};
use projection::Projection;

/// Ближе этого, в точках проекта, линии считаются одной.
const SAME: f32 = 0.5;
/// Половина засечки на конце промежутка, точек экрана.
const TICK: f32 = 4.0;

const AXES: [usize; 2] = [0, 1];

/// Прямоугольник на кадре без наклона: у повёрнутого клипа — тот, в который он вписан.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bounds {
    /// По каждой оси: начало и конец.
    spans: [[f32; 2]; 2],
}

impl Bounds {
    fn around(points: impl IntoIterator<Item = MaskVector>) -> Option<Self> {
        let nothing = [f32::INFINITY, f32::NEG_INFINITY];
        let mut spans = [nothing; 2];
        for point in points {
            for (span, at) in spans.iter_mut().zip([point.x, point.y]) {
                *span = [span[0].min(at), span[1].max(at)];
            }
        }
        let is_sound = spans.iter().all(|[start, end]| start <= end);
        (is_sound && spans.iter().flatten().all(|at| at.is_finite())).then_some(Self { spans })
    }

    fn of_frame(frame: FrameSize) -> Self {
        let half = [frame.width() as f32 / 2.0, frame.height() as f32 / 2.0];
        Self {
            spans: half.map(|half| [-half, half]),
        }
    }

    fn shifted(self, by: MaskVector) -> Self {
        let [across, down] = self.spans;
        Self {
            spans: [across.map(|at| at + by.x), down.map(|at| at + by.y)],
        }
    }

    fn middle(&self, axis: usize) -> f32 {
        f32::midpoint(self.spans[axis][0], self.spans[axis][1])
    }

    fn length(&self, axis: usize) -> f32 {
        self.spans[axis][1] - self.spans[axis][0]
    }

    /// Перекрываются ли прямоугольники, если смотреть только вдоль `axis`.
    fn overlaps(&self, other: &Self, axis: usize) -> bool {
        let ([start, end], [other_start, other_end]) = (self.spans[axis], other.spans[axis]);
        start < other_end && other_start < end
    }
}

/// Прилипание, каким его просит рука: пока зажат Ctrl, оно работает наоборот.
pub(super) fn settings_in_hand(ui: &Ui, state: &UiState) -> FrameSnapSettings {
    if ui.input(|input| input.modifiers.command) {
        state.canvas.snap.reversed()
    } else {
        state.canvas.snap
    }
}

/// То же для того, что уже взяли рукой. Нажатие без движения ни к чему не липнет: щелчок только
/// выбирает, а не сдвигает.
pub(super) fn settings_for_grab(ui: &Ui, state: &UiState) -> FrameSnapSettings {
    let mut settings = settings_in_hand(ui, state);
    settings.on &= has_moved(ui);
    settings
}

/// Ушла ли рука с места нажатия. Дрожь на точку экрана — ещё не движение.
pub(super) fn has_moved(ui: &Ui) -> bool {
    const TREMBLE: f32 = 2.0;
    ui.input(|input| {
        let (origin, now) = (input.pointer.press_origin(), input.pointer.latest_pos());
        origin
            .zip(now)
            .is_none_or(|(origin, now)| origin.distance(now) > TREMBLE)
    })
}

/// Видимый прямоугольник клипа на кадре. `None` — видеть нечего.
fn bounds_of(document: &Project, clip: &Clip, at: Time) -> Option<Bounds> {
    let area = visible_area(document, clip, at)?;
    let sights = document.sights_of(clip.id());
    let shown = clip.shown_style_at(at, &sights);
    let laid = clip.laid_at(at, &sights);
    let corners = corners_of(area).map(|corner| shown.on_frame(corner));
    // Угол за горизонтом поверхности ни на одну сторону кадра не ложится.
    let corners = corners.into_iter().filter_map(|it| projected(&laid, it));
    Bounds::around(corners)
}

/// Углы по часовой стрелке от левого верхнего.
pub(super) fn corners_of(area: LaidArea) -> [MaskVector; 4] {
    let half = area.size.times(0.5);
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
        let away = MaskVector::new(half.x * x, half.y * y);
        area.center.plus(away)
    })
}

/// Что показать, пока рука прилипла.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum GuideLine {
    /// Общий край или общая середина.
    Along { from: MaskVector, to: MaskVector },
    /// Один из равных промежутков.
    Gap { from: MaskVector, to: MaskVector },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Snapped {
    /// Насколько подвинуть то, что ведут.
    pub(super) by: MaskVector,
    pub(super) lines: Vec<GuideLine>,
}

/// Всё, к чему можно прилипнуть.
#[derive(Debug, Clone)]
pub(super) struct Guides {
    frame: Bounds,
    others: Vec<Bounds>,
    /// С какого расстояния липнет, в точках проекта.
    reach: f32,
    finds_gaps: bool,
}

/// Одно место, где можно встать по одной оси.
struct Stop {
    by: f32,
    /// Какой промежуток повторяют; у общего края его нет.
    gaps: Vec<[f32; 2]>,
}

impl Guides {
    /// Направляющие для клипа `moved` или для новой фигуры, если его нет. `None` — прилипание
    /// выключено.
    pub(super) fn collect(
        document: &Project,
        moved: Option<ClipId>,
        at: Time,
        viewport: ViewportTransform,
        settings: FrameSnapSettings,
    ) -> Option<Self> {
        if !settings.on {
            return None;
        }
        let tracks = document.tracks().iter();
        let seen = tracks.filter(|track| track.visible() && track.kind() != TrackKind::Audio);
        let clips = seen.flat_map(|track| track.clips()).filter(|clip| {
            let is_other = Some(clip.id()) != moved;
            is_other && clip.enabled() && !clip.is_adjustment() && clip.timeline().contains(at)
        });
        let frame = viewport.frame_size();
        Some(Self {
            frame: Bounds::of_frame(frame),
            others: clips
                .filter_map(|clip| bounds_of(document, clip, at))
                .collect(),
            reach: settings.reach() * frame.width() as f32 / viewport.frame().width(),
            finds_gaps: settings.gaps,
        })
    }

    /// Куда встанет прямоугольник, который ведут целиком.
    fn moved(&self, own: Bounds) -> Snapped {
        self.snap(own, |axis| {
            let [start, end] = own.spans[axis];
            let middle = own.middle(axis);
            let mut stops = Vec::new();
            for other in self.marks() {
                let edges = other.spans[axis];
                for edge in edges {
                    stops.extend([start, end].map(|at| Stop::plain(edge - at)));
                }
                stops.push(Stop::plain(other.middle(axis) - middle));
            }
            if self.finds_gaps {
                stops.extend(self.equal_gaps(own, axis));
            }
            stops
        })
    }

    /// Подвигает клип, который ведут к месту из `wanted`, и отдаёт линии, которые надо показать.
    pub(super) fn place_clip(
        &self,
        document: &Project,
        clip: &Clip,
        at: Time,
        wanted: &mut ClipStyle,
    ) -> Vec<GuideLine> {
        let sights = document.sights_of(clip.id());
        // На поверхности предмета «ровно по кадру» уже ничего не значит.
        if clip.laid_at(at, &sights) != Projection::STILL {
            return Vec::new();
        }
        let Some(own) = bounds_of(document, clip, at) else {
            return Vec::new();
        };
        // Рамку мерили у клипа, каким он стоит сейчас, а рука просит новое место.
        let now = clip.shown_style_at(at, &sights).middle();
        let snapped = self.moved(own.shifted(wanted.middle().minus(now)));
        wanted.pos_x += snapped.by.x;
        wanted.pos_y += snapped.by.y;
        snapped.lines
    }

    /// Куда встанет точка, которую тянут: угол или сторона. По осям, которых рука не меняет, она
    /// ни к чему не липнет.
    pub(super) fn point(&self, at: MaskVector, follows: [bool; 2]) -> Snapped {
        let own = Bounds {
            spans: [[at.x; 2], [at.y; 2]],
        };
        self.snap(own, |axis| {
            if !follows[axis] {
                return Vec::new();
            }
            let place = own.middle(axis);
            let marks = self.marks().flat_map(|other| {
                let [start, end] = other.spans[axis];
                [start, other.middle(axis), end]
            });
            marks.map(|mark| Stop::plain(mark - place)).collect()
        })
    }

    fn marks(&self) -> impl Iterator<Item = &Bounds> {
        [&self.frame].into_iter().chain(&self.others)
    }

    fn snap(&self, own: Bounds, stops: impl Fn(usize) -> Vec<Stop>) -> Snapped {
        let chosen = AXES.map(|axis| {
            let near = stops(axis).into_iter();
            let near = near.filter(|stop| stop.by.abs() <= self.reach);
            // Общий край понятнее равного промежутка: при равном расстоянии побеждает он.
            near.min_by(|one, two| {
                let rank = |stop: &Stop| (stop.by.abs(), !stop.gaps.is_empty());
                rank(one)
                    .partial_cmp(&rank(two))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });
        let by = |axis: usize| chosen[axis].as_ref().map_or(0.0, |stop| stop.by);
        let by = MaskVector::new(by(0), by(1));
        let landed = own.shifted(by);
        let mut lines = Vec::new();
        for (axis, stop) in AXES.into_iter().zip(&chosen) {
            let Some(stop) = stop else { continue };
            if stop.gaps.is_empty() {
                lines.extend(self.shared_lines(landed, axis));
            } else {
                let middle = landed.middle(1 - axis);
                let place = |along| on_axis(axis, along, middle);
                lines.extend(stop.gaps.iter().map(|[from, to]| GuideLine::Gap {
                    from: place(*from),
                    to: place(*to),
                }));
            }
        }
        Snapped { by, lines }
    }

    /// Линии через всё, что стоит с `own` на одной черте.
    fn shared_lines(&self, own: Bounds, axis: usize) -> Vec<GuideLine> {
        let across = 1 - axis;
        let mut found: Vec<(f32, [f32; 2])> = Vec::new();
        let places = [own.spans[axis][0], own.middle(axis), own.spans[axis][1]];
        for other in self.marks() {
            let [start, end] = other.spans[axis];
            for mark in [start, other.middle(axis), end] {
                if !places.iter().any(|place| (place - mark).abs() < SAME) {
                    continue;
                }
                let (one, two) = (own.spans[across], other.spans[across]);
                let span = [one[0].min(two[0]), one[1].max(two[1])];
                match found.iter_mut().find(|(at, _)| (at - mark).abs() < SAME) {
                    Some((_, known)) => {
                        *known = [known[0].min(span[0]), known[1].max(span[1])];
                    }
                    None => found.push((mark, span)),
                }
            }
        }
        let line = |(at, [from, to]): (f32, [f32; 2])| GuideLine::Along {
            from: on_axis(axis, at, from),
            to: on_axis(axis, at, to),
        };
        found.into_iter().map(line).collect()
    }

    /// Места, где промежутки между тремя клипами в ряд становятся равными.
    fn equal_gaps(&self, own: Bounds, axis: usize) -> Vec<Stop> {
        let row: Vec<_> = self
            .others
            .iter()
            .filter(|other| other.overlaps(&own, 1 - axis))
            .map(|other| other.spans[axis])
            .collect();
        let ([start, _], length) = (own.spans[axis], own.length(axis));
        let mut stops = Vec::new();
        for first in &row {
            for second in &row {
                let gap = second[0] - first[1];
                if gap <= 0.0 {
                    continue;
                }
                let between = [first[1], second[0]];
                if gap > length {
                    let place = first[1] + (gap - length) / 2.0;
                    stops.push(Stop {
                        by: place - start,
                        gaps: vec![[first[1], place], [place + length, second[0]]],
                    });
                }
                let after = second[1] + gap;
                stops.push(Stop {
                    by: after - start,
                    gaps: vec![between, [second[1], after]],
                });
                let before = first[0] - gap - length;
                stops.push(Stop {
                    by: before - start,
                    gaps: vec![[before + length, first[0]], between],
                });
            }
        }
        stops
    }
}

impl Stop {
    const fn plain(by: f32) -> Self {
        Self {
            by,
            gaps: Vec::new(),
        }
    }
}

fn on_axis(axis: usize, along: f32, across: f32) -> MaskVector {
    if axis == 0 {
        MaskVector::new(along, across)
    } else {
        MaskVector::new(across, along)
    }
}

pub(super) fn paint(
    painter: &Painter,
    viewport: ViewportTransform,
    lines: &[GuideLine],
    config: &AppConfig,
) {
    let theme = &config.theme;
    let screen = |place: MaskVector| -> Pos2 {
        viewport.project_to_viewport(ProjectPoint {
            x: place.x,
            y: place.y,
        })
    };
    // Тёмная подложка: линия видна и на белой картинке.
    let layers = [(3.0, theme.overlay_bg), (1.0, theme.accent)];
    for (width, color) in layers {
        let stroke = Stroke::new(width, color);
        for line in lines {
            match line {
                GuideLine::Along { from, to } => {
                    painter.line_segment([screen(*from), screen(*to)], stroke);
                }
                GuideLine::Gap { from, to } => {
                    let (from, to) = (screen(*from), screen(*to));
                    painter.line_segment([from, to], stroke);
                    let tick = if (to - from).x.abs() > (to - from).y.abs() {
                        Vec2::new(0.0, TICK)
                    } else {
                        Vec2::new(TICK, 0.0)
                    };
                    for end in [from, to] {
                        painter.line_segment([end - tick, end + tick], stroke);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "guides_tests.rs"]
mod tests;
