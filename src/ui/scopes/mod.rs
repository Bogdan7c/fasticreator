//! Цветовые приборы на экране: панель на месте библиотеки и маленький прибор поверх кадра.
//!
//! Здесь только рисование и просьбы. Сами приборы считает `app::scope_desk`.

mod graph;
/// То, что приборы кладут на кадр в просмотре.
mod on_picture;
/// Выделение мышью на приборе.
mod selection;
/// Цвет словами.
mod words;

pub(super) use on_picture::{PictureStage, PointerWords, plate, show_on_picture};

use crate::config::AppConfig;
use crate::state::scopes::{LostDetail, PictureReading, ScopePlace, ScopesState};
use crate::theme::fonts;
use crate::widgets::button::toggle_button;
use crate::widgets::control::Selection;
use crate::widgets::menu::{menu_header, menu_marked_row, menu_separator};
use crate::widgets::segmented::segmented;
use crate::workspace::scopes::{Measured, ScopeCount, ScopeKind, ScopeSettings, VectorZoom};
use egui::{
    Align, Color32, Label, Layout, Margin, Popup, Rect, RichText, Sense, Ui, UiBuilder, Vec2,
};
use graph::{Detail, Graph};
use media_engine::color_range::ColorRange;
use media_engine::scopes::FALSE_COLOR_STEPS;

/// Доля высоты верхнего прибора, когда под ним стоят ещё два.
const TOP_SHARE: f32 = 0.55;
const GAP: f32 = 8.0;
const TITLE_HEIGHT: f32 = 24.0;
/// В более низкой панели виден один прибор: два ряда нельзя было бы прочесть.
const TWO_ROWS_HEIGHT: f32 = 240.0;
const COUNT_WIDTH: f32 = 84.0;
/// Стрелка списка рядом с названием прибора.
const ARROW: Vec2 = Vec2::new(8.0, 8.0);
/// Меньшая доля кадра — отдельные блики, о них не предупреждают.
const NOTICEABLE_LOSS: f32 = 0.001;

/// Рисует панель. Отдаёт новую расстановку, если её изменили.
pub fn show(
    ui: &mut Ui,
    settings: ScopeSettings,
    state: &mut ScopesState,
    config: &AppConfig,
) -> Option<ScopeSettings> {
    let mut chosen = settings;
    egui::Frame::new()
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            header(ui, &mut chosen, state, config);
            if state.reading == PictureReading::FalseColor {
                false_color_legend(ui, config);
            }
            ui.add_space(4.0);
            if let Some(problem) = &state.shown.problem {
                ui.colored_label(config.theme.text_secondary, problem);
                return;
            }
            let area = ui.available_rect_before_wrap();
            for (index, cell) in cells(area, settings.count).into_iter().enumerate() {
                show_cell(ui, cell, index, &mut chosen, state, config);
            }
            // Место есть всегда: появись кнопка отдельной строкой, прибор уехал бы из-под руки.
            if let PictureReading::Range(range) = state.reading {
                let title = area.with_max_y(area.top() + TITLE_HEIGHT);
                offer_mask(ui, title, range, state, config);
            }
            ui.advance_cursor_after_rect(area);
        });
    (chosen != settings).then_some(chosen)
}

fn header(ui: &mut Ui, chosen: &mut ScopeSettings, state: &mut ScopesState, config: &AppConfig) {
    let size = Vec2::new(ui.available_width(), crate::widgets::segmented::HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        row.label(fonts::strong("Scopes", 12.5, config.theme.text_primary));
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            let size = Vec2::new(COUNT_WIDTH, crate::widgets::segmented::HEIGHT);
            right.allocate_ui(size, |place| {
                segmented(place, &ScopeCount::ALL, &mut chosen.count, config);
            });
            let is_on = Selection::of(state.reading == PictureReading::FalseColor);
            let button = toggle_button(right, "False color", is_on, config)
                .on_hover_text("Paint the picture by brightness to judge exposure");
            if button.clicked() {
                state.toggle_reading(PictureReading::FalseColor);
            }
            choose_measured(right, chosen, config);
        });
    });
}

/// Что изображают приборы: готовый кадр, он же без правки или одно место.
fn choose_measured(ui: &mut Ui, chosen: &mut ScopeSettings, config: &AppConfig) {
    let is_usual = chosen.measured == Measured::Result && !chosen.only_reach;
    let label = chosen.measured.short_label();
    let button = toggle_button(ui, label, Selection::of(!is_usual), config)
        .on_hover_text("Choose what the scopes measure");
    Popup::menu(&button).show(|menu| {
        menu_header(menu, "Measure", config);
        for measured in Measured::ALL {
            let is_current = chosen.measured == measured;
            if menu_marked_row(menu, measured.label(), is_current, config).clicked() {
                chosen.measured = measured;
            }
        }
        menu_separator(menu, config);
        let reach = "Only inside this correction";
        if menu_marked_row(menu, reach, chosen.only_reach, config).clicked() {
            chosen.only_reach = !chosen.only_reach;
        }
        let trace = "Dashed line before it";
        if menu_marked_row(menu, trace, chosen.trace_before, config).clicked() {
            chosen.trace_before = !chosen.trace_before;
        }
    });
}

/// Выделенное на приборе превращается в маску одной кнопкой справа в заголовке.
fn offer_mask(
    ui: &mut Ui,
    title: Rect,
    range: ColorRange,
    state: &mut ScopesState,
    config: &AppConfig,
) {
    let builder = UiBuilder::new()
        .id_salt("make-mask")
        .max_rect(title)
        .layout(Layout::right_to_left(Align::Center));
    ui.scope_builder(builder, |row| {
        let button = toggle_button(row, "Make mask", Selection::Normal, config)
            .on_hover_text("Correct only what is selected on the scope");
        if button.clicked() {
            state.mask_wish = Some(range);
        }
    });
}

/// Что означает каждая краска. Обычная яркость остаётся серой.
fn false_color_legend(ui: &mut Ui, config: &AppConfig) {
    ui.horizontal_wrapped(|row| {
        for step in FALSE_COLOR_STEPS {
            let [red, green, blue] = step.color.map(|channel| (channel * 255.0).round() as u8);
            let (swatch, _) = row.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            row.painter()
                .rect_filled(swatch, 2.0, Color32::from_rgb(red, green, blue));
            let text = RichText::new(step.name)
                .size(11.0)
                .color(config.theme.text_secondary);
            row.label(text);
        }
    });
}

/// Места приборов: первый во всю ширину, остальные под ним.
fn cells(area: Rect, count: ScopeCount) -> Vec<Rect> {
    if count == ScopeCount::One || area.height() < TWO_ROWS_HEIGHT {
        return vec![area];
    }
    let share = if count == ScopeCount::Two {
        0.5
    } else {
        TOP_SHARE
    };
    let split = area.top() + area.height() * share;
    let top = area.with_max_y(split - GAP / 2.0);
    let bottom = area.with_min_y(split + GAP / 2.0);
    if count == ScopeCount::Two {
        return vec![top, bottom];
    }
    let middle = bottom.center().x;
    let left = bottom.with_max_x(middle - GAP / 2.0);
    vec![top, left, bottom.with_min_x(middle + GAP / 2.0)]
}

/// Прибор со своим заголовком.
fn show_cell(
    ui: &mut Ui,
    cell: Rect,
    index: usize,
    chosen: &mut ScopeSettings,
    state: &mut ScopesState,
    config: &AppConfig,
) {
    let Some(kind) = chosen.kinds.get(index).copied() else {
        return;
    };
    let title = cell.with_max_y(cell.top() + TITLE_HEIGHT);
    let layout = Layout::left_to_right(Align::Center);
    let builder = UiBuilder::new()
        .id_salt(("scope-title", index))
        .max_rect(title)
        .layout(layout);
    ui.scope_builder(builder, |row| {
        choose_kind(row, index, kind, chosen, config);
        // Пока место выделено, на этом же месте стоит кнопка маски.
        if index == 0 && !matches!(state.reading, PictureReading::Range(_)) {
            row.with_layout(Layout::right_to_left(Align::Center), |right| {
                show_loss(right, state, config);
            });
        }
    });
    let graph = Graph {
        place: ScopePlace::Panel(index),
        kind,
        zoom: chosen.zoom.factor(),
        detail: Detail::Full,
    };
    graph::show(ui, cell.with_min_y(title.bottom()), &graph, state, config);
}

/// Название прибора — оно же список, из которого выбирают другой.
fn choose_kind(
    ui: &mut Ui,
    index: usize,
    kind: ScopeKind,
    chosen: &mut ScopeSettings,
    config: &AppConfig,
) {
    let text = RichText::new(kind.label())
        .size(12.0)
        .color(config.theme.text_primary);
    let title = ui
        .add(Label::new(text).selectable(false).sense(Sense::click()))
        .on_hover_text("Choose another scope");
    let (arrow, more) = ui.allocate_exact_size(ARROW, Sense::click());
    let tip = arrow.center() + Vec2::new(0.0, ARROW.y / 4.0);
    let half = Vec2::new(ARROW.x / 2.0, -ARROW.y / 2.0);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![tip, tip + half, tip + half * Vec2::new(-1.0, 1.0)],
        config.theme.text_secondary,
        egui::Stroke::NONE,
    ));
    let title = title | more;
    Popup::menu(&title).show(|menu| {
        menu_header(menu, "Scope", config);
        for choice in ScopeKind::ALL {
            if menu_marked_row(menu, choice.label(), choice == kind, config).clicked() {
                *chosen = chosen.with_kind(index, choice);
            }
        }
        if kind == ScopeKind::Vectorscope {
            menu_separator(menu, config);
            for zoom in VectorZoom::ALL {
                if menu_marked_row(menu, zoom.label(), chosen.zoom == zoom, config).clicked() {
                    chosen.zoom = zoom;
                }
            }
        }
    });
}

/// Предупреждение о потерянных деталях; по нажатию видно, где они.
fn show_loss(ui: &mut Ui, state: &mut ScopesState, config: &AppConfig) {
    let is_on = state.reading == PictureReading::Extremes;
    let Some(text) = state
        .shown
        .lost
        .and_then(describe_loss)
        // Включённый показ можно выключить, даже когда терять стало нечего.
        .or_else(|| is_on.then(|| "No lost detail".to_owned()))
    else {
        return;
    };
    let hint = "Show where the picture has no detail left";
    let button = toggle_button(ui, &text, Selection::of(is_on), config).on_hover_text(hint);
    if button.clicked() {
        state.toggle_reading(PictureReading::Extremes);
    }
}

fn describe_loss(lost: LostDetail) -> Option<String> {
    let part = |share: f32, name: &str| {
        (share >= NOTICEABLE_LOSS).then(|| {
            let percent = share * 100.0;
            if percent < 1.0 {
                format!("{percent:.1}% {name}")
            } else {
                format!("{percent:.0}% {name}")
            }
        })
    };
    let parts = [part(lost.burnt, "burnt out"), part(lost.crushed, "crushed")];
    let words: Vec<_> = parts.into_iter().flatten().collect();
    (!words.is_empty()).then(|| words.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_is_named_only_when_it_is_noticeable() {
        let lost = |burnt, crushed| describe_loss(LostDetail { burnt, crushed });
        assert_eq!(lost(0.0004, 0.0), None);
        assert_eq!(lost(0.021, 0.0).as_deref(), Some("2% burnt out"));
        assert_eq!(
            lost(0.004, 0.13).as_deref(),
            Some("0.4% burnt out · 13% crushed")
        );
    }

    /// В низкой панели остаётся один прибор, но читаемый.
    #[test]
    fn a_low_panel_shows_one_scope() {
        let area = |height| Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(360.0, height));
        assert_eq!(cells(area(180.0), ScopeCount::Three).len(), 1);
        let three = cells(area(480.0), ScopeCount::Three);
        assert_eq!(three.len(), 3);
        assert!(three.iter().all(|cell| area(480.0).contains_rect(*cell)));
        assert!(!three[1].intersects(three[2]) && !three[0].intersects(three[1]));
    }
}
