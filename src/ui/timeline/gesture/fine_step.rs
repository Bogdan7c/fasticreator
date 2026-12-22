//! Шаги точной подрезки мышью: начало жеста и движение до упора.

use super::{DragStep, EditModes, set_snap_guide};
use crate::editor::{EditorAction, EditorCommand};
use crate::model::ids::ClipId;
use crate::model::project::{ClipOpError, FineTrim, FineTrimKind, LinkPolicy, Project};
use crate::model::time::Time;
use crate::state::UiState;
use crate::state::drag::{DragKind, TimelineDrag};
use crate::state::timeline::SnapGuide;
use crate::timeline::snap::{home_is_closer, snap_time, targets};
use crate::timeline::view::TimelineView;

/// Начинает жест. Отказ — причина, по которой этот клип так править нельзя.
pub fn begin_fine_trim(
    state: &mut UiState,
    view: TimelineView,
    project: &Project,
    primary: ClipId,
    kind: FineTrimKind,
    pointer_time: Time,
    modes: EditModes,
) -> Result<(), ClipOpError> {
    let trim = project.plan_fine_trim(kind, LinkPolicy::of(modes.linked))?;
    super::select_with_links(state, project, primary, modes.linked);
    state.timeline.begin_drag(
        TimelineDrag::begin_fine_trim(pointer_time, primary, trim),
        view.pixels_per_second(),
    );
    Ok(())
}

pub(super) fn advance(
    state: &mut UiState,
    project: &Project,
    view: TimelineView,
    pointer_time: Time,
    modes: EditModes,
) -> DragStep {
    let playhead = state.player.playhead();
    let Some(drag) = state.timeline.drag() else {
        return DragStep::Idle;
    };
    let DragKind::Fine(trim) = drag.kind() else {
        return DragStep::Idle;
    };
    let trim = trim.clone();
    let room = match project.fine_trim_room(&trim) {
        Ok(room) => room,
        Err(error) => {
            if let Some(drag) = state.timeline.drag_mut() {
                drag.set_refusal(Some(error));
            }
            return DragStep::Blocked;
        }
    };
    // Запаса нет ни в одну сторону: без объяснения инструмент казался бы сломанным.
    if room.back == Time::ZERO && room.forward == Time::ZERO {
        if let Some(drag) = state.timeline.drag_mut() {
            drag.set_refusal(Some(ClipOpError::NoRoomToTrim));
        }
        return DragStep::Blocked;
    }
    let snapped = modes
        .snapping
        .then(|| {
            let shift = drag.shift(pointer_time);
            snapped_step(
                project,
                view,
                playhead,
                &trim,
                shift,
                modes.snap_threshold_px,
            )
        })
        .flatten();
    let (wanted, guide) = match snapped {
        Some((step, guide)) => (step, Some(guide)),
        None => (whole_frames(project, drag.shift(pointer_time)), None),
    };
    // Дальше упора рука едет одна: правка ждёт её на месте.
    let step = room.clamp(wanted);
    set_snap_guide(state, guide.filter(|_| step == wanted));
    let Some(drag) = state.timeline.drag_mut() else {
        return DragStep::Idle;
    };
    if let Err(error) = project.clone().fine_trim(&trim, step) {
        drag.set_refusal(Some(error));
        return DragStep::Blocked;
    }
    drag.set_refusal(None);
    let started = drag.is_placeable();
    drag.set_preview(step, 0, Vec::new(), None);
    // Мышь ещё не сдвинула правку или стоит на месте.
    if (step == Time::ZERO && !started) || !drag.should_send() {
        return DragStep::Idle;
    }
    drag.mark_sent();
    DragStep::Commands(vec![EditorAction::Preview(EditorCommand::FineTrim {
        trim,
        by: step,
    })])
}

/// Шаг, с которым ближайшая граница правки встанет ровно на цель прилипания.
fn snapped_step(
    project: &Project,
    view: TimelineView,
    playhead: Time,
    trim: &FineTrim,
    shift: Time,
    threshold_px: f32,
) -> Option<(Time, SnapGuide)> {
    let involved: Vec<ClipId> = trim.clips().collect();
    let targets = targets(project, playhead, &involved);
    moving_edges(project, trim.kind())
        .into_iter()
        .filter_map(|edge| {
            let snapped = snap_time(view, plus(edge, shift), &targets, threshold_px);
            let guide = snapped.target.map(|target| SnapGuide {
                at: target.at,
                kind: target.kind,
            })?;
            Some((minus(snapped.at, edge), guide))
        })
        .min_by_key(|(snapped, _)| snapped.ticks().abs_diff(shift.ticks()))
        .filter(|(snapped, _)| !home_is_closer(shift, *snapped))
}

/// Границы, которые едут по монтажу. При сдвиге материала их нет: клип стоит.
pub fn moving_edges(project: &Project, kind: FineTrimKind) -> Vec<Time> {
    match kind {
        FineTrimKind::Roll { right, .. } => project.clip(right).map(|clip| vec![clip.start()]),
        FineTrimKind::Slide { clip } => project
            .clip(clip)
            .map(|clip| vec![clip.start(), clip.end()]),
        FineTrimKind::Slip { .. } => None,
    }
    .unwrap_or_default()
}

/// Ближайшее целое число кадров: склейка остаётся на сетке.
fn whole_frames(project: &Project, shift: Time) -> Time {
    let frame = project.settings().frame_rate().frame_duration().ticks();
    let frames = (shift.ticks() as f64 / frame as f64).round() as i64;
    Time::from_ticks(frames.saturating_mul(frame))
}

fn plus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_add(right.ticks()))
}

fn minus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_sub(right.ticks()))
}
