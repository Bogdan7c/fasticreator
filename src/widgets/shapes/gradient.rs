//! Градиент: полоса цветов и ручки под ней. Цвет выбранной ручки меняют рядом.
use super::{Gesture, HANDLE_RADIUS, ShapeEdit, gesture, hold, paint_handle, sense};
use crate::{
    config::AppConfig,
    theme::shape::SMALL_RADIUS,
    widgets::{chrome::report_button_accessibility, control::Availability},
};
use effect_catalog::{Gradient, GradientStop};
use egui::{Color32, Id, Mesh, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, Vec2};

const BAR_HEIGHT: f32 = 24.0;
/// Место под ручками.
const TRACK_HEIGHT: f32 = 16.0;
const MARGIN: f32 = 8.0;
/// Кусочков в полосе между краями; на границе двух цветов стоит свой край.
const PIECES: usize = 64;
const CHECK: f32 = 6.0;
const HINT: &str = "Click to add a color, right-click a handle to remove it";

/// Номер выбранного цвета: его правит кнопка рядом с названием.
pub fn selected_stop(ui: &Ui, id: Id, gradient: &Gradient) -> usize {
    let kept = ui.data(|kept| kept.get_temp::<usize>(id)).unwrap_or(0);
    kept.min(gradient.stops().len() - 1)
}

/// `selection` — где помнить номер выбранного цвета.
pub fn gradient_stops(
    ui: &mut Ui,
    label: &str,
    selection: Id,
    gradient: &Gradient,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<Gradient> {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), BAR_HEIGHT + TRACK_HEIGHT);
    let (place, response) = ui.allocate_exact_size(size, sense(availability));
    report_button_accessibility(&response, availability, label);
    let bar = Rect::from_min_size(place.min, Vec2::new(place.width(), BAR_HEIGHT))
        .shrink2(Vec2::new(MARGIN, 0.0));
    let track = bar.bottom() + TRACK_HEIGHT / 2.0;
    let shown = |at: f32| Pos2::new(bar.left() + bar.width() * at, track);
    let share = |x: f32| ((x - bar.left()) / bar.width()).clamp(0.0, 1.0);
    let handles: Vec<Pos2> = gradient.stops().iter().map(|stop| shown(stop.at)).collect();

    // По полосе щёлкают как по дорожке ручек: важно только место слева направо.
    let gesture = gesture(ui, &response, &handles);
    let mut selected = selected_stop(ui, selection, gradient);
    let changed = match gesture {
        Some(Gesture::Move { index, to }) => moved(gradient, index, share(to.x)),
        Some(Gesture::Add(at)) => added(gradient, share(at.x)).map(|(gradient, index)| {
            hold(ui, &response, index);
            selected = index;
            gradient
        }),
        Some(Gesture::Remove(index)) => removed(gradient, index),
        Some(Gesture::Take(index)) => {
            selected = index;
            None
        }
        None => None,
    };
    ui.data_mut(|kept| kept.insert_temp(selection, selected));

    let painter = ui.painter_at(place);
    let is_see_through = gradient.stops().iter().any(|stop| stop.color[3] < 1.0);
    if is_see_through {
        paint_checks(&painter, bar, [theme.lane_bg, theme.surface_hover]);
    }
    painter.add(Shape::mesh(colours(gradient, bar)));
    let edge = Stroke::new(1.0, theme.field_border);
    painter.rect_stroke(bar, SMALL_RADIUS, edge, StrokeKind::Inside);
    for (index, handle) in handles.into_iter().enumerate() {
        paint_handle(&painter, handle, response.hover_pos(), theme);
        if index == selected {
            let ring = Stroke::new(1.5, theme.accent);
            painter.circle_stroke(handle, HANDLE_RADIUS + 2.0, ring);
        }
    }
    ShapeEdit {
        changed,
        response: response.on_hover_text(HINT),
    }
}

/// Полоса цветов: свой край есть у каждой ручки, поэтому резкие границы остаются резкими.
fn colours(gradient: &Gradient, bar: Rect) -> Mesh {
    let even = (0..=PIECES).map(|step| step as f32 / PIECES as f32);
    let even = even.map(|at| (at, gradient.color_at(at)));
    let own = gradient.stops().iter().map(|stop| (stop.at, stop.color));
    let mut edges: Vec<_> = even.chain(own).collect();
    // Порядок ручек на одном месте сохраняется.
    edges.sort_by(|(left, _), (right, _)| left.total_cmp(right));
    let mut mesh = Mesh::default();
    for (at, color) in edges {
        let x = bar.left() + bar.width() * at;
        let [red, green, blue, alpha] = color.map(|part| (part.clamp(0.0, 1.0) * 255.0) as u8);
        let color = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
        let next = mesh.vertices.len() as u32;
        mesh.colored_vertex(Pos2::new(x, bar.top()), color);
        mesh.colored_vertex(Pos2::new(x, bar.bottom()), color);
        if let Some(previous) = next.checked_sub(2) {
            mesh.add_triangle(previous, previous + 1, next);
            mesh.add_triangle(next, previous + 1, next + 1);
        }
    }
    mesh
}

/// Клетки под прозрачными цветами.
fn paint_checks(painter: &egui::Painter, bar: Rect, [dark, bright]: [Color32; 2]) {
    painter.rect_filled(bar, 0.0, dark);
    let columns = (bar.width() / CHECK).ceil() as usize;
    let rows = (bar.height() / CHECK).ceil() as usize;
    for cell in
        (0..rows * columns).filter(|cell| (cell / columns + cell % columns).is_multiple_of(2))
    {
        let corner = Vec2::new((cell % columns) as f32, (cell / columns) as f32) * CHECK;
        let square = Rect::from_min_size(bar.min + corner, Vec2::splat(CHECK));
        painter.rect_filled(square.intersect(bar), 0.0, bright);
    }
}

/// Соседей цвет не обгоняет, но встать на одно место с ними может: так получают резкую границу.
fn moved(gradient: &Gradient, index: usize, at: f32) -> Option<Gradient> {
    let mut stops = gradient.stops().to_vec();
    let left = index.checked_sub(1).map_or(0.0, |left| stops[left].at);
    let right = stops.get(index + 1).map_or(1.0, |right| right.at);
    stops.get_mut(index)?.at = at.clamp(left, right);
    Gradient::new(stops).filter(|next| next != gradient)
}

/// Новый цвет сначала такой же, как полоса под ним: картинка от щелчка не прыгает.
fn added(gradient: &Gradient, at: f32) -> Option<(Gradient, usize)> {
    let mut stops = gradient.stops().to_vec();
    let index = stops.partition_point(|stop| stop.at <= at);
    let color = gradient.color_at(at);
    stops.insert(index, GradientStop { at, color });
    Some((Gradient::new(stops)?, index))
}

fn removed(gradient: &Gradient, index: usize) -> Option<Gradient> {
    let mut stops = gradient.stops().to_vec();
    if index < stops.len() {
        stops.remove(index);
    }
    Gradient::new(stops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(places: &[f32]) -> Gradient {
        let stops = places.iter().map(|&at| GradientStop {
            at,
            color: [at, at, at, 1.0],
        });
        Gradient::new(stops.collect()).unwrap()
    }

    #[test]
    fn a_new_colour_does_not_change_the_picture() {
        let line = gradient(&[0.0, 1.0]);
        let (split, index) = added(&line, 0.4).unwrap();
        assert_eq!(index, 1);
        for step in 0..=10 {
            let at = step as f32 / 10.0;
            let (before, after) = (line.color_at(at), split.color_at(at));
            assert!((before[0] - after[0]).abs() < 1e-6, "{at}");
        }
        assert_eq!(removed(&split, 1), Some(line.clone()));
        assert_eq!(removed(&line, 0), None, "двух цветов меньше не бывает");
    }

    #[test]
    fn a_colour_meets_its_neighbour_but_does_not_pass_it() {
        let three = gradient(&[0.0, 0.4, 0.6]);
        let met = moved(&three, 1, 0.9).unwrap();
        assert_eq!((met.stops()[1].at, met.stops()[2].at), (0.6, 0.6));
        assert_eq!(moved(&three, 1, 0.4), None);
        let full = gradient(&[0.0; Gradient::MOST_STOPS]);
        assert_eq!(added(&full, 0.5), None);
    }
}
