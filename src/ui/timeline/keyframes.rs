//! Раскрываемые keyframe-lanes внутри timeline.
//!
//! Этот модуль владеет только painting и pointer-вводом. Позиции ключей читаются из
//! документа, а любая правка возвращается как `EditorCommand`: UI не меняет документ.

use egui::{
    Align2, Color32, FontId, Label, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType,
};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::keyframe::{Easing, EasingPreset, KeyframeParameter, ShownKey, TrackRef};
use crate::model::project::{Clip, Project};
use crate::model::settings::FrameRate;
use crate::model::time::Time;
use crate::state::UiState;
use crate::state::player::TransportAction;
use crate::state::timeline::{KeyframeDrag, KeyframeSelection};
use crate::theme::AppTheme;
use crate::timeline::layout::TimelineFrame;
use crate::timeline::view::TimelineView;
use crate::ui::key_menu::{KeyMenu, MenuButton};
use crate::ui::timeline::TimelineAction;
use crate::widgets::diamond::{DiamondFill, paint_diamond};

/// Высота компактного заголовка lanes в точках интерфейса.
const HEADER_HEIGHT: f32 = 26.0;
/// Высота одной дорожки ключей.
const LANE_HEIGHT: f32 = 22.0;
/// Место отводится сразу под столько дорожек: иначе дорожки клипов прыгали бы вверх и вниз
/// при каждом выборе клипа. Остальные прокручиваются.
const RESERVED_LANES: f32 = 5.0;
/// Высота хода между ключами внутри дорожки.
const MOTION_HEIGHT: f32 = 10.0;
/// Короче этого отрезок не нажать: ключи по бокам занимают его целиком.
const MIN_SEGMENT_WIDTH: f32 = 4.0;
const MOTION_POINTS: u32 = 24;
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

    let parameters = clip.animated_parameters();
    if parameters.is_empty() {
        ui.painter().text(
            Pos2::new(frame.clips().min.x, header.max.y + 14.0),
            Align2::LEFT_CENTER,
            "Click a diamond next to a property in the inspector to animate it.",
            FontId::proportional(11.0),
            config.theme.text_secondary,
        );
        return actions;
    }

    let lanes_area = Rect::from_min_max(Pos2::new(area.min.x, header.max.y), area.max);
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
    ui.scope_builder(UiBuilder::new().max_rect(lanes_area), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ScrollArea::vertical()
            .id_salt(("keyframe-lanes", clip.id().value()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for parameter in parameters {
                    let size = Vec2::new(ui.available_width(), LANE_HEIGHT);
                    let (lane, _) = ui.allocate_exact_size(size, Sense::hover());
                    if ui.is_rect_visible(lane) {
                        show_lane(ui, lane, parameter, state, &mut actions, &context);
                    }
                }
            });
    });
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
    let theme = &context.config.theme;
    ui.painter().rect_filled(lane, 0.0, theme.lane_bg);
    let (Some(track), Some(label)) = (
        context.clip.keyframe_track(parameter),
        context.clip.parameter_label(parameter),
    ) else {
        return;
    };
    lane_title(ui, lane, &label, context);
    let keys = track.keys();
    let levels = Levels::of(lane, &keys);
    for pair in keys.windows(2) {
        show_segment(
            ui,
            (lane, levels),
            parameter,
            (pair[0], pair[1]),
            context,
            state,
            actions,
        );
    }
    let painter = ui.painter_at(lane);
    for key in &keys {
        let global = Time::from_ticks(context.clip.start().ticks().saturating_add(key.at.ticks()));
        let center = Pos2::new(
            context.frame.screen_x(context.view, global),
            levels.y(key.value),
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
        let color = if state.timeline.keyframe_selection() == Some(selection) {
            theme.accent
        } else {
            theme.text_primary
        };
        paint_diamond(&painter, center, color, DiamondFill::Solid);
        let hit = Rect::from_center_size(center, Vec2::splat(KEY_HALF_SIZE * 2.0));
        // Номер ключа под рукой не меняется вместе с его временем: иначе мышь его потеряла бы.
        let address = held.map_or(key.at, |drag| drag.selection.at);
        let response = ui.interact(
            hit,
            ui.make_persistent_id((
                "timeline-keyframe",
                context.clip.id().value(),
                parameter,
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
            let label = format!("Keyframe: {label} at {at:.2} s");
            WidgetInfo::labeled(WidgetType::Button, true, label)
        });
        // Правая кнопка тоже выбирает ключ: меню относится к нему.
        if response.clicked() || response.secondary_clicked() {
            state.timeline.select_keyframe(selection);
        }
        let playhead = state.player.playhead();
        let menu = KeyMenu::of_key(context.clip, parameter, key.at, playhead);
        if let Some(menu) = menu.filter(|_| !context.locked) {
            show_menu(menu, &response, MenuButton::Secondary, context, actions);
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

fn show_menu(
    menu: KeyMenu<'_>,
    response: &egui::Response,
    button: MenuButton,
    context: &LaneContext<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let mut chosen = Vec::new();
    menu.show(response, button, context.config, &mut chosen);
    actions.extend(chosen.into_iter().map(TimelineAction::Document));
}

/// Название ручки в столбце заголовков; длинное обрезается, целиком — в подсказке.
fn lane_title(ui: &mut Ui, lane: Rect, label: &str, context: &LaneContext<'_>) {
    let left = lane.min.x + 8.0;
    let right = context.frame.clips().min.x - KEY_HALF_SIZE - 2.0;
    if right <= left {
        return;
    }
    let place = Rect::from_min_max(Pos2::new(left, lane.min.y), Pos2::new(right, lane.max.y));
    let color = context.config.theme.text_secondary;
    let text = Label::new(RichText::new(label).size(10.0).color(color)).truncate();
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        ui.horizontal_centered(|ui| ui.add(text));
    });
}

/// Дорожка — маленький график: большее значение стоит выше. Шкала у каждой ручки своя.
#[derive(Debug, Clone, Copy)]
struct Levels {
    middle: f32,
    lowest: f32,
    highest: f32,
}

impl Levels {
    fn of(lane: Rect, keys: &[ShownKey]) -> Self {
        let values = || keys.iter().filter_map(|key| key.value);
        Self {
            middle: lane.center().y,
            lowest: values().fold(f32::INFINITY, f32::min),
            highest: values().fold(f32::NEG_INFINITY, f32::max),
        }
    }

    /// Одинаковые значения и те, у которых высоты нет, идут посередине дорожки.
    fn y(self, value: Option<f32>) -> f32 {
        let Some(value) = value else {
            return self.middle;
        };
        let spread = self.highest - self.lowest;
        if spread <= 0.0 {
            return self.middle;
        }
        self.middle + MOTION_HEIGHT * (0.5 - (value - self.lowest) / spread)
    }
}

/// Ход между двумя ключами: линия повторяет его плавность, щелчок открывает её настройку.
fn show_segment(
    ui: &mut Ui,
    (lane, levels): (Rect, Levels),
    parameter: KeyframeParameter,
    (from, to): (ShownKey, ShownKey),
    context: &LaneContext<'_>,
    state: &UiState,
    actions: &mut Vec<TimelineAction>,
) {
    let x = |key: ShownKey| {
        let at = context.clip.start().ticks().saturating_add(key.at.ticks());
        context.frame.screen_x(context.view, Time::from_ticks(at))
    };
    let (left, right) = (x(from), x(to));
    let shown = context.frame.clips_x();
    let hit = Rect::from_x_y_ranges(
        (left + KEY_HALF_SIZE).max(shown.min)..=(right - KEY_HALF_SIZE).min(shown.max),
        lane.y_range(),
    );
    if hit.width() < MIN_SEGMENT_WIDTH {
        return;
    }
    let id = ui.make_persistent_id((
        "timeline-keyframe-segment",
        context.clip.id().value(),
        parameter,
        from.at.ticks(),
    ));
    let response = ui.interact(hit, id, Sense::click());
    let seconds = from.at.as_secs_f64();
    let name = from.easing.preset().map_or("Custom", EasingPreset::label);
    response.widget_info(|| {
        let label = context.clip.parameter_label(parameter).unwrap_or_default();
        let label = format!("Easing: {label} from {seconds:.2} s");
        WidgetInfo::labeled(WidgetType::Button, !context.locked, label)
    });
    let theme = &context.config.theme;
    let color = if response.hovered() {
        theme.accent
    } else {
        theme.text_secondary
    };
    let point = |time: f32, progress: f32| {
        let ends = from.value.zip(to.value);
        let value = ends.map(|(from, to)| from + (to - from) * progress);
        Pos2::new(left + (right - left) * time, levels.y(value))
    };
    let points: Vec<Pos2> = match from.easing {
        Easing::Hold => vec![point(0.0, 0.0), point(1.0, 0.0), point(1.0, 1.0)],
        Easing::Curve(_) => (0..=MOTION_POINTS)
            .map(|step| step as f32 / MOTION_POINTS as f32)
            .map(|time| point(time, from.easing.progress(f64::from(time)) as f32))
            .collect(),
    };
    let visible = lane.intersect(Rect::from_x_y_ranges(shown, lane.y_range()));
    let line = Shape::line(points, Stroke::new(1.5, color));
    ui.painter_at(visible).add(line);
    let playhead = state.player.playhead();
    if let Some(menu) = KeyMenu::of_key(context.clip, parameter, from.at, playhead)
        && !context.locked
    {
        let menu = KeyMenu { key: None, ..menu };
        show_menu(menu, &response, MenuButton::Any, context, actions);
    }
    response.on_hover_text(format!("{name}. Click to change the easing."));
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
    let local = clip.local_time(state.player.playhead());
    let seek = |key: ShownKey| {
        TimelineAction::Transport(TransportAction::Seek(clip.key_on_timeline(key.at)))
    };
    if previous.on_hover_text("Previous keyframe").clicked() {
        actions.extend(neighbouring_key(clip, state, local, Neighbour::Previous).map(seek));
    }
    if next.on_hover_text("Next keyframe").clicked() {
        actions.extend(neighbouring_key(clip, state, local, Neighbour::Next).map(seek));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Neighbour {
    Previous,
    Next,
}

/// Ищет соседа в выбранной дорожке, а без выбранного ключа — среди всех ручек клипа.
fn neighbouring_key(
    clip: &Clip,
    state: &UiState,
    local: Time,
    side: Neighbour,
) -> Option<ShownKey> {
    let selected = state
        .timeline
        .keyframe_selection()
        .filter(|selection| selection.clip == clip.id())
        .map(|selection| selection.parameter)
        .filter(|parameter| clip.keyframe_track(*parameter).is_some());
    let parameters = selected.map_or_else(|| clip.animated_parameters(), |one| vec![one]);
    let tracks = parameters
        .into_iter()
        .filter_map(|parameter| clip.keyframe_track(parameter));
    match side {
        Neighbour::Previous => tracks
            .filter_map(|track| track.previous(local))
            .max_by_key(|key| key.at),
        Neighbour::Next => tracks
            .filter_map(|track| track.next(local))
            .min_by_key(|key| key.at),
    }
}

/// Отметки ключей на самом клипе: видно, что он анимирован и где. Щелчки проходят сквозь них.
/// Ключи `shown_elsewhere` пропускаются: их уже видно в другом месте клипа.
pub(super) fn paint_marks(
    painter: &egui::Painter,
    rect: Rect,
    clip: &Clip,
    shown_elsewhere: Option<KeyframeParameter>,
    theme: &AppTheme,
) {
    const HALF: f32 = 4.0;
    // Обводка отделяет отметку от кадров любой пестроты.
    let outline = Stroke::new(1.5, theme.lane_bg);
    let duration = clip.duration().ticks() as f32;
    if duration <= 0.0 {
        return;
    }
    let visible = painter.clip_rect().expand(HALF);
    let mut moments: Vec<Time> = clip
        .animated_parameters()
        .into_iter()
        .filter(|parameter| Some(*parameter) != shown_elsewhere)
        .filter_map(|parameter| clip.keyframe_track(parameter))
        .flat_map(TrackRef::keys)
        .map(|key| key.at)
        .collect();
    moments.sort_unstable();
    moments.dedup();
    for at in moments {
        let x = rect.left() + rect.width() * at.ticks() as f32 / duration;
        // Отметка у самого края целиком остаётся на клипе.
        let inside = (rect.left() + HALF)..=(rect.right() - HALF).max(rect.left() + HALF);
        let x = x.clamp(*inside.start(), *inside.end());
        if !visible.x_range().contains(x) {
            continue;
        }
        let center = Pos2::new(x, rect.bottom() - HALF - 2.0);
        let points = [(0.0, -HALF), (HALF, 0.0), (0.0, HALF), (-HALF, 0.0)];
        let points = points.map(|(x, y)| center + Vec2::new(x, y));
        let mark = Shape::convex_polygon(points.to_vec(), theme.clip_label, outline);
        painter.add(mark);
    }
}

#[cfg(test)]
mod tests {
    use super::{Neighbour, neighbouring_key};
    use crate::model::fixtures::FixtureId;
    use crate::model::keyframe::StyleParameter;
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
            .set_clip_keyframe(clip, StyleParameter::PositionX.into(), seconds(1.0), 10.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, StyleParameter::PositionX.into(), seconds(2.0), 20.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, StyleParameter::Opacity.into(), seconds(1.5), 50.0)
            .unwrap();
        let clip = project.clip(clip).expect("clip remains");
        let mut state = UiState::default();
        state.select_clip(clip.id());
        state.timeline.select_keyframe(KeyframeSelection {
            clip: clip.id(),
            parameter: StyleParameter::PositionX.into(),
            at: seconds(1.0),
        });

        assert_eq!(
            neighbouring_key(clip, &state, seconds(1.0), Neighbour::Next).map(|key| key.at),
            Some(seconds(2.0))
        );
        assert_eq!(
            neighbouring_key(clip, &state, seconds(2.0), Neighbour::Previous).map(|key| key.at),
            Some(seconds(1.0))
        );
    }
}
