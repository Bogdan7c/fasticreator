//! Переходы на дорожке: полоска поверх склейки или на краю клипа. Её можно выделить, растянуть и
//! удалить.

use super::TimelineAction;
use super::clips::{CLIP_VERTICAL_INSET_PX, ClipsContext};
use crate::config::AppTheme;
use crate::editor::EditorAction;
use crate::editor::transition_edit::{longest_transition, remove_transition, resize_transition};
use crate::model::creative::{Joint, Transition};
use crate::model::project::{LinkPolicy, Project, Track};
use crate::model::time::Time;
use crate::state::UiState;
use crate::widgets::menu::menu_row;
use egui::{
    Color32, CursorIcon, Painter, PointerButton, Pos2, Rangef, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, WidgetInfo, WidgetType,
};

/// Уже этого полоску не видно и не поймать мышью.
const MIN_WIDTH: f32 = 10.0;
/// Полоска занимает нижнюю часть клипа, чтобы имя осталось видно.
const HEIGHT_SHARE: f32 = 0.55;
/// Зона у края, за которую тянут длительность; у узкой полоски — не больше трети её ширины,
/// чтобы середину ещё можно было выделить.
const EDGE: f32 = 9.0;

/// С чего начался жест за край: длина считается отсюда, и край не прыгает под указатель.
#[derive(Debug, Clone, Copy)]
struct EdgeGrab {
    length: Time,
    pressed_at: Time,
}

/// Рисует переходы дорожки и принимает их правку. Вызывается после клипов: полоска лежит сверху.
pub(super) fn show(
    ui: &mut Ui,
    ctx: ClipsContext<'_>,
    state: &mut UiState,
    track: &Track,
    row: Rect,
    actions: &mut Vec<TimelineAction>,
) {
    let area = ctx.frame.clips_at(row);
    if !area.is_positive() {
        return;
    }
    for transition in ctx.document.transitions() {
        let Some(span) = Span::of(track, transition.joint()) else {
            continue;
        };
        let Some(rect) = bar_rect(ctx, transition, span, row) else {
            continue;
        };
        show_bar(
            ui,
            ctx,
            state,
            (transition, span),
            rect.intersect(area),
            rect,
            actions,
        );
    }
}

/// Куда от своего места растёт переход.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Growth {
    /// В обе стороны от склейки: край проходит половину длины.
    BothWays,
    /// От начала клипа вправо.
    Right,
    /// От конца клипа влево.
    Left,
}

/// Момент, к которому переход привязан, и направление его роста.
#[derive(Debug, Clone, Copy)]
struct Span {
    place: Time,
    growth: Growth,
}

impl Span {
    /// `None` — переход стоит на другой дорожке.
    fn of(track: &Track, joint: Joint) -> Option<Self> {
        let (place, growth) = match joint {
            Joint::Cut { outgoing, .. } => (track.clip(outgoing)?.end(), Growth::BothWays),
            Joint::Entrance(clip) => (track.clip(clip)?.start(), Growth::Right),
            Joint::Exit(clip) => (track.clip(clip)?.end(), Growth::Left),
        };
        Some(Self { place, growth })
    }

    /// Начало и конец перехода длиной `duration`.
    fn ends(self, duration: Time) -> [Time; 2] {
        let (place, length) = (self.place.ticks(), duration.ticks());
        let (before, after) = match self.growth {
            Growth::BothWays => (length / 2, length / 2),
            Growth::Right => (0, length),
            Growth::Left => (length, 0),
        };
        [place - before, place + after].map(Time::from_ticks)
    }
}

fn bar_rect(ctx: ClipsContext<'_>, transition: &Transition, span: Span, row: Rect) -> Option<Rect> {
    let ends = span.ends(transition.duration());
    let [left, right] = ends.map(|at| ctx.frame.screen_x(ctx.view, at));
    let missing = (MIN_WIDTH - (right - left)).max(0.0);
    // Узкая полоска расширяется туда же, куда растёт: на краю клипа она не вылезает из него.
    let (left, right) = match span.growth {
        Growth::BothWays => (left - missing / 2.0, right + missing / 2.0),
        Growth::Right => (left, right + missing),
        Growth::Left => (left - missing, right),
    };
    let bottom = row.max.y - CLIP_VERTICAL_INSET_PX;
    let height = (row.height() - 2.0 * CLIP_VERTICAL_INSET_PX) * HEIGHT_SHARE;
    let rect = Rect::from_x_y_ranges(
        Rangef::new(left, right),
        Rangef::new(bottom - height, bottom),
    );
    rect.intersects(ctx.frame.clips_at(row)).then_some(rect)
}

fn show_bar(
    ui: &mut Ui,
    ctx: ClipsContext<'_>,
    state: &mut UiState,
    (transition, span): (&Transition, Span),
    visible: Rect,
    rect: Rect,
    actions: &mut Vec<TimelineAction>,
) {
    let response = ui.interact(
        visible,
        egui::Id::new(("timeline_transition", transition.id())),
        Sense::click_and_drag(),
    );
    let links = LinkPolicy::of(ctx.modes.linked);
    // Пара на картинке и звуке правится вместе, поэтому вместе и подсвечена.
    let selected = state.selection().transition().is_some_and(|chosen| {
        let pair = ctx.document.transition_with_partner(chosen, links);
        pair.iter().any(|item| item.id() == transition.id())
    });
    paint_bar(
        &ui.painter_at(visible),
        rect,
        span.growth,
        if selected || response.hovered() {
            ctx.config.theme.accent
        } else {
            ctx.config.theme.text_secondary
        },
        &ctx.config.theme,
    );
    let near_edge = |at: Pos2| {
        let (from_left, from_right) = (at.x - rect.left(), rect.right() - at.x);
        let distance = match span.growth {
            Growth::BothWays => from_left.min(from_right),
            // Другой край — это край самого клипа.
            Growth::Right => from_right,
            Growth::Left => from_left,
        };
        distance < EDGE.min(rect.width() / 3.0)
    };
    // Длину меняет только край: нажатие в середину полоски не должно её схлопывать.
    // Полоска меняется под указателем, поэтому захват решается один раз, в начале жеста.
    if response.drag_started()
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
        && near_edge(origin)
    {
        let grab = EdgeGrab {
            length: transition.duration(),
            pressed_at: ctx.frame.time_at_screen_x(ctx.view, origin.x),
        };
        ui.data_mut(|memory| memory.insert_temp(response.id, grab));
        actions.push(EditorAction::BeginGesture.into());
    }
    let grab = ui.data(|memory| memory.get_temp::<EdgeGrab>(response.id));
    if grab.is_some() || response.hover_pos().is_some_and(near_edge) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if response.clicked() || response.clicked_by(PointerButton::Secondary) {
        state.select_transition(transition.id());
    }
    if let Some(grab) = grab
        && response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let at = ctx.frame.time_at_screen_x(ctx.view, pointer.x);
        let duration = dragged_duration(ctx.document, transition, span, grab, at);
        let command = resize_transition(ctx.document, transition.id(), duration, links);
        actions.push(EditorAction::Preview(command).into());
    }
    if grab.is_some() && response.drag_stopped() {
        ui.data_mut(|memory| memory.remove::<EdgeGrab>(response.id));
        actions.push(EditorAction::CommitGesture.into());
    }
    let label = transition.kind().label();
    response.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Transition: {label}"))
    });
    response.context_menu(|menu| {
        if menu_row(menu, "Remove transition", ctx.config).clicked() {
            let command = remove_transition(ctx.document, transition.id(), links);
            actions.push(EditorAction::Command(command).into());
            menu.close();
        }
    });
    response.on_hover_text(format!(
        "{label}, {:.2} s. Drag to change the length.",
        transition.duration().as_secs_f64()
    ));
}

/// Длина под указателем: целое число кадров и не больше, чем помещается. На склейке край проходит
/// половину длины, поэтому она меняется по два кадра.
fn dragged_duration(
    document: &Project,
    transition: &Transition,
    span: Span,
    grab: EdgeGrab,
    at: Time,
) -> Time {
    let frame = document.settings().frame_rate().frame_duration().ticks();
    let longest = longest_transition(document, transition).ticks();
    let sides = match span.growth {
        Growth::BothWays => 2,
        Growth::Right | Growth::Left => 1,
    };
    let distance = |time: Time| (time.ticks() - span.place.ticks()).abs();
    let outward = distance(at) - distance(grab.pressed_at);
    let in_frames = |ticks: i64| (ticks as f64 / frame as f64).round() as i64;
    if in_frames(outward) == 0 {
        // Край на своём месте: длина прежняя, даже если она не кратна кадрам.
        return grab.length;
    }
    let side = in_frames(grab.length.ticks() / sides + outward).max(1);
    Time::from_ticks((side * sides * frame).min(longest))
}

/// Полоска с «бабочкой»: общепринятый знак перехода в монтажных программах. У перехода на краю
/// клипа одно крыло — со стороны картинки.
fn paint_bar(painter: &Painter, rect: Rect, growth: Growth, color: Color32, theme: &AppTheme) {
    painter.rect_filled(rect, 3.0, theme.transition_fill);
    let (center, half_height) = (rect.center(), rect.height() * 0.28);
    let half_width = (rect.width() * 0.4).min(half_height * 1.6);
    let wings: &[f32] = match growth {
        Growth::BothWays => &[-half_width, half_width],
        Growth::Right => &[half_width],
        Growth::Left => &[-half_width],
    };
    for &side in wings {
        painter.add(Shape::convex_polygon(
            vec![
                center,
                center + egui::vec2(side, -half_height),
                center + egui::vec2(side, half_height),
            ],
            color,
            Stroke::NONE,
        ));
    }
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0, color), StrokeKind::Inside);
}
