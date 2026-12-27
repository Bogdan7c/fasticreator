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

/// Насколько бледнее обведено то, что пролетают насквозь.
const FAINT: f32 = 0.45;

/// Чем предмет приходится выделенному клипу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Meeting {
    /// О него стукнутся или на него сядут.
    Touches,
    /// Его пролетят насквозь.
    PassesThrough,
}

/// Обводит предметы, с которыми встречаются частицы.
pub(super) fn show(stage: &Stage<'_>, silhouettes: &Silhouettes) {
    let simulation = stage.clip.simulation();
    if simulation.is_some_and(|own| own.origin_at(Time::ZERO) == ParticleOrigin::Hits) {
        // Искры летят от ударов, а не от самого предмета: обводить его незачем.
        return;
    }
    for object in stage.document.forms_around(stage.clip) {
        if !object.timeline().contains(stage.at) {
            continue;
        }
        if is_cut_out(object) {
            for ring in rings_of(stage, silhouettes, object) {
                paint(stage, &ring, Meeting::Touches);
            }
        } else if !stage.document.needs_silhouette(object) {
            let corners = corners_of(stage, object).unwrap_or_default();
            paint(stage, &corners, Meeting::Touches);
        }
    }
}

/// Форма предмета — его маски, а не вся картинка.
pub(super) fn is_cut_out(object: &Clip) -> bool {
    let mut masks = object.form_masks().masks().iter();
    masks.any(|mask| mask.settings().enabled)
}

/// Края предмета, у которого форма из масок: вырезанный по картинке и обведённый фигурами. Пусто — маска ещё
/// считается.
pub(super) fn rings_of(
    stage: &Stage<'_>,
    silhouettes: &Silhouettes,
    object: &Clip,
) -> Vec<Vec<Pos2>> {
    let sights = stage
        .document
        .sights_of(object.id(), stage.document.knowledge());
    if object.is_drawn_in_parts() && object.fallen_rings_at(stage.at, &sights).is_some() {
        // Вырезанное на смятой ткани мнётся вместе с ней: известен только край самой ткани.
        return corners_of(stage, object).into_iter().collect();
    }
    let lines = silhouettes.lines.iter();
    let own = lines.filter(|(clip, _)| *clip == object.id());
    let own = own.map(|(_, line)| line.iter().map(|place| on_screen(stage, *place)).collect());
    let style = object.shown_style_at(stage.at, &sights);
    let shapes = object.form_masks().masks().iter();
    let shapes = shapes.filter(|mask| mask.settings().enabled && mask.shape().has_place());
    let shapes = shapes.map(|mask| {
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
        figure.outline()
    });
    let rings = own.chain(shapes);
    let Some(ride) = object.ride_of_fall(stage.at, &sights) else {
        return rings.collect();
    };
    // Упавший предмет унёс свою форму с собой.
    let carried = |point: Pos2| {
        let place = stage.viewport.viewport_to_project(point);
        on_screen(stage, ride.carried(MaskVector::new(place.x, place.y)))
    };
    rings
        .map(|ring| ring.into_iter().map(carried).collect())
        .collect()
}

/// Лежит ли точка внутри краёв. Кольцо в кольце — дырка.
pub(super) fn is_inside(rings: &[Vec<Pos2>], point: Pos2) -> bool {
    let crossings = rings.iter().flat_map(|ring| {
        let next = ring.iter().cycle().skip(1);
        ring.iter().zip(next).filter(|(from, to)| {
            let spans = (from.y > point.y) != (to.y > point.y);
            spans && point.x < from.x + (point.y - from.y) / (to.y - from.y) * (to.x - from.x)
        })
    });
    crossings.count() % 2 == 1
}

fn on_screen(stage: &Stage<'_>, MaskVector { x, y }: MaskVector) -> Pos2 {
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Замкнутая пунктирная линия вокруг предмета.
pub(super) fn paint(stage: &Stage<'_>, ring: &[Pos2], meeting: Meeting) {
    let theme = &stage.config.theme;
    let mut points = ring.to_vec();
    points.extend(ring.first());
    let (ink, shade) = match meeting {
        Meeting::Touches => (theme.accent, theme.overlay_bg),
        Meeting::PassesThrough => (
            theme.overlay_text.gamma_multiply(FAINT),
            theme.overlay_bg.gamma_multiply(FAINT),
        ),
    };
    for (width, ink) in [(3.0, shade), (1.5, ink)] {
        let stroke = Stroke::new(width, ink);
        let line = Shape::dashed_line(&points, stroke, DASH, DASH);
        stage.painter.extend(line);
    }
}

#[cfg(test)]
mod tests {
    use super::is_inside;
    use egui::{Pos2, Rect, Vec2};

    #[test]
    fn a_ring_inside_a_ring_is_a_hole() {
        let square = |side: f32| {
            let area = Rect::from_center_size(Pos2::ZERO, Vec2::splat(side));
            let corners = [area.left_top(), area.right_top(), area.right_bottom()];
            let mut ring = corners.to_vec();
            ring.push(area.left_bottom());
            ring
        };
        let letter = [square(100.0), square(40.0)];
        assert!(is_inside(&letter, Pos2::new(35.0, 3.0)));
        assert!(!is_inside(&letter, Pos2::new(3.0, 3.0)));
        assert!(!is_inside(&letter, Pos2::new(70.0, 3.0)));
        assert!(!is_inside(&[], Pos2::ZERO));
    }
}
