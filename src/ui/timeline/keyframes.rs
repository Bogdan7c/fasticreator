//! Раскрываемые keyframe-lanes внутри timeline.
//!
//! Этот модуль владеет только painting и pointer-вводом. Позиции ключей читаются из
//! `ClipKeyframes`, а любая правка возвращается как `EditorCommand`: UI не меняет документ.

use egui::{
    Align2, Button, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType,
};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::keyframe::{KeyframeInterpolation, KeyframeParameter, KeyframeTrack};
use crate::model::project::{Clip, Project};
use crate::model::settings::FrameRate;
use crate::model::time::Time;
use crate::state::UiState;
use crate::state::player::TransportAction;
use crate::state::timeline::{KeyframeDrag, KeyframeSelection};
use crate::timeline::layout::TimelineFrame;
use crate::timeline::view::TimelineView;
use crate::ui::timeline::TimelineAction;

/// Высота компактного заголовка lanes в точках интерфейса.
const HEADER_HEIGHT: f32 = 26.0;
/// Высота одной дорожки ключей.
const LANE_HEIGHT: f32 = 22.0;
/// Столько свойств анимируется у картинки сразу. Место отводится под все: иначе дорожки клипов
/// прыгали бы вверх и вниз при каждом выборе клипа.
const RESERVED_LANES: f32 = 5.0;
/// Кнопка способа перехода между ключами: в столбце заголовков, справа от названия свойства.
const INTERPOLATION_BUTTON: Vec2 = Vec2::new(46.0, 18.0);
/// Половина диагонали diamond-hit-zone: визуально ключ маленький, попадание — удобнее.
const KEY_HALF_SIZE: f32 = 6.0;

/// Сколько места занимает раскрытая область ключей под тулбаром.
pub(super) fn area_height(state: &UiState) -> f32 {
    if state.timeline.keyframe_lanes_expanded() {
        HEADER_HEIGHT + LANE_HEIGHT * RESERVED_LANES
    } else {
        0.0
    }
}

/// Рисует header и, по запросу, lanes ключей выбранного клипа.
pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    frame: TimelineFrame,
    view: TimelineView,
    state: &mut UiState,
    config: &AppConfig,
    document: &Project,
) -> Vec<TimelineAction> {
    let mut actions = Vec::new();
    if area.height() <= 0.0 {
        return actions;
    }
    let header = Rect::from_min_size(
        area.min,
        Vec2::new(area.width(), area.height().min(HEADER_HEIGHT)),
    );
    ui.painter().rect_filled(header, 0.0, config.theme.panel_bg);
    ui.painter().line_segment(
        [header.left_bottom(), header.right_bottom()],
        Stroke::new(1.0, config.theme.border_control),
    );
    let toggle = Rect::from_min_size(
        header.min,
        Vec2::new(header.width().min(170.0), header.height()),
    );
    let toggle_response = ui.interact(
        toggle,
        ui.make_persistent_id("timeline_keyframe_lanes_toggle"),
        Sense::click(),
    );
    paint_disclosure(
        ui.painter(),
        Pos2::new(toggle.left() + 14.0, toggle.center().y),
        state.timeline.keyframe_lanes_expanded(),
        config.theme.text_primary,
    );
    ui.painter().text(
        Pos2::new(toggle.left() + 24.0, toggle.center().y),
        Align2::LEFT_CENTER,
        "Keyframes",
        FontId::proportional(12.0),
        config.theme.text_primary,
    );
    if toggle_response
        .on_hover_text("Show or hide keyframe lanes")
        .clicked()
    {
        state.timeline.toggle_keyframe_lanes();
    }

    let Some(clip) = document.sole_subject(state.selection().clips()) else {
        ui.painter().text(
            Pos2::new(toggle.right() + 8.0, header.center().y),
            Align2::LEFT_CENTER,
            "Select one clip to show its lanes",
            FontId::proportional(11.0),
            config.theme.text_secondary,
        );
        return actions;
    };
    draw_navigation(ui, header, clip, state, config, &mut actions);
    if !state.timeline.keyframe_lanes_expanded() || area.height() <= HEADER_HEIGHT {
        return actions;
    }

    if !clip.keyframes().is_animated() {
        ui.painter().text(
            Pos2::new(frame.clips().min.x, header.max.y + 14.0),
            Align2::LEFT_CENTER,
            "Click a diamond next to a property in the inspector to animate it.",
            FontId::proportional(11.0),
            config.theme.text_secondary,
        );
        return actions;
    }

    let parameters: Vec<KeyframeParameter> = KeyframeParameter::ALL
        .into_iter()
        .filter(|parameter| clip.keyframes().track(*parameter).is_animated())
        .collect();
    debug_assert!(
        !parameters.is_empty(),
        "animated clip has at least one non-empty lane"
    );

    let lanes_area = Rect::from_min_max(Pos2::new(area.min.x, header.max.y), area.max);
    let lane_height = (lanes_area.height() / parameters.len() as f32).min(LANE_HEIGHT);
    let context = LaneContext {
        frame,
        view,
        clip,
        locked: document
            .tracks()
            .iter()
            .any(|track| track.locked() && track.clip(clip.id()).is_some()),
        rate: document.settings().frame_rate(),
        config,
    };
    for (index, parameter) in parameters.into_iter().enumerate() {
        let top = lanes_area.min.y + lane_height * index as f32;
        let lane = Rect::from_min_size(
            Pos2::new(lanes_area.min.x, top),
            Vec2::new(lanes_area.width(), lane_height.min(lanes_area.max.y - top)),
        );
        show_lane(ui, lane, parameter, state, &mut actions, &context);
    }
    actions
}

/// Неизменяемая геометрия и данные одного кадра ключевых lanes.
///
/// Она отделена от `UiState` и actions: lane читает clip и перевод времени, но не получает
/// права напрямую менять документ или транспорт.
struct LaneContext<'a> {
    frame: TimelineFrame,
    view: TimelineView,
    clip: &'a Clip,
    /// Ключи на закрытой дорожке можно выбрать, но не двигать.
    locked: bool,
    rate: FrameRate,
    config: &'a AppConfig,
}

/// Рисует одну параметрическую lane и переводит click/drag в document actions.
fn show_lane(
    ui: &mut Ui,
    lane: Rect,
    parameter: KeyframeParameter,
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let painter = ui.painter();
    painter.rect_filled(lane, 0.0, Color32::from_black_alpha(16));
    painter.line_segment(
        [
            Pos2::new(context.frame.clips().min.x, lane.center().y),
            Pos2::new(context.frame.clips().max.x, lane.center().y),
        ],
        Stroke::new(1.0, context.config.theme.border_control),
    );
    painter.text(
        Pos2::new(lane.min.x + 8.0, lane.center().y),
        Align2::LEFT_CENTER,
        parameter.label(),
        FontId::proportional(10.0),
        context.config.theme.text_secondary,
    );
    let track = context.clip.keyframes().track(parameter);
    interpolation_button(ui, lane, parameter, context, actions);
    let painter = ui.painter();
    for key in track.keys() {
        let global = Time::from_ticks(context.clip.start().ticks().saturating_add(key.at.ticks()));
        let center = Pos2::new(
            context.frame.screen_x(context.view, global),
            lane.center().y,
        );
        let selection = KeyframeSelection {
            clip: context.clip.id(),
            parameter,
            at: key.at,
        };
        let held = state
            .timeline
            .keyframe_drag()
            .filter(|drag| drag.holds(selection));
        let shown = context.frame.clips_x().expand(KEY_HALF_SIZE);
        // Ключ под рукой обслуживается и за краем вида: иначе перенос замер бы на полпути.
        if !shown.contains(center.x) && held.is_none() {
            continue;
        }
        draw_diamond(
            painter,
            center,
            if state.timeline.keyframe_selection() == Some(selection) {
                context.config.theme.accent
            } else {
                context.config.theme.text_primary
            },
        );
        let hit = Rect::from_center_size(center, Vec2::splat(KEY_HALF_SIZE * 2.0));
        // Номер ключа под рукой не меняется вместе с его временем: иначе мышь его потеряла бы.
        let address = held.map_or(key.at, |drag| drag.selection.at);
        let response = ui.interact(
            hit,
            ui.make_persistent_id((
                "timeline-keyframe",
                context.clip.id().value(),
                parameter.label(),
                address.ticks(),
            )),
            if context.locked {
                Sense::click()
            } else {
                Sense::click_and_drag()
            },
        );
        let at = key.at.as_secs_f64();
        response.widget_info(|| {
            let label = format!("Keyframe: {} at {at:.2} s", parameter.label());
            WidgetInfo::labeled(WidgetType::Button, true, label)
        });
        if response.clicked() {
            state.timeline.select_keyframe(selection);
        }
        let pressed_at = response
            .drag_started()
            .then(|| ui.input(|input| input.pointer.press_origin()))
            .flatten()
            .map(|pressed| context.frame.time_at_screen_x(context.view, pressed.x));
        if let Some(pressed_at) = pressed_at
            && state.timeline.begin_keyframe_drag(selection, pressed_at)
        {
            actions.push(TimelineAction::Document(EditorAction::BeginGesture));
        }
        let held = state
            .timeline
            .keyframe_drag()
            .filter(|drag| drag.holds(selection));
        if let Some(drag) = held
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let pointer = context.frame.time_at_screen_x(context.view, pointer.x);
            let to = dragged_key(context, drag, pointer);
            // Место занято другим ключом: этот подождёт рядом, пока рука не пройдёт дальше.
            if to != key.at && track.key_at(to).is_none() {
                actions.push(TimelineAction::Document(EditorAction::Preview(
                    EditorCommand::MoveClipKeyframe {
                        clip: context.clip.id(),
                        parameter,
                        from: drag.selection.at,
                        to,
                    },
                )));
                state.timeline.show_dragged_keyframe_at(to);
            }
        }
        if held.is_some() && response.drag_stopped() {
            state.timeline.end_keyframe_drag();
            actions.push(TimelineAction::Document(EditorAction::CommitGesture));
        }
    }
}

/// Куда рука привела ключ: целый кадр таймлайна внутри клипа.
///
/// Вернувшийся на место ключ сохраняет прежнее время, даже если оно мимо сетки кадров.
fn dragged_key(context: &LaneContext<'_>, drag: KeyframeDrag, pointer: Time) -> Time {
    let start = context.clip.start().ticks();
    let shift = pointer.ticks().saturating_sub(drag.pressed_at.ticks());
    if shift.unsigned_abs() * 2 < context.rate.frame_duration().ticks().unsigned_abs() {
        return drag.selection.at;
    }
    let wanted = Time::from_ticks(start + drag.selection.at.ticks() + shift);
    let whole = context.rate.nearest_frame_start(wanted.max(Time::ZERO));
    let inside = whole.max(context.clip.start()).min(context.clip.end());
    Time::from_ticks(inside.ticks() - start)
}

/// Кнопка показывает, как значение идёт от ключа к ключу: плавно или скачком.
fn interpolation_button(
    ui: &mut Ui,
    lane: Rect,
    parameter: KeyframeParameter,
    context: &LaneContext<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let (label, other) = match context.clip.keyframes().track(parameter).interpolation() {
        KeyframeInterpolation::Linear => ("Linear", KeyframeInterpolation::Hold),
        KeyframeInterpolation::Hold => ("Hold", KeyframeInterpolation::Linear),
    };
    let right = context.frame.clips().min.x - KEY_HALF_SIZE - 2.0;
    let center = Pos2::new(right - INTERPOLATION_BUTTON.x / 2.0, lane.center().y);
    let place = Rect::from_center_size(center, INTERPOLATION_BUTTON);
    let button = Button::new(RichText::new(label).size(10.0)).min_size(INTERPOLATION_BUTTON);
    let clicked = ui
        .push_id(("interpolation", parameter.label()), |ui| {
            ui.put(place, button)
                .on_hover_text("Linear: glide between keyframes. Hold: jump at each keyframe.")
                .clicked()
        })
        .inner;
    if clicked {
        actions.push(TimelineAction::Document(EditorAction::Command(
            EditorCommand::SetClipKeyframeInterpolation {
                clip: context.clip.id(),
                parameter,
                interpolation: other,
            },
        )));
    }
}

/// Треугольник раскрытия: вниз — дорожки видны, вправо — свёрнуты.
/// Рисуется линиями: в шрифте интерфейса треугольника вниз нет, вместо него выходил квадрат.
fn paint_disclosure(painter: &egui::Painter, center: Pos2, expanded: bool, color: Color32) {
    const HALF: f32 = 4.0;
    let points = if expanded {
        vec![
            center + Vec2::new(-HALF, -HALF * 0.6),
            center + Vec2::new(HALF, -HALF * 0.6),
            center + Vec2::new(0.0, HALF * 0.8),
        ]
    } else {
        vec![
            center + Vec2::new(-HALF * 0.6, -HALF),
            center + Vec2::new(HALF * 0.8, 0.0),
            center + Vec2::new(-HALF * 0.6, HALF),
        ]
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Рисует diamond независимо от hit-rect, чтобы короткие клипы не давали огромный знак.
fn draw_diamond(painter: &egui::Painter, center: Pos2, color: Color32) {
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x, center.y - KEY_HALF_SIZE),
            Pos2::new(center.x + KEY_HALF_SIZE, center.y),
            Pos2::new(center.x, center.y + KEY_HALF_SIZE),
            Pos2::new(center.x - KEY_HALF_SIZE, center.y),
        ],
        color,
        Stroke::new(1.0, Color32::WHITE),
    ));
}

/// Добавляет переходы к предыдущему/следующему ключу выбранной дорожки.
fn draw_navigation(
    ui: &mut Ui,
    header: Rect,
    clip: &Clip,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let button_size = Vec2::new(42.0, header.height());
    let next_rect = Rect::from_min_size(
        header.right_top() - Vec2::new(button_size.x, 0.0),
        button_size,
    );
    let previous_rect = Rect::from_min_size(
        next_rect.left_top() - Vec2::new(button_size.x, 0.0),
        button_size,
    );
    let previous = ui.interact(
        previous_rect,
        ui.make_persistent_id("timeline_keyframe_previous"),
        Sense::click(),
    );
    let next = ui.interact(
        next_rect,
        ui.make_persistent_id("timeline_keyframe_next"),
        Sense::click(),
    );
    ui.painter().text(
        previous_rect.center(),
        Align2::CENTER_CENTER,
        "◀",
        FontId::proportional(11.0),
        config.theme.text_primary,
    );
    ui.painter().text(
        next_rect.center(),
        Align2::CENTER_CENTER,
        "▶",
        FontId::proportional(11.0),
        config.theme.text_primary,
    );
    let local = Time::from_ticks(
        state
            .player
            .playhead()
            .ticks()
            .saturating_sub(clip.start().ticks()),
    );
    if previous.on_hover_text("Previous keyframe").clicked()
        && let Some(key) = neighbouring_key(clip, state, local, true)
    {
        actions.push(TimelineAction::Transport(TransportAction::Seek(
            Time::from_ticks(clip.start().ticks().saturating_add(key.at.ticks())),
        )));
    }
    if next.on_hover_text("Next keyframe").clicked()
        && let Some(key) = neighbouring_key(clip, state, local, false)
    {
        actions.push(TimelineAction::Transport(TransportAction::Seek(
            Time::from_ticks(clip.start().ticks().saturating_add(key.at.ticks())),
        )));
    }
}

/// Ищет соседа в выбранной дорожке, а при отсутствии selection — среди всех параметров.
fn neighbouring_key(
    clip: &Clip,
    state: &UiState,
    local: Time,
    previous: bool,
) -> Option<crate::model::keyframe::Keyframe<f32>> {
    if let Some(selection) = state
        .timeline
        .keyframe_selection()
        .filter(|selection| selection.clip == clip.id())
    {
        return if previous {
            clip.keyframes().track(selection.parameter).previous(local)
        } else {
            clip.keyframes().track(selection.parameter).next(local)
        };
    }
    KeyframeParameter::ALL
        .into_iter()
        .filter_map(|parameter| {
            let track: &KeyframeTrack<f32> = clip.keyframes().track(parameter);
            if previous {
                track.previous(local)
            } else {
                track.next(local)
            }
        })
        .reduce(|best, candidate| {
            if (previous && candidate.at > best.at) || (!previous && candidate.at < best.at) {
                candidate
            } else {
                best
            }
        })
}

#[cfg(test)]
mod tests {
    use super::neighbouring_key;
    use crate::model::fixtures::FixtureId;
    use crate::model::keyframe::KeyframeParameter;
    use crate::model::media::MediaKind;
    use crate::model::time::Time;
    use crate::state::UiState;
    use crate::state::timeline::KeyframeSelection;
    use crate::test_support::fixture_project;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).expect("valid test time")
    }

    // Previous/next следуют выбранной дорожке, а не незаметно перескакивают на другой параметр.
    #[test]
    fn selected_lane_navigates_between_its_own_neighbours() {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .find(|clip| clip.stream() == MediaKind::Video)
            .expect("fixture has a video clip")
            .id();
        project
            .set_clip_keyframe(clip, KeyframeParameter::PositionX, seconds(1.0), 10.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, KeyframeParameter::PositionX, seconds(2.0), 20.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, KeyframeParameter::Opacity, seconds(1.5), 50.0)
            .unwrap();
        let clip = project.clip(clip).expect("clip remains");
        let mut state = UiState::default();
        state.select_clip(clip.id());
        state.timeline.select_keyframe(KeyframeSelection {
            clip: clip.id(),
            parameter: KeyframeParameter::PositionX,
            at: seconds(1.0),
        });

        assert_eq!(
            neighbouring_key(clip, &state, seconds(1.0), false).map(|key| key.at),
            Some(seconds(2.0))
        );
        assert_eq!(
            neighbouring_key(clip, &state, seconds(2.0), true).map(|key| key.at),
            Some(seconds(1.0))
        );
    }
}
