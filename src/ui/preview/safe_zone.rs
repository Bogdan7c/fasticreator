//! Что закроет площадка: рамка свободного места в кадре и выбор зоны.
use super::PreviewAction;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::number_field::parse_value;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::project::{FrameEdit, Project, SafeZone},
    widgets::menu::{MENU_WIDTH, menu_marked_row, menu_separator},
};
use egui::{Color32, DragValue, Rect, Shape, Stroke, Ui, pos2};

/// Насколько темнее место, которое закроет площадка.
const SHADE: f32 = 0.35;
const DASH: f32 = 6.0;
/// Числа стоят под словами строк меню.
const ROW_INSET: f32 = 6.0;
const EDGES: [&str; 4] = ["Left", "Top", "Right", "Bottom"];
/// Имя зоны, числа которой поменяли руками.
const CUSTOM: &str = "Custom";

/// Рамка свободного места поверх картинки. В файл она не попадает.
pub(super) fn show(ui: &Ui, frame: Rect, document: &Project, config: &AppConfig) {
    let Some(zone) = document.shown_zone() else {
        return;
    };
    let free = Rect::from_min_max(
        pos2(
            frame.left() + frame.width() * zone.left,
            frame.top() + frame.height() * zone.top,
        ),
        pos2(
            frame.right() - frame.width() * zone.right,
            frame.bottom() - frame.height() * zone.bottom,
        ),
    );
    let painter = ui.painter_at(frame);
    let covered = [
        frame.with_max_y(free.top()),
        frame.with_min_y(free.bottom()),
        Rect::from_x_y_ranges(frame.left()..=free.left(), free.y_range()),
        Rect::from_x_y_ranges(free.right()..=frame.right(), free.y_range()),
    ];
    for part in covered {
        painter.rect_filled(part, 0.0, Color32::from_black_alpha((SHADE * 255.0) as u8));
    }
    let corners = [
        free.left_top(),
        free.right_top(),
        free.right_bottom(),
        free.left_bottom(),
        free.left_top(),
    ];
    let line = Stroke::new(1.0, config.theme.accent);
    painter.extend(Shape::dashed_line(&corners, line, DASH, DASH));
}

/// Строки выбора зоны: готовые, никакой и края показанной в процентах.
pub(super) fn menu(
    menu: &mut Ui,
    document: &Project,
    presets: &[SafeZone],
    config: &AppConfig,
    actions: &mut Vec<PreviewAction>,
) {
    menu.set_width(MENU_WIDTH);
    let shown = document.shown_zone();
    let mut chosen = None;
    if menu_marked_row(menu, "No safe zone", shown.is_none(), config)
        .leads_to(&["format.set_zone"])
        .clicked()
    {
        chosen = Some(None);
    }
    for preset in presets {
        let is_shown = shown.is_some_and(|zone| zone.name == preset.name);
        if menu_marked_row(menu, &preset.name, is_shown, config)
            .leads_to(&["format.set_zone"])
            .clicked()
        {
            chosen = Some(Some(preset.clone()));
        }
    }
    if let Some(shown) = shown {
        menu_separator(menu, config);
        let mut zone = shown.clone();
        let edges = [
            &mut zone.left,
            &mut zone.top,
            &mut zone.right,
            &mut zone.bottom,
        ];
        for (edge, label) in edges.into_iter().zip(EDGES) {
            menu.horizontal(|line| {
                line.add_space(ROW_INSET);
                line.colored_label(config.theme.text_secondary, label);
                line.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right| {
                    right.add_space(ROW_INSET);
                    let mut percent = *edge * 100.0;
                    let field = DragValue::new(&mut percent)
                        .range(0.0..=80.0)
                        .max_decimals(1)
                        // Разбор общий с остальными числовыми полями.
                        .custom_parser(parse_value)
                        .suffix(" %");
                    if right.add(field).changed() {
                        *edge = percent / 100.0;
                    }
                });
            });
        }
        if zone != *shown && zone.is_sound() {
            CUSTOM.clone_into(&mut zone.name);
            chosen = Some(Some(zone));
        }
    }
    if let Some(zone) = chosen {
        let edit = FrameEdit::SetZone {
            format: document.worn_format().map(|format| format.id()),
            zone,
        };
        let command = EditorCommand::Frames(edit);
        actions.push(PreviewAction::Editor(Box::new(EditorAction::Command(
            command,
        ))));
    }
}
