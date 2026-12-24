//! График анимации: значение или скорость на той же линейке времени, что у клипов.
//!
//! Правят одну кривую, она оранжевая. Остальные видны серым, каждая в своей шкале: у прозрачности и
//! места общей нет. Щелчок по серой кривой или её названию берёт её в работу.
use super::{
    LaneContext, ends,
    hand::{self, carry, shift_to, show_menu},
    place_in,
    plot::{Plot, STEPS, height_of, scale_of},
};
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        keyframe::{Graph, Height, KeyframeParameter, OtherHandle, Pull, Whisker},
        time::Time,
    },
    state::{
        UiState,
        key_desk::{CurveKind, KeyframeSelection},
    },
    theme::shape::SMALL_RADIUS,
    ui::{
        key_menu::{KeyMenu, MenuButton},
        timeline::TimelineAction,
    },
    widgets::diamond::{DiamondFill, paint_diamond},
};
use egui::{
    Align2, CursorIcon, FontId, Label, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
};

const ROW: f32 = 20.0;
const KEY_HALF: f32 = 7.0;
/// Подписи шкалы стоят не чаще.
const TICK_GAP: f32 = 34.0;

pub(super) fn show(
    ui: &mut Ui,
    body: Rect,
    parameters: &[KeyframeParameter],
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let desk = &mut state.timeline.keys;
    // Последний выбранный ключ называет и кривую; иначе остаётся прежняя.
    let known = |one: &KeyframeParameter| parameters.contains(one);
    let active = desk.active.filter(known).or(parameters.first().copied());
    let Some(active) = active else {
        return;
    };
    desk.active = Some(active);
    let left = context.frame.clips().min.x.min(body.right());
    names(
        ui,
        body.with_max_x(left),
        parameters,
        active,
        state,
        context,
    );

    let area = body.intersect(Rect::from_x_y_ranges(
        context.frame.clips_x(),
        body.y_range(),
    ));
    if !area.is_positive() {
        return;
    }
    let kind = state.timeline.keys.curve;
    let graph_of = |parameter| context.clip.keyframe_track(parameter).map(Graph::of);
    let Some(graph) = graph_of(active) else {
        return;
    };
    let scale = state.timeline.keys.held_scale;
    let scale = scale.unwrap_or_else(|| scale_of(&graph, kind));
    let plot = Plot {
        area,
        scale,
        context,
    };
    let hidden = state.timeline.keys.hidden.clone();
    let others: Vec<_> = parameters
        .iter()
        .filter(|one| **one != active && !hidden.contains(one))
        .filter_map(|one| Some((*one, graph_of(*one)?)))
        .collect();
    ends::shade(ui, area, context);
    paint_grid(ui, &plot, active, kind);
    let ground = ground(ui, &plot, (active, &graph, &others), state, actions);
    for (_, other) in &others {
        let scale = scale_of(other, kind);
        let own = Plot { scale, ..plot };
        paint_line(
            ui,
            &own,
            other,
            kind,
            Stroke::new(1.0, context.config.theme.text_disabled),
        );
    }
    paint_motions(ui, &plot, active, &graph, kind);
    let line = Stroke::new(2.0, context.config.theme.accent);
    paint_line(ui, &plot, &graph, kind, line);
    ends::show(ui, area, actions, context);
    handles(ui, &plot, (active, &graph), state, actions);
    keys(ui, &plot, (active, &graph), state, actions);
    let playhead = context
        .frame
        .screen_x(context.view, state.player.playhead());
    if area.x_range().contains(playhead) {
        let stroke = Stroke::new(1.0, context.config.theme.accent.gamma_multiply(0.6));
        ui.painter_at(area).vline(playhead, area.y_range(), stroke);
    }
    curve_menu(&ground, &plot, active, state, actions);
}

/// Названия ручек: щелчок берёт кривую в работу, глазок прячет её.
fn names(
    ui: &mut Ui,
    place: Rect,
    parameters: &[KeyframeParameter],
    active: KeyframeParameter,
    state: &mut UiState,
    context: &LaneContext<'_>,
) {
    let theme = &context.config.theme;
    let desk = &mut state.timeline.keys;
    let mut column = place_in(ui, place);
    column.spacing_mut().item_spacing = Vec2::ZERO;
    let list = ScrollArea::vertical().id_salt("curve-names");
    list.auto_shrink([false, false]).show(&mut column, |ui| {
        for parameter in parameters {
            let label = context.clip.parameter_label(*parameter).unwrap_or_default();
            let is_active = *parameter == active;
            let is_hidden = desk.hidden.contains(parameter) && !is_active;
            let size = Vec2::new(ui.available_width(), ROW);
            let (row, response) = ui.allocate_exact_size(size, Sense::click());
            response.widget_info(|| {
                let name = format!("Curve: {label}");
                WidgetInfo::selected(WidgetType::SelectableLabel, true, is_active, name)
            });
            let color = if is_active {
                theme.accent
            } else if is_hidden {
                theme.text_disabled
            } else {
                theme.text_secondary
            };
            let dot = Pos2::new(row.left() + 14.0, row.center().y);
            let eye = Rect::from_center_size(dot, Vec2::splat(ROW));
            let id = ui.make_persistent_id(("curve-eye", *parameter));
            let eye = ui.interact(eye, id, Sense::click());
            if is_hidden {
                ui.painter()
                    .circle_stroke(dot, 3.5, Stroke::new(1.0, color));
            } else {
                ui.painter().circle_filled(dot, 3.5, color);
            }
            let text = row.with_min_x(row.left() + 26.0);
            ui.scope_builder(UiBuilder::new().max_rect(text), |ui| {
                ui.horizontal_centered(|ui| {
                    let text = RichText::new(&label).size(11.0).color(color);
                    ui.add(Label::new(text).truncate().selectable(false));
                });
            });
            let hint = if is_hidden {
                "Show the curve"
            } else {
                "Hide the curve"
            };
            if eye.on_hover_text(hint).clicked() && !is_active {
                if is_hidden {
                    desk.hidden.retain(|one| one != parameter);
                } else {
                    desk.hidden.push(*parameter);
                }
            } else if response.clicked() {
                desk.active = Some(*parameter);
                desk.hidden.retain(|one| one != parameter);
            }
        }
    });
}

fn paint_grid(ui: &Ui, plot: &Plot<'_>, active: KeyframeParameter, kind: CurveKind) {
    let theme = &plot.context.config.theme;
    let painter = ui.painter_at(plot.area);
    let graph = plot.context.clip.keyframe_track(active).map(Graph::of);
    let unit = plot.context.clip.parameter_unit(active);
    // У цвета и формы высоты нет: числа на шкале ничего бы не значили.
    let is_told = graph.is_some_and(|graph| graph.height() != Height::Steps);
    for tick in plot.ticks(TICK_GAP) {
        let y = plot.y(tick);
        let color = if tick == 0.0 && kind == CurveKind::Speed {
            theme.border_control
        } else {
            theme.panel_edge
        };
        painter.hline(plot.area.x_range(), y, Stroke::new(1.0, color));
        if is_told {
            painter.text(
                Pos2::new(plot.area.left() + 4.0, y - 1.0),
                Align2::LEFT_BOTTOM,
                told(tick, unit, kind),
                FontId::proportional(9.0),
                theme.text_disabled,
            );
        }
    }
}

/// Число со своей единицей; лишних нулей после точки нет.
fn told(height: f64, unit: &str, kind: CurveKind) -> String {
    let rounded = (height * 100.0).round() / 100.0;
    let per = match kind {
        CurveKind::Value => "",
        CurveKind::Speed => "/s",
    };
    format!("{rounded}{unit}{per}")
}

fn paint_line(ui: &Ui, plot: &Plot<'_>, graph: &Graph, kind: CurveKind, stroke: Stroke) {
    let keys = graph.keys();
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return;
    };
    let clip = plot.context.clip;
    let still = |level: f64| match kind {
        CurveKind::Value => level,
        CurveKind::Speed => 0.0,
    };
    let painter = ui.painter_at(plot.area);
    // До первого ключа и после последнего значение стоит.
    let edge = |at: Time, level: f64| Pos2::new(plot.context.x_of(at), plot.y(still(level)));
    let mut points = vec![edge(Time::ZERO, first.level), edge(first.at, first.level)];
    for index in 0..keys.len().saturating_sub(1) {
        let steps = (0..=STEPS).map(|step| f64::from(step) / f64::from(STEPS));
        let line = steps.filter_map(|share| graph.point(index, share));
        points.extend(line.map(|tip| plot.at(tip, kind)));
    }
    points.push(edge(last.at, last.level));
    points.push(edge(clip.duration(), last.level));
    painter.add(Shape::line(points, stroke));
}

/// Пунктир: каким значение становится вместе с движениями из раздела Animate.
fn paint_motions(
    ui: &Ui,
    plot: &Plot<'_>,
    active: KeyframeParameter,
    graph: &Graph,
    kind: CurveKind,
) {
    let KeyframeParameter::Style(parameter) = active else {
        return;
    };
    if kind != CurveKind::Value || graph.height() != Height::Value {
        return;
    }
    let context = plot.context;
    let clip = context.clip;
    let (from, to) = (
        plot.seconds_at(plot.area.left()),
        plot.seconds_at(plot.area.right()),
    );
    let (from, to) = (from.max(0.0), to.min(clip.duration().as_secs_f64()));
    // Одна точка на пару точек экрана: тряска иначе превратилась бы в случайный зигзаг.
    let count = ((plot.x(to) - plot.x(from)) / 2.0).max(1.0) as u32;
    let points = (0..=count).filter_map(|step| {
        let seconds = from + (to - from) * f64::from(step) / f64::from(count);
        let local = Time::try_from_secs_f64(seconds).ok()?;
        let at = clip.key_on_timeline(local);
        let own = clip.parameter_at(active, at)?.number()?;
        let moved = clip.moved_value(parameter, local, own, context.frame_size)?;
        Some(Pos2::new(plot.x(seconds), plot.y(f64::from(moved))))
    });
    let points: Vec<Pos2> = points.collect();
    let stroke = Stroke::new(1.0, context.config.theme.text_secondary);
    ui.painter_at(plot.area)
        .extend(Shape::dashed_line(&points, stroke, 4.0, 3.0));
}

/// Пустое место графика: щелчок берёт кривую под мышью или снимает выбор, двойной ставит ключ,
/// протяжка выделяет рамкой.
fn ground(
    ui: &Ui,
    plot: &Plot<'_>,
    (active, graph, others): (KeyframeParameter, &Graph, &[(KeyframeParameter, Graph)]),
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
) -> Response {
    let id = ui.make_persistent_id("curve-ground");
    let response = ui.interact(plot.area, id, Sense::click_and_drag());
    let kind = state.timeline.keys.curve;
    let context = plot.context;
    let reach = context.config.layout.curves.reach;
    let nearest = |plot: &Plot<'_>, graph: &Graph, pointer: Pos2| {
        height_under(graph, plot.seconds_at(pointer.x), kind)
            .is_some_and(|height| (plot.y(height) - pointer.y).abs() <= reach)
    };
    let pointer = response.interact_pointer_pos().or(response.hover_pos());
    let is_on_line = pointer.is_some_and(|pointer| nearest(plot, graph, pointer));
    if response.double_clicked() && !context.locked && is_on_line {
        if let Some(pointer) = pointer {
            add_key(plot, active, pointer, actions);
        }
    } else if response.clicked()
        && let Some(pointer) = pointer
    {
        let other = others.iter().find(|(_, graph)| {
            let own = Plot {
                scale: scale_of(graph, kind),
                ..*plot
            };
            !is_on_line && nearest(&own, graph, pointer)
        });
        match other {
            Some((parameter, _)) => state.timeline.keys.active = Some(*parameter),
            None => state.timeline.keys.clear_selection(),
        }
    }
    let origin = ui.input(|input| input.pointer.press_origin());
    if response.dragged()
        && let (Some(origin), Some(pointer)) = (origin, pointer)
    {
        let frame = Rect::from_two_pos(origin, pointer).intersect(plot.area);
        let theme = &context.config.theme;
        let painter = ui.painter_at(plot.area);
        painter.rect(
            frame,
            SMALL_RADIUS / 2.0,
            theme.accent.gamma_multiply(0.12),
            Stroke::new(1.0, theme.accent),
            StrokeKind::Inside,
        );
        let inside = graph.keys().iter().enumerate().filter(|(index, key)| {
            let at = key_place(plot, graph, *index, kind);
            at.is_some_and(|at| frame.contains(at)) && !key.at.is_negative()
        });
        let clip = context.clip.id();
        let chosen = inside.map(|(_, key)| KeyframeSelection {
            clip,
            parameter: active,
            at: key.at,
        });
        state.timeline.keys.select_all(chosen.collect());
    }
    response
}

/// Высота кривой в этот миг.
fn height_under(graph: &Graph, seconds: f64, kind: CurveKind) -> Option<f64> {
    let keys = graph.keys();
    let next = keys
        .iter()
        .position(|key| key.at.as_secs_f64() > seconds)
        .unwrap_or(keys.len());
    let still = |level: f64| match kind {
        CurveKind::Value => level,
        CurveKind::Speed => 0.0,
    };
    let Some(index) = next.checked_sub(1) else {
        return keys.first().map(|key| still(key.level));
    };
    if next == keys.len() {
        return keys.last().map(|key| still(key.level));
    }
    let (from, to) = (keys[index].at.as_secs_f64(), keys[next].at.as_secs_f64());
    let tip = graph.point(index, (seconds - from) / (to - from))?;
    Some(height_of(tip, kind))
}

/// Ставит ключ на саму кривую: ход не меняется.
fn add_key(
    plot: &Plot<'_>,
    parameter: KeyframeParameter,
    pointer: Pos2,
    actions: &mut Vec<TimelineAction>,
) {
    let context = plot.context;
    let clip = context.clip;
    let at = context.frame.time_at_screen_x(context.view, pointer.x);
    let whole = context.rate.nearest_frame_start(at.max(Time::ZERO));
    let local = clip.local_time(whole);
    if let Some(value) = clip.parameter_at(parameter, clip.key_on_timeline(local)) {
        let command = EditorCommand::SetClipKeyframe {
            clip: clip.id(),
            parameter,
            at: local,
            value,
        };
        actions.push(EditorAction::Command(command).into());
    }
}

/// Где на экране ключ. На графике скорости он стоит на скорости, с которой значение из него уходит,
/// а у последнего — с которой приходит.
fn key_place(plot: &Plot<'_>, graph: &Graph, index: usize, kind: CurveKind) -> Option<Pos2> {
    let key = graph.keys().get(index)?;
    let height = match kind {
        CurveKind::Value => key.level,
        CurveKind::Speed => {
            let leaving = graph.point(index, 0.0);
            let arriving = || graph.point(index.checked_sub(1)?, 1.0);
            leaving.or_else(arriving).map_or(0.0, |tip| tip.speed)
        }
    };
    Some(Pos2::new(plot.context.x_of(key.at), plot.y(height)))
}

fn keys(
    ui: &Ui,
    plot: &Plot<'_>,
    (active, graph): (KeyframeParameter, &Graph),
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
) {
    let context = plot.context;
    let theme = &context.config.theme;
    let clip = context.clip.id();
    let kind = state.timeline.keys.curve;
    let label = context.clip.parameter_label(active).unwrap_or_default();
    let painter = ui.painter_at(plot.area);
    for (index, key) in graph.keys().iter().enumerate() {
        let selection = KeyframeSelection {
            clip,
            parameter: active,
            at: key.at,
        };
        let held = state.timeline.keys.drag();
        let held = held.filter(|drag| drag.holds(selection));
        let address = held.map_or(key.at, |drag| drag.grabbed.at);
        let is_held = held.is_some();
        let Some(place) = key_place(plot, graph, index, kind) else {
            continue;
        };
        if !plot.area.expand(KEY_HALF).contains(place) && !is_held {
            continue;
        }
        let hit = Rect::from_center_size(place, Vec2::splat(KEY_HALF * 2.0));
        let id = ui.make_persistent_id(("curve-key", clip.value(), active, address.ticks()));
        let sense = if context.locked {
            Sense::click()
        } else {
            Sense::click_and_drag()
        };
        let response = ui.interact(hit, id, sense);
        response.widget_info(|| {
            let name = format!("Curve key: {label} at {:.2} s", key.at.as_secs_f64());
            WidgetInfo::labeled(WidgetType::Button, true, name)
        });
        let is_chosen = state.timeline.keys.is_selected(selection);
        let color = if is_chosen {
            theme.accent
        } else {
            theme.text_primary
        };
        paint_diamond(&painter, place, color, DiamondFill::Solid);
        if response.hovered() || is_held {
            let unit = context.clip.parameter_unit(active);
            let value = match graph.height() {
                Height::Steps => String::new(),
                _ => format!("  {}", told(key.level, unit, CurveKind::Value)),
            };
            let text = format!("{:.2}s{value}", key.at.as_secs_f64());
            tag(ui, plot, place, &text);
        }
        hand::pick(ui, &response, selection, state);
        let playhead = state.player.playhead();
        let menu = KeyMenu::of_key(context.clip, active, key.at, playhead);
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
        if response.drag_started() {
            state.timeline.keys.held_scale = Some(plot.scale);
        }
        let Some(drag) = hand::take(ui, &response, selection, state, actions, context) else {
            continue;
        };
        let origin = ui.input(|input| input.pointer.press_origin());
        let (Some(pointer), Some(origin)) = (response.interact_pointer_pos(), origin) else {
            continue;
        };
        let way = pointer - origin;
        // С Shift ключ едет только вдоль одной оси — той, куда рука ушла дальше.
        let is_locked = ui.input(|input| input.modifiers.shift);
        let (runs, rises) = if is_locked {
            (way.x.abs() >= way.y.abs(), way.x.abs() < way.y.abs())
        } else {
            (true, true)
        };
        let shift = if runs {
            let at = context.frame.time_at_screen_x(context.view, pointer.x);
            shift_to(context, &drag, at)
        } else {
            Default::default()
        };
        let can_rise = kind == CurveKind::Value && graph.height() == Height::Value;
        let raise = if rises && can_rise {
            raised(
                plot,
                graph,
                &drag.values,
                drag.grabbed.at,
                (origin, pointer),
            )
        } else {
            0.0
        };
        carry(&drag, shift, raise, state, actions, context);
    }
}

/// На сколько рука подняла ключ. Рядом с прежней высотой и с высотой другого ключа он прилипает.
fn raised(
    plot: &Plot<'_>,
    graph: &Graph,
    values: &[(Time, f32)],
    grabbed: Time,
    (origin, pointer): (Pos2, Pos2),
) -> f32 {
    let Some((_, own)) = values.iter().find(|(at, _)| *at == grabbed) else {
        return 0.0;
    };
    let own = f64::from(*own);
    let wanted = own + plot.height_at(pointer.y) - plot.height_at(origin.y);
    let magnet = plot.context.config.layout.curves.magnet;
    let is_near = |level: f64| (plot.y(level) - plot.y(wanted)).abs() <= magnet;
    if is_near(own) {
        return 0.0;
    }
    let held: Vec<f64> = values.iter().map(|(_, value)| f64::from(*value)).collect();
    let levels = graph.keys().iter().map(|key| key.level);
    let still = levels.filter(|level| !held.contains(level) && is_near(*level));
    let nearest = still.min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()));
    (nearest.unwrap_or(wanted) - own) as f32
}

/// Усы выбранных ключей.
fn handles(
    ui: &Ui,
    plot: &Plot<'_>,
    (active, graph): (KeyframeParameter, &Graph),
    state: &mut UiState,
    actions: &mut Vec<TimelineAction>,
) {
    let context = plot.context;
    let theme = &context.config.theme;
    let layout = &context.config.layout.curves;
    let clip = context.clip.id();
    let kind = state.timeline.keys.curve;
    let painter = ui.painter_at(plot.area);
    for (index, key) in graph.keys().iter().enumerate() {
        let selection = KeyframeSelection {
            clip,
            parameter: active,
            at: key.at,
        };
        if !state.timeline.keys.is_selected(selection) || context.locked {
            continue;
        }
        for side in Whisker::BOTH {
            let Some(tip) = graph.tip(index, side) else {
                continue;
            };
            let end = plot.at(tip, kind);
            let base = match kind {
                CurveKind::Value => Pos2::new(context.x_of(key.at), plot.y(key.level)),
                CurveKind::Speed => Pos2::new(context.x_of(key.at), end.y),
            };
            let hit = Rect::from_center_size(end, Vec2::splat(layout.reach * 2.0));
            let id = ("curve-handle", clip.value(), active, key.at.ticks(), side);
            let response = ui.interact(hit, ui.make_persistent_id(id), Sense::drag());
            let name = match side {
                Whisker::Arriving => "Curve handle in",
                Whisker::Leaving => "Curve handle out",
            };
            response.widget_info(|| WidgetInfo::labeled(WidgetType::DragValue, true, name));
            let is_held = response.hovered() || response.dragged();
            let color = if is_held {
                theme.accent
            } else {
                theme.text_primary
            };
            painter.line_segment([base, end], Stroke::new(1.0, theme.text_secondary));
            painter.circle_filled(end, layout.tip_radius, color);
            if response.drag_started() {
                state.timeline.keys.held_scale = Some(plot.scale);
                let is_smooth = graph.is_smooth_at(index);
                ui.data_mut(|kept| kept.insert_temp(response.id, is_smooth));
                actions.push(EditorAction::BeginGesture.into());
            }
            if response.dragged()
                && let Some(pointer) = response.interact_pointer_pos()
            {
                let modifiers = ui.input(|input| input.modifiers);
                let pull = pull_to(plot, graph, (index, side), pointer, kind, modifiers.shift);
                // Плавный ключ остаётся плавным: второй ус поворачивается следом. Alt ломает угол.
                let was_smooth = ui.data(|kept| kept.get_temp::<bool>(response.id));
                let other = if was_smooth == Some(true) && !modifiers.alt {
                    OtherHandle::Follows
                } else {
                    OtherHandle::Stays
                };
                let changed = graph.pulled(index, side, pull, other).into_iter();
                let parts = changed.map(|(at, easing)| EditorCommand::SetClipKeyframeEasing {
                    clip,
                    parameter: active,
                    at,
                    easing,
                });
                let group = EditorCommand::Group(parts.collect());
                actions.push(EditorAction::Preview(group).into());
            }
            if response.drag_stopped() {
                state.timeline.keys.held_scale = None;
                actions.push(EditorAction::CommitGesture.into());
            }
            response.on_hover_cursor(CursorIcon::Grab).on_hover_text(
                "Sideways: how long the easing lasts. Shift keeps the handle level, \
                 Alt moves it without the other one.",
            );
        }
    }
}

/// Куда рука ведёт ус. Рядом с ровным местом он ложится сам, а с Shift лежит всегда.
fn pull_to(
    plot: &Plot<'_>,
    graph: &Graph,
    (index, side): (usize, Whisker),
    pointer: Pos2,
    kind: CurveKind,
    is_level: bool,
) -> Pull {
    let magnet = plot.context.config.layout.curves.magnet;
    let seconds = plot.seconds_at(pointer.x);
    let settle = |level: f64| {
        let is_near = (plot.y(level) - pointer.y).abs() <= magnet;
        is_level || is_near
    };
    match kind {
        CurveKind::Value => {
            let own = graph.keys()[index].level;
            let level = if settle(own) {
                own
            } else {
                plot.height_at(pointer.y)
            };
            Pull::ToLevel { seconds, level }
        }
        CurveKind::Speed => {
            let kept = graph.tip(index, side).map_or(0.0, |tip| tip.speed);
            let speed = if is_level {
                kept
            } else if settle(0.0) {
                0.0
            } else {
                plot.height_at(pointer.y)
            };
            Pull::ToSpeed { seconds, speed }
        }
    }
}

/// Время и значение рядом с ключом.
fn tag(ui: &Ui, plot: &Plot<'_>, place: Pos2, text: &str) {
    let theme = &plot.context.config.theme;
    let painter = ui.painter_at(plot.area);
    let font = FontId::proportional(10.0);
    let written = painter.layout_no_wrap(text.to_owned(), font, theme.text_primary);
    let size = written.size() + Vec2::new(8.0, 4.0);
    // Над ключом, а у верхнего и правого края — с другой стороны.
    let left = (place.x + 8.0).min(plot.area.right() - size.x);
    let above = place.y - size.y - 6.0;
    let top = if above < plot.area.top() {
        place.y + 8.0
    } else {
        above
    };
    let frame = Rect::from_min_size(Pos2::new(left, top), size);
    painter.rect_filled(frame, SMALL_RADIUS, theme.panel_bg);
    painter.galley(frame.min + Vec2::new(4.0, 2.0), written, theme.text_primary);
}

/// Правый щелчок по кривой: плавность отрезка под мышью.
fn curve_menu(
    ground: &Response,
    plot: &Plot<'_>,
    active: KeyframeParameter,
    state: &UiState,
    actions: &mut Vec<TimelineAction>,
) {
    let context = plot.context;
    let place = egui::Id::new("curve-menu-moment");
    if ground.secondary_clicked()
        && let Some(pointer) = ground.interact_pointer_pos()
    {
        let seconds = plot.seconds_at(pointer.x).max(0.0);
        let local = Time::try_from_secs_f64(seconds).unwrap_or(Time::ZERO);
        ground.ctx.data_mut(|kept| kept.insert_temp(place, local));
    }
    let Some(local) = ground.ctx.data(|kept| kept.get_temp::<Time>(place)) else {
        return;
    };
    let playhead = state.player.playhead();
    let menu = KeyMenu::of_key(context.clip, active, local, playhead);
    if let Some(menu) = menu.filter(|_| !context.locked) {
        let menu = KeyMenu { key: None, ..menu };
        show_menu(menu, ground, MenuButton::Secondary, state, context, actions);
    }
}
