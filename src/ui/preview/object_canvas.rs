//! Предмет под рукой: подсветка, выбор прокруткой, щелчок и рамка.
use super::{hint, track_canvas::Brush};
use crate::{
    model::mask::ClueSide,
    state::{
        object_search::{FoundObject, ObjectSearch, Pointing},
        surface_search::SurfacePhase,
        track_tool::NetworkView,
    },
};
use egui::{
    CursorIcon, Event, InputState, Mesh, Modifiers, MouseWheelUnit, Pos2, Rect, Response, Ui,
};

/// Плотность подсветки: предмет под ней должен быть виден.
const GLOW: f32 = 0.30;
/// Столько точек прокрутки меняют размер предмета на один шаг.
const SCROLL_STEP: f32 = 40.0;
/// Рамка меньше этой — дрогнувший щелчок.
const SMALLEST_BOX: f32 = 8.0;

const PICK_HINT: &str = "Click an object to cut it out, or drag a box around it";
const RESIZE_HINT: &str = "scroll for a part or the whole";
const REFINE_HINT: &str = "Shift-click adds, Alt-click removes";
const NO_NETWORK: &str = "Download the object network in the inspector first";
const FAILED: &str = "This frame cannot be studied";

/// Новый предмет: подсвечивается всё, над чем проходит рука.
pub(super) fn point_out(
    ui: &Ui,
    response: &Response,
    brush: &Brush<'_>,
    stage: Rect,
    search: &mut ObjectSearch,
    network: &NetworkView,
) {
    if *network != NetworkView::Settled {
        hint::paint(&brush.painter, stage, NO_NETWORK, brush.config);
        return;
    }
    ui.set_cursor_icon(CursorIcon::Crosshair);
    let hand = |at: Pos2| Pointing {
        at: brush.in_project(at),
        side: ClueSide::Object,
    };
    let is_pressed = ui.input(|input| input.pointer.primary_pressed());
    // Нажать и отпустить могли между двумя кадрами окна.
    if (response.is_pointer_button_down_on() || response.clicked())
        && is_pressed
        && let Some(pointer) = response.interact_pointer_pos()
    {
        search.corner = Some(brush.in_project(pointer));
    }
    let Some(corner) = search.corner else {
        follow_hand(response, search, hand);
        choose_size(ui, response, search);
        paint_found(brush, search);
        hint::paint(&brush.painter, stage, &hint_for(search), brush.config);
        return;
    };
    let Some(pointer) = response.interact_pointer_pos() else {
        // Кнопку отпустили за окном: рамку начинают заново.
        search.corner = None;
        return;
    };
    let drawn = Rect::from_two_pos(brush.on_screen(corner), pointer);
    let is_box = drawn.width() >= SMALLEST_BOX && drawn.height() >= SMALLEST_BOX;
    if ui.input(|input| input.pointer.primary_down()) {
        if is_box {
            brush.frame(drawn);
        } else {
            paint_found(brush, search);
        }
        return;
    }
    search.corner = None;
    if is_box {
        search.pick_box(brush.in_project(drawn.min), brush.in_project(drawn.max));
    } else {
        search.pick(Pointing {
            at: corner,
            side: ClueSide::Object,
        });
    }
}

/// Предмет уже вырезан: `Shift` и `Alt` показывают, что добавить и что убрать.
pub(super) fn refine(
    ui: &Ui,
    response: &Response,
    brush: &Brush<'_>,
    stage: Rect,
    search: &mut ObjectSearch,
) {
    let modifiers = ui.input(hand_modifiers);
    let side = match (modifiers.shift, modifiers.alt) {
        (true, false) => ClueSide::Object,
        (false, true) => ClueSide::Extra,
        _ => {
            search.leave();
            hint::paint(&brush.painter, stage, REFINE_HINT, brush.config);
            return;
        }
    };
    ui.set_cursor_icon(CursorIcon::Crosshair);
    let hand = |at: Pos2| Pointing {
        at: brush.in_project(at),
        side,
    };
    follow_hand(response, search, hand);
    if response.clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        search.pick(hand(pointer));
    }
    paint_found(brush, search);
    hint::paint(&brush.painter, stage, REFINE_HINT, brush.config);
}

/// Клавиши, с которыми щёлкнули. У самого щелчка они точнее, чем у кадра окна: к его концу клавишу могли отпустить.
pub(super) fn hand_modifiers(input: &InputState) -> Modifiers {
    let clicks = input.events.iter().rev();
    let mut clicks = clicks.filter_map(|event| match event {
        Event::PointerButton { modifiers, .. } => Some(*modifiers),
        _ => None,
    });
    clicks.next().unwrap_or(input.modifiers)
}

fn follow_hand(response: &Response, search: &mut ObjectSearch, hand: impl Fn(Pos2) -> Pointing) {
    match response.hover_pos() {
        Some(pointer) => search.hover(hand(pointer)),
        None => search.leave(),
    }
}

fn choose_size(ui: &Ui, response: &Response, search: &mut ObjectSearch) {
    if !response.hovered() {
        return;
    }
    let scrolled = ui.input(|input| {
        let notches = input.events.iter().filter_map(|event| match event {
            Event::MouseWheel { unit, delta, .. } => Some(match unit {
                MouseWheelUnit::Point => delta.y / SCROLL_STEP,
                MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
            }),
            _ => None,
        });
        notches.sum::<f32>()
    });
    if scrolled != 0.0 {
        // Тачпад шлёт мелкие доли, колесо — целые щелчки: шаг один и там и там.
        search.resize(if scrolled > 0.0 { 1 } else { -1 });
    }
}

fn paint_found(brush: &Brush<'_>, search: &ObjectSearch) {
    if let Some(object) = search.current() {
        paint_object(brush, object);
    }
}

pub(super) fn paint_object(brush: &Brush<'_>, object: &FoundObject) {
    let FoundObject {
        outline, filling, ..
    } = object;
    let color = brush.config.theme.accent.gamma_multiply(GLOW);
    let mut mesh = Mesh::default();
    for corners in filling {
        let first = mesh.vertices.len() as u32;
        for corner in corners {
            mesh.colored_vertex(brush.on_screen(*corner), color);
        }
        mesh.add_triangle(first, first + 1, first + 2);
        mesh.add_triangle(first, first + 2, first + 3);
    }
    brush.painter.add(mesh);
    for points in outline {
        let mut path: Vec<Pos2> = points.iter().map(|at| brush.on_screen(*at)).collect();
        path.extend(path.first().copied());
        brush.contour(path);
    }
}

fn hint_for(search: &ObjectSearch) -> String {
    match search.phase {
        SurfacePhase::Failed => FAILED.to_owned(),
        SurfacePhase::Looking { share } => {
            format!("Studying the frame… {:.0}%", share * 100.0)
        }
        SurfacePhase::Ready if search.can_resize() => format!("{PICK_HINT} · {RESIZE_HINT}"),
        SurfacePhase::Off | SurfacePhase::Ready => PICK_HINT.to_owned(),
    }
}
