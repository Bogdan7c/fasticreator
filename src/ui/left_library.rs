//! Левая библиотека: вкладки с иконками, колонка источников и сетка миниатюр.

use eframe::egui::{Align, Align2, FontId, Layout, Sense, Ui, Vec2, WidgetInfo, WidgetType};

use crate::config::AppConfig;
use crate::model::library::{AssetCard, LibrarySection, LibraryTab};
use crate::state::UiState;
use crate::widgets::cards::frame_thumbnail;
use crate::widgets::chrome::{cyan_button, draw_focus_ring, icon_button, search_field};
// Импортируем полосу с прокруткой: узкая панель не обрезает строку вкладок.
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::overflow::overflow_bar;

fn tab_button(
    ui: &mut Ui,
    tab: LibraryTab,
    width: f32,
    selection: Selection,
    config: &AppConfig,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Вкладка одной подписью: всё состояние несёт цвет текста.
    // Доступность полная: вкладки библиотеки панель не выключает.
    let state = ControlState::of(&response, selection, Availability::enabled());
    let color = ControlStyle::tab_text(&config.theme).text(state);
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
    // Кольцо клавиатурного фокуса: видно, на какую вкладку уйдёт ввод с клавиатуры.
    draw_focus_ring(ui, rect, 4.0, state, config);
    // Имя и выбранность вкладки нужны программе чтения с экрана.
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selection.is_selected(),
            tab.label(),
        )
    });
    response.on_hover_text(tab.label()).clicked()
}

fn section_button(
    ui: &mut Ui,
    label: &str,
    width: f32,
    selection: Selection,
    config: &AppConfig,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Строка списка: заливка и цвет подписи считаются из одного состояния.
    // Доступность полная: строки раздела панель не выключает.
    let state = ControlState::of(&response, selection, Availability::enabled());
    let style = ControlStyle::row(&config.theme);
    painter.rect_filled(rect.shrink(2.0), 4.0, style.fill(state));
    let color = style.text(state);
    painter.text(
        eframe::egui::Pos2::new(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        color,
    );
    // Кольцо клавиатурного фокуса обводит строку раздела.
    draw_focus_ring(ui, rect.shrink(2.0), 4.0, state, config);
    // Имя строки нужно программе чтения с экрана: значков рядом с ней нет.
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selection.is_selected(),
            label,
        )
    });
    response.clicked()
}

// Ключ прокрутки строки вкладок библиотеки.
const LIBRARY_TABS_STRIP: &str = "library_tabs";
// Высота строки вкладок библиотеки: её задаёт вид вкладки с иконкой и подписью.
const TAB_HEIGHT: f32 = 52.0;
// Наименьшая ширина вкладки: уже этого подпись не читается.
const MIN_TAB_WIDTH: f32 = 44.0;
// Наименьшая ширина карточки каталога.
const MIN_CELL_WIDTH: f32 = 72.0;
// Наибольшая ширина карточки: шире она выглядит растянутой.
const MAX_CELL_WIDTH: f32 = 140.0;
// Промежуток между карточками в ряду.
const GRID_GAP: f32 = 8.0;
// Отступ между рядами карточек.
const GRID_ROW_GAP: f32 = 10.0;

// Считаем, сколько колонок карточек помещается в полосу.
// Выбор пользователя (список или сетка) остаётся верхней границей: больше трёх колонок нет.
fn fitting_columns(requested: usize, width: f32) -> usize {
    // Начинаем с выбора пользователя и уменьшаем, пока карточки не станут слишком узкими.
    let mut columns = requested.clamp(1, 3);
    // Проверяем каждое уменьшение по настоящей ширине карточки.
    while columns > 1 && share_of_width(width, columns) < MIN_CELL_WIDTH {
        // На одну колонку меньше.
        columns -= 1;
    }
    // Отдаём число колонок, которое действительно помещается.
    columns
}

// Делим ширину полосы между колонками: промежутки отнимаем, остаток делим поровну.
// Нижнего предела здесь нет: именно по этому числу видно, помещается ли ряд.
fn share_of_width(width: f32, columns: usize) -> f32 {
    // Промежутки между колонками.
    let gaps = GRID_GAP * (columns as f32 - 1.0);
    // Остаток ширины на одну карточку.
    (width - gaps) / columns as f32
}

// Считаем ширину карточки для показа: не уже читаемой и не шире приятной.
fn cell_width_for(width: f32, columns: usize) -> f32 {
    // Держим ширину карточки в читаемых пределах.
    share_of_width(width, columns).clamp(MIN_CELL_WIDTH, MAX_CELL_WIDTH)
}

// Рисуем панель библиотеки: карточки приходят от владельца каталога, панель их не создаёт.
pub fn show(ui: &mut Ui, state: &mut UiState, config: &AppConfig, cards: &[AssetCard]) {
    // Ширина строки вкладок: по ней вкладки делят место, а при нехватке ширины строка прокручивается.
    let tabs_width = ui.available_width();
    // Вкладки делят ширину панели, но не становятся уже читаемой подписи.
    let tab_count = LibraryTab::all().len() as f32;
    // Ширина одной вкладки: доля строки, но не меньше читаемой.
    let tab_width = (tabs_width / tab_count).floor().max(MIN_TAB_WIDTH);
    // Строка вкладок не переносится: при узкой панели она прокручивается.
    overflow_bar(
        ui,
        LIBRARY_TABS_STRIP,
        Vec2::new(tabs_width, TAB_HEIGHT),
        |band| {
            // Вкладки стоят вплотную друг к другу.
            band.spacing_mut().item_spacing.x = 0.0;
            for tab in LibraryTab::all() {
                // Отметка вкладки приходит из состояния библиотеки.
                let selection = Selection::of(state.library.tab == tab);
                if tab_button(band, tab, tab_width, selection, config) {
                    state.library.select_tab(tab);
                }
            }
        },
    );
    ui.add_space(2.0);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 0.0;
        row.vertical(|column| {
            column.set_width(config.layout.icon_rail_width);
            column.add_space(6.0);
            for section in LibrarySection::all() {
                // Отметка раздела приходит из состояния библиотеки.
                let selection = Selection::of(state.library.section == section);
                if section_button(
                    column,
                    section.label(),
                    config.layout.icon_rail_width,
                    selection,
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
                        Selection::Normal,
                        "All",
                        config,
                    );
                    right.colored_label(config.theme.text_secondary, "All");
                    let _ = icon_button(
                        right,
                        22.0,
                        IconKind::Sort,
                        config.theme.text_secondary,
                        Selection::Normal,
                        "Sort",
                        config,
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
                        Selection::Normal,
                        "Grid or list",
                        config,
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
            // Карточки пришли параметром: в отрисовке демо-данные не создаются.
            let all_cards = cards;
            let query = state.library.search.to_lowercase();
            let visible: Vec<usize> = all_cards
                .iter()
                .enumerate()
                .filter(|(_, card)| query.is_empty() || card.name.to_lowercase().contains(&query))
                .map(|(index, _)| index)
                .collect();
            // Сколько колонок помещается: на узкой панели карточек в ряду меньше.
            // Иначе ряд вылезал бы за край панели и карточки становились бы недоступными.
            let columns = fitting_columns(state.library.grid_columns, content.available_width());
            // Ширина карточки: остаток ширины панели после промежутков между колонками.
            let cell_width = cell_width_for(content.available_width(), columns);
            eframe::egui::ScrollArea::vertical()
                .id_salt("library_grid")
                .show(content, |list| {
                    for row_indices in visible.chunks(columns) {
                        list.horizontal(|row| {
                            row.spacing_mut().item_spacing.x = GRID_GAP;
                            for index in row_indices {
                                let card = &all_cards[*index];
                                row.vertical(|cell| {
                                    cell.set_width(cell_width);
                                    // Отметка карточки приходит из состояния библиотеки.
                                    let selection =
                                        Selection::of(state.library.is_card_selected(*index));
                                    if frame_thumbnail(
                                        cell,
                                        cell_width,
                                        &card.duration,
                                        selection,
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
                        list.add_space(GRID_ROW_GAP);
                    }
                });
        });
    });
}

// Тесты сетки каталога: узкая панель показывает меньше колонок и не обрезает карточки.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;

    // Проверяем, что число колонок уменьшается вместе с шириной панели.
    #[test]
    fn narrow_panel_shows_fewer_columns() {
        // Широкая панель вмещает выбранные пользователем три колонки.
        assert_eq!(fitting_columns(3, 520.0), 3);
        // Средняя панель вмещает две.
        assert_eq!(fitting_columns(3, 200.0), 2);
        // Узкая панель вмещает одну.
        assert_eq!(fitting_columns(3, 120.0), 1);
        // Выбор «список» остаётся одной колонкой при любой ширине.
        assert_eq!(fitting_columns(1, 520.0), 1);
    }

    // Проверяем, что ряд карточек не вылезает за полосу панели.
    #[test]
    fn card_rows_fit_the_panel() {
        // Перебираем ширины полосы от узкой до широкой.
        for width in [80.0, 120.0, 200.0, 320.0, 520.0, 600.0] {
            // Считаем, сколько колонок помещается.
            let columns = fitting_columns(3, width);
            // Считаем ширину карточки для этого числа колонок.
            let cell = cell_width_for(width, columns);
            // Ширина ряда: карточки и промежутки между ними.
            let row = cell * columns as f32 + GRID_GAP * (columns as f32 - 1.0);
            // Ряд помещается в полосу; единственная карточка может быть шире узкой полосы,
            // потому что карточка уже читаемой ширины не бывает.
            assert!(
                row <= width + 0.01 || (columns == 1 && cell <= MIN_CELL_WIDTH + 0.01),
                "полоса {width}: {columns} колонок по {cell}",
            );
        }
    }
}
