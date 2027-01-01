//! Ряд ключей одной ручки: ромбики и ход между ними.
use super::{
    KEY_HALF_SIZE, LaneContext,
    hand::{self, show_menu},
};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    model::{
        keyframe::{Cycle, Easing, EasingPreset, KeyframeParameter, ShownKey},
        time::Time,
    },
    state::{UiState, key_desk::KeyframeSelection},
    ui::{
        key_menu::{KeyMenu, MenuButton},
        timeline::TimelineAction,
    },
    widgets::diamond::{DiamondFill, paint_diamond},
};
use egui::{
    Label, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, UiBuilder, Vec2, WidgetInfo,
    WidgetType,
};

/// Высота хода между ключами внутри дорожки.
const MOTION_HEIGHT: f32 = 10.0;
/// Короче этого отрезок не нажать: ключи по бокам занимают его целиком.
const MIN_SEGMENT_WIDTH: f32 = 4.0;

/// Рисует одну параметрическую lane и переводит click/drag в document actions.
pub(super) fn show_lane(
    ui: &mut Ui,
    lane: Rect,
    parameter: KeyframeParameter,
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let theme = &context.config.theme;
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
    if let Some(cycle) = track.cycle() {
        paint_echoes(&painter, (lane, levels), &keys, cycle, context);
    }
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
        let held = state.timeline.keys.drag();
        let held = held.filter(|drag| drag.holds(selection)).cloned();
        let shown = context.frame.clips_x().expand(KEY_HALF_SIZE);
        // Ключ под рукой обслуживается и за краем вида: иначе перенос замер бы на полпути.
        if !shown.contains(center.x) && held.is_none() {
            continue;
        }
        let color = if state.timeline.keys.is_selected(selection) {
            theme.accent
        } else {
            theme.text_primary
        };
        paint_diamond(&painter, center, color, DiamondFill::Solid);
        let hit = Rect::from_center_size(center, Vec2::splat(KEY_HALF_SIZE * 2.0));
        // Номер ключа под рукой не меняется вместе с его временем: иначе мышь его потеряла бы.
        let address = held.map_or(key.at, |drag| drag.grabbed.at);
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
        let response = response.leads_to(&["key.move"]);
        hand::pick(ui, &response, selection, state);
        let playhead = state.player.playhead();
        let menu = KeyMenu::of_key(context.clip, parameter, key.at, playhead);
        if let Some(menu) = menu.filter(|_| !context.locked) {
            show_menu(
                menu,
                &response,
                MenuButton::Secondary,
                state,
                context,
                actions,
            );
        }
        if let Some(drag) = hand::take(ui, &response, selection, state, actions, context) {
            hand::lead(&drag, &response, state, actions, context);
        }
    }
}

/// Бледные ромбы там, где ключи повторятся. Слишком частые сливались бы в полосу и не рисуются.
fn paint_echoes(
    painter: &Painter,
    (lane, levels): (Rect, Levels),
    keys: &[ShownKey],
    cycle: Cycle,
    context: &LaneContext<'_>,
) {
    let color = context.config.theme.text_disabled;
    let end = context.clip.duration();
    let shown = context.frame.clips_x();
    let mut occupied = f32::NEG_INFINITY;
    let echoes = keys.iter().flat_map(|key| {
        let places = cycle.echoes(key.at, end);
        places.map(|at| (at, levels.y(key.value)))
    });
    let mut echoes: Vec<(Time, f32)> = echoes.collect();
    echoes.sort_by_key(|(at, _)| *at);
    for (at, y) in echoes {
        let x = context.x_of(at);
        if !shown.contains(x) || x - occupied < KEY_HALF_SIZE {
            continue;
        }
        occupied = x;
        let place = Pos2::new(x, y);
        paint_diamond(painter, place, color, DiamondFill::Outline);
    }
    let from = context.x_of(cycle.end()).max(shown.min);
    let to = context.x_of(end).min(shown.max);
    if from < to {
        let y = lane.center().y;
        let line = [Pos2::new(from, y), Pos2::new(to, y)];
        painter.extend(Shape::dashed_line(&line, Stroke::new(1.0, color), 3.0, 4.0));
    }
}

/// Название ручки в столбце заголовков; длинное обрезается, целиком — в подсказке.
pub(super) fn lane_title(ui: &mut Ui, lane: Rect, label: &str, context: &LaneContext<'_>) {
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
    let response = response.leads_to(&["key.set_easing"]);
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
        Easing::Curve(_) | Easing::Spring(_) => (0..=from.easing.detail())
            .map(|step| step as f32 / from.easing.detail() as f32)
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
        show_menu(menu, &response, MenuButton::Any, state, context, actions);
    }
    response.on_hover_text(format!("{name}. Click to change the easing."));
}
