//! Левая библиотека: вкладки с иконками, колонка источников и сетка миниатюр.

use eframe::egui::{Align, Align2, FontId, Layout, Sense, Ui, Vec2};

use crate::config::AppConfig;
use crate::model::library::{LibraryTab, LibrarySection, demo_cards};
use crate::state::UiState;
use crate::widgets::cards::frame_thumbnail;
use crate::widgets::chrome::{cyan_button, icon_button, search_field};
use crate::widgets::icons::{IconKind, draw_icon};

fn tab_button(
    ui: &mut Ui,
    tab: LibraryTab,
    width: f32,
    selected: bool,
    config: &AppConfig,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::click());
    let painter = ui.painter_at(rect);
    let color = if selected {
        config.theme.accent_teal
    } else if response.hovered() {
        config.theme.text_primary
    } else {
        config.theme.text_secondary
    };
    let square = eframe::egui::Rect::from_center_size(
        eframe::egui::Pos2::new(rect.center().x, rect.top() + 16.0),
        Vec2::new(18.0, 18.0),
    );
    draw_icon(&painter, square, IconKind::for_tab(tab), color);
    painter.text(
        eframe::egui::Pos2::new(rect.center().x, rect.top() + 30.0),
        Align2::CENTER_TOP,
        tab.label(),
        FontId::proportional(10.0),
        color,
    );
    response.on_hover_text(tab.label()).clicked()
}

fn section_button(
    ui: &mut Ui,
    label: &str,
    width: f32,
    selected: bool,
    config: &AppConfig,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect.shrink(2.0), 4.0, config.theme.card_bg);
    } else if response.hovered() {
        painter.rect_filled(rect.shrink(2.0), 4.0, config.theme.window_bg);
    }
    let color = if selected {
        config.theme.accent_teal
    } else {
        config.theme.text_primary
    };
    painter.text(
        eframe::egui::Pos2::new(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        color,
    );
    response.clicked()
}

pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
) {
    let tab_width = (ui.available_width() / 9.0).floor().max(44.0);
    ui.horizontal(|band| {
        band.spacing_mut().item_spacing.x = 0.0;
            for tab in LibraryTab::all() {
                let selected = state.library.tab == tab;
                if tab_button(band, tab, tab_width, selected, config) {
                    state.library.select_tab(tab);
                }
            }
    });
    ui.add_space(2.0);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 0.0;
        row.vertical(|column| {
            column.set_width(config.layout.icon_rail_width);
            column.add_space(6.0);
            for section in LibrarySection::all() {
                let selected = state.library.section == section;
                if section_button(
                    column,
                    section.label(),
                    config.layout.icon_rail_width,
                    selected,
                    config,
                ) {
                    state.library.select_section(section);
                }
            }
        });
        row.add_space(8.0);
        row.vertical(|content| {
            content.add_space(6.0);
            search_field(
                content,
                &mut state.library.search,
                "Search for file names, scenes, or dialogs",
                config,
            );
            content.add_space(8.0);
            content.horizontal(|row| {
                row.spacing_mut().item_spacing.x = 8.0;
                let _ = cyan_button(row, IconKind::Plus, "Import", config);
                row.with_layout(Layout::right_to_left(Align::Center), |right| {
                    right.spacing_mut().item_spacing.x = 4.0;
                    let _ = icon_button(
                        right,
                        22.0,
                        IconKind::Filter,
                        config.theme.text_secondary,
                        None,
                        "All",
                    );
                    right.colored_label(config.theme.text_secondary, "All");
                    let _ = icon_button(
                        right,
                        22.0,
                        IconKind::Sort,
                        config.theme.text_secondary,
                        None,
                        "Sort",
                    );
                    right.colored_label(config.theme.text_secondary, "Sort");
                    if icon_button(
                        right,
                        22.0,
                        if state.library.grid_columns == 1 {
                            IconKind::List
                        } else {
                            IconKind::Grid
                        },
                        config.theme.text_secondary,
                        None,
                        "Grid or list",
                    )
                    .clicked()
                    {
                        state.library.toggle_grid_view();
                    }
                });
            });
            content.add_space(8.0);
            content.colored_label(config.theme.text_secondary, "All");
            content.add_space(4.0);
            let all_cards = demo_cards(state.library.tab);
            let query = state.library.search.to_lowercase();
            let visible: Vec<usize> = all_cards
                .iter()
                .enumerate()
                .filter(|(_, card)| {
                    query.is_empty() || card.name.to_lowercase().contains(&query)
                })
                .map(|(index, _)| index)
                .collect();
            let columns = state.library.grid_columns.clamp(1, 3);
            eframe::egui::ScrollArea::vertical()
                .id_salt("library_grid")
                .show(content, |list| {
                    for row_indices in visible.chunks(columns) {
                        list.horizontal(|row| {
                            row.spacing_mut().item_spacing.x = 8.0;
                            let cell_width = ((row.available_width()
                                - 8.0 * (columns as f32 - 1.0))
                                / columns as f32)
                                .min(140.0)
                                .max(72.0);
                            for index in row_indices {
                                let card = &all_cards[*index];
                                row.vertical(|cell| {
                                    cell.set_width(cell_width);
                                    let selected = state.library.is_card_selected(*index);
                                    if frame_thumbnail(
                                        cell,
                                        cell_width,
                                        &card.duration,
                                        selected,
                                        config,
                                    )
                                    .clicked()
                                    {
                                        state.library.select_card(*index);
                                    }
                                    cell.add(
                                        eframe::egui::Label::new(
                                            eframe::egui::RichText::new(&card.name)
                                                .size(11.0)
                                                .color(config.theme.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                });
                            }
                        });
                        list.add_space(10.0);
                    }
                });
        });
    });
}
