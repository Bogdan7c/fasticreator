//! Строка действий над списком библиотеки: ввоз файлов, фильтр, порядок и вид.

use crate::widgets::deed::LeadsTo as _;
use egui::{Align, Layout, Popup, Sense, Ui, Vec2};

use super::LibraryAction;
use crate::config::AppConfig;
use crate::library::{CardFilter, CardSort, CardView};
use crate::state::UiState;
use crate::theme::UNTINTED;
use crate::theme::shape::{ICON_BUTTON, SMALL_ICON, SMALL_RADIUS};
use crate::ui::notices;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::chrome::{draw_focus_ring, icon_button};
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};
use crate::widgets::icons::{IconKind, draw_icon};

/// Промежуток между кнопкой ввоза и настройками списка.
const GROUP_GAP: f32 = 8.0;
/// Промежуток между кнопками настроек.
const SETTING_GAP: f32 = 4.0;
/// Поле внутри кнопки с подписью.
const LABEL_INSET: f32 = 6.0;
/// Промежуток между значком и подписью.
const LABEL_GAP: f32 = 4.0;
/// Кегль подписи кнопки настроек.
const LABEL_SIZE: f32 = 11.5;

// Рисуем строку действий библиотеки: ввоз файлов, фильтр, порядок и вид списка.
//
// В узкой панели настройки списка не помещаются рядом с кнопкой ввоза и тогда уезжают на свой ряд:
// раньше они рисовались справа налево поверх неё.
pub(super) fn library_actions_row(
    // Место отрисовки строки.
    ui: &mut Ui,
    // Состояние интерфейса: запрос показа правится методами состояния.
    state: &mut UiState,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Доступен ли разбор файлов: без него ввоз файлов невозможен.
    analysis: Availability,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) {
    // Сколько места просят настройки списка: по этому решается, хватит ли им первого ряда.
    let settings_width = list_settings_width(ui, state);
    // Строка идёт слева направо: кнопка ввоза, затем настройки списка.
    let settings_fit = ui
        .horizontal(|row| {
            // Расстояние между группами строки.
            row.spacing_mut().item_spacing.x = GROUP_GAP;
            import_button(row, config, analysis, actions);
            // Остаток ряда меряется после кнопки: её ширину знает только она сама.
            let fits = row.available_width() >= settings_width;
            if fits {
                list_settings(row, state, config);
            }
            fits
        })
        .inner;
    if !settings_fit {
        ui.horizontal(|row| list_settings(row, state, config));
    }
}

/// Кнопка ввоза файлов.
fn import_button(
    ui: &mut Ui,
    config: &AppConfig,
    analysis: Availability,
    actions: &mut Vec<LibraryAction>,
) {
    // Ввоз файлов: кнопка выключается, если разбор недоступен, и объясняет причину.
    let import = labelled_button(
        ui,
        Some(IconKind::Plus),
        notices::LIBRARY_IMPORT_LABEL,
        ButtonLook::Contrast,
        analysis,
        config,
    );
    // Нажатие просит приложение открыть диалог выбора файлов.
    if import
        .leads_to(LibraryAction::ImportFiles.leads_to())
        .clicked()
    {
        // Диалог открывает приложение: панель не знает про системные окна.
        actions.push(LibraryAction::ImportFiles);
    }
}

/// Настройки списка, прижатые к правому краю ряда.
fn list_settings(ui: &mut Ui, state: &mut UiState, config: &AppConfig) {
    ui.with_layout(Layout::right_to_left(Align::Center), |right| {
        // Расстояние между кнопками настроек.
        right.spacing_mut().item_spacing.x = SETTING_GAP;
        // Вид списка: сетка или список. Кнопка действительно переключает вид.
        view_button(right, state, config);
        // Порядок карточек: меню с тремя вариантами.
        sort_button(right, state, config);
        // Фильтр по типу материала: меню с тремя вариантами.
        if state.library.tab.mixes_kinds() {
            filter_button(right, state, config);
        }
    });
}

/// Ширина настроек списка вместе с промежутками между ними. Надписи здесь только меряют: цвет ширины не меняет.
fn list_settings_width(ui: &Ui, state: &UiState) -> f32 {
    let sort = labelled_width(&label_galley(
        ui,
        state.library.query.sort.label(),
        UNTINTED,
    ));
    let filter = if state.library.tab.mixes_kinds() {
        let label = state.library.query.filter.label();
        SETTING_GAP + labelled_width(&label_galley(ui, label, UNTINTED))
    } else {
        0.0
    };
    ICON_BUTTON + SETTING_GAP + sort + filter
}

/// Подпись кнопки настроек: одна вёрстка и для замера, и для рисования.
fn label_galley(ui: &Ui, label: &str, ink: egui::Color32) -> std::sync::Arc<egui::Galley> {
    let font = egui::FontId::proportional(LABEL_SIZE);
    ui.painter().layout_no_wrap(label.to_owned(), font, ink)
}

/// Сколько займёт [`labelled_icon_button`] с такой подписью.
pub(super) fn labelled_icon_width(ui: &Ui, label: &str, config: &AppConfig) -> f32 {
    labelled_width(&label_galley(ui, label, config.theme.text_secondary))
}

/// Ширина кнопки со значком и подписью.
fn labelled_width(text: &egui::Galley) -> f32 {
    (LABEL_INSET * 2.0 + SMALL_ICON + LABEL_GAP + text.size().x).ceil()
}

// Рисуем кнопку вида списка и переключаем вид по нажатию.
fn view_button(
    // Место отрисовки кнопки.
    ui: &mut Ui,
    // Состояние интерфейса: вид списка живёт в нём.
    state: &mut UiState,
    // Конфиг темы.
    config: &AppConfig,
) {
    // Значок показывает текущий вид: сетка или список.
    let kind = match state.library.view() {
        // В сетке кнопка предлагает список.
        CardView::Grid => IconKind::List,
        // В списке кнопка предлагает сетку.
        CardView::List => IconKind::Grid,
    };
    // Значковая кнопка с подписью текущего действия.
    let response = icon_button(
        ui,
        ICON_BUTTON,
        kind,
        config.theme.text_secondary,
        Selection::Normal,
        notices::LIBRARY_VIEW_LABEL,
        config,
    );
    // Нажатие переключает вид списка.
    if response.clicked() {
        // Вид меняется только у состояния интерфейса: документ тут ни при чём.
        state.library.toggle_view();
    }
}

// Рисуем кнопку фильтра с меню выбора типа материала.
fn filter_button(
    // Место отрисовки кнопки.
    ui: &mut Ui,
    // Состояние интерфейса: фильтр живёт в нём.
    state: &mut UiState,
    // Конфиг темы.
    config: &AppConfig,
) {
    // Кнопка показывает подпись действующего фильтра: видно, что список сужен.
    let response = labelled_icon_button(
        ui,
        IconKind::Filter,
        state.library.query.filter.label(),
        config,
    );
    // Меню открывается нажатием и закрывается само.
    Popup::menu(&response).show(|menu| {
        // Перебираем варианты фильтра.
        for filter in CardFilter::ALL {
            // Отметка стоит у действующего варианта.
            let marked = state.library.query.filter == filter;
            // Строка меню с отметкой действующего фильтра.
            if crate::widgets::menu::menu_marked_row(menu, filter.label(), marked, config).clicked()
            {
                // Выбор меняет фильтр; выделение карточки адресовано значением и остаётся.
                state.library.set_filter(filter);
            }
        }
    });
}

// Рисуем кнопку порядка с меню выбора сортировки.
fn sort_button(
    // Место отрисовки кнопки.
    ui: &mut Ui,
    // Состояние интерфейса: порядок живёт в нём.
    state: &mut UiState,
    // Конфиг темы.
    config: &AppConfig,
) {
    // Кнопка показывает подпись действующего порядка.
    let response =
        labelled_icon_button(ui, IconKind::Sort, state.library.query.sort.label(), config);
    // Меню открывается нажатием и закрывается само.
    Popup::menu(&response).show(|menu| {
        // Перебираем варианты порядка.
        for sort in CardSort::ALL {
            // Отметка стоит у действующего варианта.
            let marked = state.library.query.sort == sort;
            // Строка меню с отметкой действующего порядка.
            if crate::widgets::menu::menu_marked_row(menu, sort.label(), marked, config).clicked() {
                // Выбор меняет порядок; выделение карточки остаётся прежним.
                state.library.set_sort(sort);
            }
        }
    });
}

/// Кнопка строки действий: значок и текущее значение, подложка только под курсором.
pub(super) fn labelled_icon_button(
    ui: &mut Ui,
    kind: IconKind,
    label: &str,
    config: &AppConfig,
) -> egui::Response {
    let theme = &config.theme;
    let text = label_galley(ui, label, theme.text_secondary);
    let width = labelled_width(&text);
    let response = crate::widgets::control::allocate_control(
        ui,
        Vec2::new(width, ICON_BUTTON),
        Sense::click(),
        Availability::enabled(),
    );
    let rect = response.rect;
    let painter = ui.painter_at(rect);
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    let style = ControlStyle::tool(theme);
    painter.rect_filled(rect, SMALL_RADIUS, style.fill(state));
    let icon = egui::Rect::from_center_size(
        egui::Pos2::new(
            rect.left() + LABEL_INSET + SMALL_ICON / 2.0,
            rect.center().y,
        ),
        Vec2::splat(SMALL_ICON),
    );
    let ink = style.text(state);
    draw_icon(&painter, icon, kind, ink);
    painter.galley_with_override_text_color(
        egui::Pos2::new(
            icon.right() + LABEL_GAP,
            rect.center().y - text.size().y / 2.0,
        ),
        text,
        ink,
    );
    draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
    crate::widgets::chrome::report_button_accessibility(&response, Availability::enabled(), label);
    response
}
