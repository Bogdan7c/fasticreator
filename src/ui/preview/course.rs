//! Линия и путь под рукой: взять их можно и мимо рамки — у прямой она без толщины.
use super::canvas::{HANDLE_SIZE, ViewportTransform, distance_to_side};
use crate::{
    model::{
        clip_style::ClipStyle,
        mask::MaskVector,
        project::{Clip, ClipSights, LaidArea},
        shape::{ShapeBuild, ShapeKnob},
        time::Time,
    },
    state::canvas::ProjectPoint,
};
use egui::Pos2;

/// За что берут клип мимо рамки: линия на экране, а у шарнира — его точка. У всего остального она пуста.
#[derive(Default)]
pub(super) struct Course {
    points: Vec<Pos2>,
    /// С какого расстояния рука ещё берёт линию, точек экрана.
    reach: f32,
}

impl Course {
    pub(super) fn of(
        clip: &Clip,
        at: Time,
        sights: &ClipSights,
        viewport: ViewportTransform,
    ) -> Self {
        let shown = clip.shown_style_at(at, sights);
        if clip.joint().is_some() {
            // У шарнира ни рамки, ни линии: берут его за саму точку.
            let MaskVector { x, y } = shown.middle();
            let point = viewport.project_to_viewport(ProjectPoint { x, y });
            return Self {
                points: vec![point; 2],
                reach: HANDLE_SIZE,
            };
        }
        let Some(shape) = clip.shape() else {
            return Self::default();
        };
        let shifts = clip.held_ends_at(at, sights).shifts;
        let points = shape.course_at(clip.local_time(at), &shifts);
        let points = points.into_iter().map(|place| {
            let MaskVector { x, y } = shown.on_frame(place);
            viewport.project_to_viewport(ProjectPoint { x, y })
        });
        let width = shape.value_at(ShapeKnob::OutlineWidth.id(), clip.local_time(at));
        let width = width.and_then(|width| width.number()).unwrap_or_default();
        let points_per_unit = viewport.frame().width() / viewport.frame_size().width() as f32;
        Self {
            points: points.collect(),
            // Тонкую линию иначе было бы не поймать.
            reach: (width * points_per_unit / 2.0).max(HANDLE_SIZE * 0.5),
        }
    }

    /// Нет ли у клипа линии: он не линия и не путь.
    pub(super) fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub(super) fn is_under(&self, pointer: Pos2) -> bool {
        let sides = self.points.windows(2);
        sides
            .map(|side| distance_to_side(pointer, side[0], side[1]))
            .any(|away| away <= self.reach)
    }
}

/// Насколько рамка пути стоит снаружи его точек, в точках экрана: иначе её углы легли бы на них.
const FRAME_OUTSET: f32 = 14.0;

/// Рамка, которую рисуют вокруг фигуры. У пути она чуть снаружи, у остальных — по самому краю.
pub(super) fn frame_around(
    clip: &Clip,
    area: LaidArea,
    shown: &ClipStyle,
    viewport: ViewportTransform,
) -> LaidArea {
    let is_path = clip
        .shape()
        .is_some_and(|shape| shape.kind().build() == ShapeBuild::Path);
    if !is_path {
        return area;
    }
    let points_per_unit = viewport.frame().width() / viewport.frame_size().width() as f32;
    let outset = |percent: f32| {
        FRAME_OUTSET * 2.0 / (points_per_unit * percent / 100.0).max(f32::MIN_POSITIVE)
    };
    LaidArea {
        size: area.size.plus(MaskVector::new(
            outset(shown.scale_x()),
            outset(shown.scale_y()),
        )),
        ..area
    }
}

/// Держат ли клип за концы, а не за рамку.
pub(super) fn is_line(clip: &Clip) -> bool {
    clip.shape()
        .is_some_and(|shape| shape.kind().build() == ShapeBuild::Line)
}
