//! Ручки на верхних углах клипа: сколько он появляется и уходит.
//!
//! У звука это нарастание и затухание, у картинки — самое долгое движение края. Пустой край картинки
//! ручка наполняет движением Fade.

use super::TimelineAction;
use super::clips::ClipsContext;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::motion::Edge;
use crate::model::project::{Clip, ClipFades, MotionEdit};
use crate::model::time::Time;
use crate::widgets::deed::LeadsTo as _;
use egui::{CursorIcon, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType};

/// На более узком клипе ручки закрыли бы края и тело.
const MIN_CLIP_WIDTH: f32 = 48.0;
const RADIUS: f32 = 4.5;
const HIT_SIZE: f32 = 13.0;
/// Наименьший отступ от края: сам край остаётся за обрезкой.
const EDGE_INSET: f32 = 13.0;
/// Ручки стоят под строкой с названием.
const TOP_OFFSET: f32 = 23.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    In,
    Out,
}

/// С чего начался жест: от этого считается сдвиг, поэтому ручка не прыгает под указатель.
#[derive(Debug, Clone, Copy)]
struct Grab {
    fades: ClipFades,
    pressed_at: Time,
}

/// Сколько клип появляется и уходит.
fn lengths_of(clip: &Clip) -> ClipFades {
    if clip.motion_subject().is_none() {
        return clip.fades();
    }
    ClipFades::new(clip.edge_motion(Edge::In), clip.edge_motion(Edge::Out))
}

/// Правка, после которой край клипа занимает столько, сколько показала рука.
fn command_for(clip: &Clip, side: Side, lengths: ClipFades) -> EditorCommand {
    let id = clip.id();
    let subject = clip.motion_subject();
    if subject.is_none() {
        return EditorCommand::SetClipFades {
            clip: id,
            fades: lengths,
        };
    }
    let (edge, length) = match side {
        Side::In => (Edge::In, lengths.fade_in()),
        Side::Out => (Edge::Out, lengths.fade_out()),
    };
    EditorCommand::EditClipMotion {
        clip: id,
        edit: MotionEdit::Stretch { edge, length },
    }
}

/// Как называется то, что ручка тянет.
fn name_of(clip: &Clip, side: Side) -> String {
    let (edge, way) = match side {
        Side::In => (Edge::In, "in"),
        Side::Out => (Edge::Out, "out"),
    };
    let subject = clip.motion_subject();
    let motion = clip.motions().longest_at(edge);
    let own = subject.zip(motion);
    let own = own.map_or("Fade", |(subject, motion)| motion.kind().label(subject));
    format!("{own} {way}")
}

/// Показывает ручки у клипа под указателем и принимает их движение.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ClipsContext<'_>,
    clip: &Clip,
    chip: Rect,
    actions: &mut Vec<TimelineAction>,
) {
    let area = ctx.frame.clips();
    for side in [Side::In, Side::Out] {
        let id = Id::new(("timeline_fade", clip.id(), side));
        let grab = ui.data(|memory| memory.get_temp::<Grab>(id));
        let offered = chip.width() >= MIN_CLIP_WIDTH
            && ui.rect_contains_pointer(chip.intersect(area))
            && !ui.input(|input| input.pointer.any_down());
        // Нажатие начинается в следующем кадре: ручка должна дожить до него.
        let pressed = ui.ctx().is_being_dragged(id)
            || ui
                .input(|input| input.pointer.press_origin())
                .is_some_and(|origin| {
                    Rect::from_center_size(
                        handle_center(ctx, clip, chip, side),
                        Vec2::splat(HIT_SIZE),
                    )
                    .contains(origin)
                });
        if grab.is_some() || offered || pressed {
            show_handle(ui, ctx, clip, chip, (side, id, grab), actions);
        }
    }
}

fn handle_center(ctx: &ClipsContext<'_>, clip: &Clip, chip: Rect, side: Side) -> Pos2 {
    let ends = |at: i64| ctx.frame.screen_x(ctx.view, Time::from_ticks(at));
    let fades = lengths_of(clip);
    let x = match side {
        Side::In => {
            ends(clip.start().ticks() + fades.fade_in().ticks()).max(chip.left() + EDGE_INSET)
        }
        Side::Out => {
            ends(clip.end().ticks() - fades.fade_out().ticks()).min(chip.right() - EDGE_INSET)
        }
    };
    Pos2::new(x, (chip.top() + TOP_OFFSET).min(chip.center().y + RADIUS))
}

fn show_handle(
    ui: &mut Ui,
    ctx: &ClipsContext<'_>,
    clip: &Clip,
    chip: Rect,
    (side, id, grab): (Side, Id, Option<Grab>),
    actions: &mut Vec<TimelineAction>,
) {
    let center = handle_center(ctx, clip, chip, side);
    let hit = Rect::from_center_size(center, Vec2::splat(HIT_SIZE)).intersect(ctx.frame.clips());
    if !hit.is_positive() && grab.is_none() {
        return;
    }
    let response = ui.interact(hit, id, Sense::click_and_drag());
    let pointer = response
        .interact_pointer_pos()
        .map(|pointer| ctx.frame.time_at_screen_x(ctx.view, pointer.x));
    if response.drag_started()
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
    {
        let grab = Grab {
            fades: lengths_of(clip),
            pressed_at: ctx.frame.time_at_screen_x(ctx.view, origin.x),
        };
        ui.data_mut(|memory| memory.insert_temp(id, grab));
        actions.push(EditorAction::BeginGesture.into());
    }
    let grab = ui.data(|memory| memory.get_temp::<Grab>(id));
    if let (Some(grab), Some(pointer), true) = (grab, pointer, response.dragged()) {
        let fades = dragged_fades(ctx, clip, side, grab, pointer);
        if fades != lengths_of(clip) {
            let frame = if fades == grab.fades {
                // У подрезанного клипа хранится нарастание длиннее видимого. Вернувшаяся ручка
                // не должна его укоротить, поэтому правки просто нет.
                EditorAction::PreviewNothing
            } else {
                EditorAction::Preview(command_for(clip, side, fades))
            };
            actions.push(frame.into());
        }
    }
    if grab.is_some() && response.drag_stopped() {
        ui.data_mut(|memory| memory.remove::<Grab>(id));
        actions.push(EditorAction::CommitGesture.into());
    }
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let theme = &ctx.config.theme;
    let fill = if response.hovered() || response.dragged() {
        theme.accent
    } else {
        theme.text_primary
    };
    let painter = ui.painter().with_clip_rect(ctx.frame.clips());
    painter.circle(center, RADIUS, fill, Stroke::new(1.0, theme.window_bg));
    let label = name_of(clip, side);
    let length = match side {
        Side::In => lengths_of(clip).fade_in(),
        Side::Out => lengths_of(clip).fade_out(),
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    let response = response.leads_to(match clip.motion_subject() {
        Some(_) => &["motion.stretch"],
        None => &["clip.set_fades"],
    });
    response.on_hover_text(format!("{label}: {:.2} s", length.as_secs_f64()));
}

/// Нарастание тянется целыми кадрами и не заходит на соседнее.
fn dragged_fades(
    ctx: &ClipsContext<'_>,
    clip: &Clip,
    side: Side,
    grab: Grab,
    pointer: Time,
) -> ClipFades {
    let frame = ctx
        .document
        .settings()
        .frame_rate()
        .frame_duration()
        .ticks();
    let shift = pointer.ticks() - grab.pressed_at.ticks();
    let (before, other, inward) = match side {
        Side::In => (grab.fades.fade_in(), grab.fades.fade_out(), shift),
        Side::Out => (grab.fades.fade_out(), grab.fades.fade_in(), -shift),
    };
    let in_frames = |ticks: i64| (ticks as f64 / frame as f64).round() as i64;
    let longest = clip.duration().ticks() - other.ticks();
    let length = if in_frames(inward) == 0 {
        // Ручка на своём месте: длина прежняя, даже если она не кратна кадру.
        before
    } else {
        let frames = in_frames(before.ticks() + inward);
        Time::from_ticks((frames * frame).clamp(0, longest.max(0)))
    };
    match side {
        Side::In => ClipFades::new(length, other),
        Side::Out => ClipFades::new(other, length),
    }
}
