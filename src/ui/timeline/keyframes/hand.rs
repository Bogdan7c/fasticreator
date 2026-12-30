//! Рука на ключах: выбор одного или нескольких и перенос. В рядах и на графике она одна.
use super::LaneContext;
use crate::widgets::hand::hand_modifiers;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        keyframe::{KeyframeParameter, TimeShift},
        time::Time,
    },
    state::{
        UiState,
        key_desk::{KeyframeDrag, KeyframeSelection},
    },
    ui::{
        key_menu::{KeyMenu, MenuButton},
        timeline::TimelineAction,
    },
};
use egui::{Response, Ui};

/// Выбор ключа щелчком. С Shift или Ctrl ключ добавляется к выбранным. Правая кнопка тоже выбирает:
/// меню относится к ключу под ней, а если он уже среди выбранных — ко всем.
pub(super) fn pick(ui: &Ui, response: &Response, key: KeyframeSelection, state: &mut UiState) {
    if response.clicked() {
        let modifiers = ui.input(hand_modifiers);
        let adds = modifiers.shift || modifiers.command;
        if adds {
            state.toggle_key(key);
        } else {
            state.choose_keys(vec![key]);
        }
    } else if response.secondary_clicked() {
        if state.timeline.keys.is_selected(key) {
            state.return_to_keys();
        } else {
            state.choose_keys(vec![key]);
        }
    }
}

/// Берёт ключ, если его потянули, и отдаёт перенос, если `key` — тот самый ключ под рукой.
/// Отпущенный ключ завершает жест.
pub(super) fn take(
    ui: &Ui,
    response: &Response,
    key: KeyframeSelection,
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) -> Option<KeyframeDrag> {
    if response.drag_started()
        && let Some(origin) = ui.input(|input| input.pointer.press_origin())
        && state.take_key(key, context.frame.time_at_screen_x(context.view, origin.x))
    {
        let desk = &mut state.timeline.keys;
        let known = desk
            .selected()
            .iter()
            .filter(|one| one.parameter == key.parameter);
        let values = known.filter_map(|one| {
            let track = context.clip.keyframe_track(one.parameter)?;
            Some((one.at, track.key_at(one.at)?.value?))
        });
        let values = values.collect();
        desk.remember_values(values);
        actions.push(EditorAction::BeginGesture.into());
    }
    let desk = &mut state.timeline.keys;
    let drag = desk.drag().filter(|drag| drag.holds(key)).cloned()?;
    if response.drag_stopped() {
        desk.end_drag();
        actions.push(EditorAction::CommitGesture.into());
        return None;
    }
    Some(drag)
}

/// Ведёт ключи вслед за рукой по времени.
pub(super) fn lead(
    drag: &KeyframeDrag,
    response: &Response,
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    if let Some(pointer) = response.interact_pointer_pos() {
        let pointer = context.frame.time_at_screen_x(context.view, pointer.x);
        let shift = shift_to(context, drag, pointer);
        carry(drag, shift, 0.0, state, actions, context);
    }
}

/// Ставит ключи сдвинутыми на `shift` и поднятыми на `raise`. Место занято другим ключом — эти
/// подождут рядом, пока рука не пройдёт дальше.
pub(super) fn carry(
    drag: &KeyframeDrag,
    shift: TimeShift,
    raise: f32,
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let shift = if is_blocked(drag, shift, state, context) {
        drag.shown
    } else {
        shift
    };
    if shift == drag.shown && raise == drag.raised {
        return;
    }
    let clip = context.clip.id();
    let mut parts = Vec::new();
    if !shift.is_none() {
        parts.push(EditorCommand::MoveClipKeyframes {
            clip,
            keys: drag.keys.clone(),
            by: shift,
        });
    }
    if raise != 0.0 {
        let raised = drag
            .values
            .iter()
            .map(|(at, value)| EditorCommand::SetClipKeyframe {
                clip,
                parameter: drag.grabbed.parameter,
                at: shift.applied_to(*at),
                value: (value + raise).into(),
            });
        parts.extend(raised);
    }
    // Каждый кадр жеста считается от нажатия, поэтому и пустая правка нужна: она возвращает всё
    // на место.
    actions.push(EditorAction::Preview(EditorCommand::Group(parts)).into());
    let desk = &mut state.timeline.keys;
    desk.show_dragged_by(shift);
    desk.show_raised_by(raise);
}

/// Стоит ли на новых местах ключ, который рука не держит.
fn is_blocked(
    drag: &KeyframeDrag,
    shift: TimeShift,
    state: &UiState,
    context: &LaneContext<'_>,
) -> bool {
    let clip = context.clip.id();
    drag.keys.iter().any(|(parameter, at)| {
        let place = shift.applied_to(*at);
        let track = context.clip.keyframe_track(*parameter);
        let is_taken = track.is_some_and(|track| track.key_at(place).is_some());
        is_taken
            && !state.timeline.keys.is_selected(KeyframeSelection {
                clip,
                parameter: *parameter,
                at: place,
            })
    })
}

/// На сколько рука увела ключи: ключ под ней встаёт на целый кадр таймлайна, и ни один не выходит
/// за клип. Вернувшийся на место сохраняет прежнее время, даже если оно мимо сетки кадров.
pub(super) fn shift_to(context: &LaneContext<'_>, drag: &KeyframeDrag, pointer: Time) -> TimeShift {
    let moved = pointer.ticks().saturating_sub(drag.pressed_at.ticks());
    if moved.unsigned_abs() * 2 < context.rate.frame_duration().ticks().unsigned_abs() {
        return TimeShift::default();
    }
    let start = context.clip.start().ticks();
    let held = drag.grabbed.at.ticks();
    let wanted = Time::from_ticks(start + held + moved);
    let whole = context.rate.nearest_frame_start(wanted.max(Time::ZERO));
    let by = whole.ticks() - start - held;
    let times = || drag.keys.iter().map(|(_, at)| at.ticks());
    let first = times().min().unwrap_or(held);
    let last = times().max().unwrap_or(held);
    let room = context.clip.duration().ticks() - last;
    TimeShift::between(Time::ZERO, Time::from_ticks(by.clamp(-first, room)))
}

/// Меню ключа. Если он среди выбранных, плавность достаётся им всем.
pub(super) fn show_menu(
    menu: KeyMenu<'_>,
    response: &Response,
    button: MenuButton,
    state: &UiState,
    context: &LaneContext<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let also = state.timeline.keys.selected().iter();
    let also: Vec<(KeyframeParameter, Time)> = also
        .filter(|key| key.clip == context.clip.id())
        .map(|key| (key.parameter, key.at))
        .collect();
    let mut chosen = Vec::new();
    let menu = menu.with_curves(Some(&state.curves));
    menu.show_for(&also, response, button, context.config, &mut chosen);
    actions.extend(chosen.into_iter().map(TimelineAction::Document));
}
