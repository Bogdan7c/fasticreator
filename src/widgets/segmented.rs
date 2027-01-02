//! Переключатель из соседних сегментов: выбран всегда ровно один.

use egui::{
    Align2, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
};

use crate::config::AppConfig;
use crate::theme::shape::{CONTROL_RADIUS, SMALL_RADIUS};
use crate::widgets::chrome::draw_focus_ring;
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};

pub const HEIGHT: f32 = 28.0;
/// Зазор между дорожкой и выбранным сегментом.
const INSET: f32 = 2.0;

/// Свободного места вокруг названия, чтобы соседние не слипались.
const LABEL_ROOM: f32 = 4.0;
const LABEL_SIZE: f32 = 12.0;

/// Радиус точки у сегмента, за которым что-то настроено.
const MARK_RADIUS: f32 = 2.0;

/// Есть ли за сегментом настройки, отличные от заводских.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    None,
    /// Точка рядом с названием.
    Changed,
}

/// Где стоит сегмент внутри дорожки: ряд сверху и отрезок по ширине.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    row: usize,
    left: f32,
    width: f32,
}

/// Делит ширину `room` между сегментами, которым нужно столько-то под название. Пока все названия помещаются в равные
/// доли, доли равные. Тесно одному — свободное делят поровну сверх нужного. Тесно всем — лишние уходят на следующий ряд:
/// названия не режутся и не налезают друг на друга.
fn arrange(needed: &[f32], room: f32) -> Vec<Place> {
    let equal = room / needed.len().max(1) as f32;
    if needed.iter().all(|needed| *needed <= equal) {
        let place = |index| Place {
            row: 0,
            left: equal * index as f32,
            width: equal,
        };
        return (0..needed.len()).map(place).collect();
    }
    let mut places = Vec::with_capacity(needed.len());
    let mut row = 0;
    while places.len() < needed.len() {
        let rest = &needed[places.len()..];
        // Сколько названий подряд входит в ряд; одно входит всегда.
        let mut taken = 0;
        let mut sum = 0.0;
        for needed in rest {
            if taken > 0 && sum + needed > room {
                break;
            }
            sum += needed;
            taken += 1;
        }
        let spare = (room - sum).max(0.0) / taken as f32;
        let mut left = 0.0;
        for needed in &rest[..taken] {
            let width = (needed + spare).min(room);
            places.push(Place { row, left, width });
            left += width;
        }
        row += 1;
    }
    places
}

/// Рисует сегменты во всю ширину места и записывает выбранный в `current`. Отвечает, по какому щёлкнули, — и тогда, когда
/// он уже был выбран.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    choices: &[(T, &str)],
    current: &mut T,
    config: &AppConfig,
) -> Option<T> {
    let choices = choices
        .iter()
        .map(|(value, label)| (*value, *label, Mark::None));
    segmented_with_marks(ui, &choices.collect::<Vec<_>>(), current, config)
}

/// То же, а настроенные сегменты отмечены точкой: видно, куда заглянуть.
pub fn segmented_with_marks<T: Copy + PartialEq>(
    ui: &mut Ui,
    choices: &[(T, &str, Mark)],
    current: &mut T,
    config: &AppConfig,
) -> Option<T> {
    let mut clicked = None;
    let theme = &config.theme;
    let font = FontId::proportional(LABEL_SIZE);
    let available = ui.available_width();
    let needed = choices.iter().map(|(_, label, _)| {
        let text = (*label).to_owned();
        let written = ui
            .painter()
            .layout_no_wrap(text, font.clone(), theme.text_primary);
        written.size().x + LABEL_ROOM
    });
    let places = arrange(&needed.collect::<Vec<_>>(), available - INSET * 2.0);
    let rows = places.last().map_or(1, |place| place.row + 1);
    let row_height = HEIGHT - INSET * 2.0;
    let size = Vec2::new(available, row_height * rows as f32 + INSET * 2.0);
    let (track, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(track, CONTROL_RADIUS, theme.field_bg);
    ui.painter().rect_stroke(
        track,
        CONTROL_RADIUS,
        Stroke::new(1.0, theme.field_border),
        StrokeKind::Inside,
    );
    let inner = track.shrink(INSET);
    // У соседних переключателей бывают одинаковые подписи. Без имени всего ряда один щелчок нажал бы обе кнопки.
    let row = choices.iter().map(|(_, label, _)| *label);
    let row = ui.id().with(("segments", row.collect::<Vec<_>>()));
    for ((value, label, mark), place) in choices.iter().zip(&places) {
        let top = inner.top() + row_height * place.row as f32;
        let rect = Rect::from_min_size(
            Pos2::new(inner.left() + place.left, top),
            Vec2::new(place.width, row_height),
        );
        let id = row.with(*label);
        let response = ui.interact(rect, id, Sense::click());
        if response.clicked() {
            *current = *value;
            clicked = Some(*value);
        }
        let selection = Selection::of(*current == *value);
        let state = ControlState::of(&response, selection, Availability::enabled());
        if selection.is_selected() {
            ui.painter()
                .rect_filled(rect, SMALL_RADIUS, theme.surface_selected);
        }
        let written = ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            *label,
            font.clone(),
            ControlStyle::tab_text(theme).text(state),
        );
        if *mark == Mark::Changed {
            let center = written.right_top() + Vec2::new(MARK_RADIUS * 2.0, MARK_RADIUS * 2.0);
            ui.painter()
                .circle_filled(center, MARK_RADIUS, theme.accent);
        }
        draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
        response.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::SelectableLabel,
                ui.is_enabled(),
                selection.is_selected(),
                *label,
            )
        });
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable as _};

    #[test]
    fn crowded_segments_take_what_they_need_and_go_to_a_new_row() {
        let lefts = |needed: &[f32], room| {
            let places = arrange(needed, room);
            let place = |place: &Place| (place.row, place.left, place.width);
            places.iter().map(place).collect::<Vec<_>>()
        };
        // Помещаются в равные доли.
        assert_eq!(
            lefts(&[20.0, 30.0], 80.0),
            [(0, 0.0, 40.0), (0, 40.0, 40.0)]
        );
        // Одному тесно в равной доле, но всем вместе просторно.
        assert_eq!(
            lefts(&[20.0, 50.0], 80.0),
            [(0, 0.0, 25.0), (0, 25.0, 55.0)]
        );
        // Не помещаются вместе: лишний уходит вниз и занимает свой ряд целиком.
        let three = lefts(&[30.0, 40.0, 60.0], 80.0);
        assert_eq!(three, [(0, 0.0, 35.0), (0, 35.0, 45.0), (1, 0.0, 80.0)]);
        // Название длиннее всего ряда не выходит за дорожку.
        assert_eq!(lefts(&[90.0], 80.0), [(0, 0.0, 80.0)]);
    }

    #[test]
    fn clicking_a_segment_selects_it() {
        let config = AppConfig::default();
        let choices = [(1, "First"), (2, "Second"), (3, "Third")];
        let draw = |ui: &mut Ui, (current, clicked): &mut (u8, Option<u8>)| {
            *clicked = segmented(ui, &choices, current, &config).or(*clicked);
        };
        let mut window = Harness::new_ui_state(draw, (1, None));
        // Щелчок по уже выбранному тоже отвечает: переспросить им можно.
        for (value, label) in [(3, "Third"), (2, "Second"), (2, "Second")] {
            window.state_mut().1 = None;
            window.get_by_label(label).click();
            window.run();
            assert_eq!(*window.state(), (value, Some(value)));
        }
    }

    #[test]
    fn a_click_reaches_only_its_own_row_when_labels_repeat() {
        let config = AppConfig::default();
        let draw = |ui: &mut Ui, (edge, tool): &mut (u8, u8)| {
            // Так же вложены ряды инспектора.
            ui.allocate_ui(Vec2::new(200.0, HEIGHT), |row| {
                segmented(row, &[(0, "Soft"), (1, "Hair")], edge, &config);
            });
            ui.allocate_ui(Vec2::new(200.0, HEIGHT), |row| {
                segmented(row, &[(0, "Off"), (1, "Hair")], tool, &config);
            });
        };
        let mut window = Harness::new_ui_state(draw, (0, 0));
        let lower = window.get_all_by_label("Hair").last().unwrap();
        lower.click();
        window.run();
        assert_eq!(*window.state(), (0, 1));
    }
}
