//! Предметы, с которыми встречаются частицы: каждый обведён, и ни одна снежинка не останавливается о невидимое.
use super::{mask_figure::MaskFigure, particles_canvas::DASH, path_canvas::Stage};
use crate::{
    engine::visible_area,
    model::{
        mask::{MaskAnchor, MaskPlane, MaskVector},
        project::Clip,
    },
    state::{canvas::ProjectPoint, particle_desk::Silhouettes},
};
use egui::{Pos2, Shape, Stroke};

pub(super) fn show(stage: &Stage<'_>, silhouettes: &Silhouettes) {
    for line in &silhouettes.lines {
        let points: Vec<_> = line.iter().map(|place| on_screen(stage, *place)).collect();
        paint(stage, points);
    }
    for object in stage.document.forms_around(stage.clip) {
        if !object.timeline().contains(stage.at) {
            continue;
        }
        let has_form = object
            .form_masks()
            .masks()
            .iter()
            .any(|mask| mask.settings().enabled);
        if has_form {
            paint_shapes(stage, object);
        } else if !stage.document.needs_silhouette(object) {
            let area = visible_area(stage.document, object, stage.at);
            let corners = area.into_iter().flat_map(|area| area.corners());
            let corners = corners.map(|place| on_screen(stage, place));
            paint(stage, corners.collect());
        }
    }
}

/// Фигуры силуэта. Края вырезанного предмета уже посчитаны отдельно.
fn paint_shapes(stage: &Stage<'_>, object: &Clip) {
    let sights = stage.document.sights_of(object.id());
    let style = object.shown_style_at(stage.at, &sights);
    let shapes = object.form_masks().masks().iter();
    for mask in shapes.filter(|mask| mask.settings().enabled && mask.shape().has_place()) {
        let look = object.shown_mask_at(mask, stage.at, &sights);
        let viewport = match look.settings.anchor {
            MaskAnchor::Clip => stage.viewport.on_plane(object.laid_at(stage.at, &sights)),
            MaskAnchor::Frame => stage.viewport,
        };
        let figure = MaskFigure {
            look: &look,
            plane: MaskPlane::new(look.settings.anchor, &style),
            viewport,
            stage: stage.area,
        };
        paint(stage, figure.outline());
    }
}

fn on_screen(stage: &Stage<'_>, MaskVector { x, y }: MaskVector) -> Pos2 {
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Замкнутая пунктирная линия цвета акцента.
fn paint(stage: &Stage<'_>, mut points: Vec<Pos2>) {
    let Some(first) = points.first().copied() else {
        return;
    };
    points.push(first);
    let theme = &stage.config.theme;
    for (width, ink) in [(3.0, theme.overlay_bg), (1.5, theme.accent)] {
        let stroke = Stroke::new(width, ink);
        stage
            .painter
            .extend(Shape::dashed_line(&points, stroke, DASH, DASH));
    }
}
