//! Предметы, с которыми встречаются частицы: каждый обведён, и ни одна снежинка не останавливается о невидимое.
use super::{
    mask_figure::MaskFigure, particles_canvas::DASH, path_canvas::Stage, physics_canvas::corners_of,
};
use crate::{
    model::{
        mask::{MaskAnchor, MaskPlane, MaskVector},
        project::Clip,
        simulation::ParticleOrigin,
        time::Time,
    },
    state::{canvas::ProjectPoint, particle_desk::Silhouettes},
};
use egui::{Pos2, Shape, Stroke};

pub(super) fn show(stage: &Stage<'_>, silhouettes: &Silhouettes) {
    for line in &silhouettes.lines {
        let points: Vec<_> = line.iter().map(|place| on_screen(stage, *place)).collect();
        paint(stage, points);
    }
    let simulation = stage.clip.simulation();
    if simulation.is_some_and(|own| own.origin_at(Time::ZERO) == ParticleOrigin::Hits) {
        // Искры летят от ударов, а не от самого предмета: обводить его незачем.
        return;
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
            paint(stage, corners_of(stage, object).unwrap_or_default());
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
