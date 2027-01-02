//! Верхняя шапка: меню File, состояние сохранения, имя проекта, меню Layout и кнопки окна.
//!
//! Шапка ничего не решает сама: она рисует состояние, которое посчитал владелец документа,
//! и возвращает действия приложению. Поэтому закрытие окна из шапки — это просьба,
//! а не команда: приложение сначала спросит про несохранённые правки.
//!
//! Шапка — единственная зона, которая обязана оставаться доступной всегда. У правого края
//! закреплены меню компоновки, кнопки окна и второстепенные кнопки: именно они возвращают
//! управление, если окно узкое или панель утянута. Имя проекта, логотип, меню File и подпись
//! сохранности живут в прокручиваемой полосе: при узком окне они отъезжают, но остаются
//! доступными прокруткой.
//!
//! Перемещение окна начинается только там, где под курсором нет контрола: иначе нажатие
//! на кнопку с небольшим сдвигом мыши уезжало бы вместе с окном.

// Импортируем путь файла проекта: подсказка показывает, где лежит проект.
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deadline::wake_after;
use crate::widgets::deed::LeadsTo as _;
use std::path::Path;
// Импортируем системное время: подсказка показывает, когда проект был записан.
use std::time::SystemTime;

use egui::{
    Align, Align2, Id, Layout, PointerButton, Pos2, Rangef, Rect, Response, Sense, Ui, UiBuilder,
    Vec2,
};
use protocol::Variant;

use crate::config::AppConfig;
// Импортируем состояние сохранности: шапка показывает его словами из notices.
use crate::editor::SaveState;
use crate::project_file::FileTrouble;
use crate::state::UiState;
// Импортируем настройки рабочего пространства: меню Layout показывает их текущие значения.
use crate::workspace::{WindowMemory, WorkspaceAction, WorkspaceSettings};
// Импортируем меню файла, меню компоновки и надписи: тексты живут в notices.
use crate::ui::{
    file_menu, layout_menu, notices,
    variants::{VariantWish, menu as variant_menu},
};
// Импортируем кнопки шапки.
use crate::theme::fonts;
use crate::theme::shape::BUTTON_HEIGHT;
use crate::widgets::button::{ButtonLook, labelled_button, list_width};
use crate::widgets::chrome::{icon_button, logo};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
// Импортируем полосу с закреплённым правым блоком.
use crate::widgets::overflow::bar_with_pinned_right;

// Размер значковых кнопок окна.
const BUTTON_SIZE: f32 = BUTTON_HEIGHT;
// Отступ закреплённого блока от правого края окна: он же выводит кнопки из полосы захвата кромки.
const PINNED_INSET: f32 = 8.0;
// Расстояние между кнопками внутри групп.
const ITEM_SPACING: f32 = 4.0;
// Отступ между кнопками окна и меню компоновки.
const GROUP_GAP: f32 = 6.0;
/// Размер имени проекта и расстояние от него до кнопки с веткой.
const NAME_SIZE: f32 = 13.0;
const NAME_GAP: f32 = 10.0;
// Начальная догадка ширины закреплённого блока: по ней рисуется самый первый кадр.
// Догадка с запасом: слишком узкая на первом кадре сдвинула бы кнопки влево.
const PINNED_WIDTH_GUESS: f32 = 420.0;

// Всё, что шапка знает о файле проекта.
pub struct FileStatus<'a> {
    // Состояние сохранности документа: его считает владелец документа, а не часы кадра.
    pub save: SaveState,
    /// В файл не записать: его изменили снаружи, или он открыт ещё где-то.
    pub trouble: Option<FileTrouble>,
    /// Работы нет ни в файле, ни в надёжной копии.
    pub is_homeless: bool,
    // Путь файла проекта, если он известен.
    pub location: Option<&'a Path>,
    // Время последней успешной записи, если оно известно.
    pub saved_at: Option<SystemTime>,
    // Включено ли автоматическое сохранение.
    pub autosave: bool,
    /// Проекты для `Open recent`.
    pub recent: &'a [std::path::PathBuf],
    /// Ветки проекта, главная первой: кнопка с ними видна, когда их больше одной.
    pub variants: &'a [Variant],
}

// Что шапка просит у приложения.
#[derive(Debug, Clone, PartialEq)]
pub enum TopBarAction {
    // Выбранный пункт меню File.
    File(file_menu::FileMenuChoice),
    /// Просьба из списка веток.
    Variant(VariantWish),
    // Открыть диалог export: шапка не знает ни параметров, ни provider capabilities.
    OpenExport,
    /// Спросить, что делать с файлом, в который не записать.
    AskAboutFile,
    // Открыть модальную таблицу реально подключённых shortcut-ов.
    OpenShortcuts,
    // Выбранное действие меню Layout: панели, масштаб интерфейса и возврат компоновки.
    Layout(WorkspaceAction),
    // Просьба закрыть окно: приложение сначала спросит про несохранённые правки.
    RequestClose,
    // Развернуть или вернуть окно: состоянием окна распоряжается приложение.
    ToggleMaximize,
    // Свернуть окно.
    Minimize,
    // Начать перемещение окна: шапка не тянет окно сама, а просит приложение.
    MoveWindow,
}

pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    // Настройки рабочего пространства: их показывает меню Layout.
    workspace: &WorkspaceSettings,
    // Каким оставили окно: видимость панелей показывает то же меню.
    memory: &WindowMemory,
    // Состояние файла проекта: подпись сохранения и содержимое меню File.
    file: FileStatus<'_>,
) -> Vec<TopBarAction> {
    // Действия шапки за этот кадр.
    let mut actions = Vec::new();
    // Полный прямоугольник шапки: от него отсчитываются зоны.
    let full = ui.max_rect();
    // Перемещение окна начинается по всей шапке: закреплённые кнопки отменяют его сами.
    let titlebar_response = ui.interact(full, Id::new("window_titlebar"), Sense::click_and_drag());
    // Отклики контролов шапки: по ним видно, что под курсором кнопка, а не свободное место.
    let mut controls: Vec<Response> = Vec::new();
    // Подпись о беде с файлом: на неё нажимают.
    let mut file_trouble = None;
    // Делим шапку на прокручиваемую полосу и закреплённый блок у правого края.
    let (strip_choice, (button_responses, layout_choice), free) = bar_with_pinned_right(
        // Место отрисовки: вся шапка.
        ui,
        // Постоянный ключ полосы: он помнит прокрутку и измеренную ширину блока.
        "top_bar",
        // Размер шапки.
        full.size(),
        // Догадка ширины закреплённого блока для первого кадра.
        PINNED_WIDTH_GUESS,
        // Рисуем обе части шапки: прокручиваемую слева и закреплённую справа.
        |row, pinned| {
            // Шаг между элементами прокручиваемой части.
            row.spacing_mut().item_spacing.x = ITEM_SPACING;
            // Логотип приложения.
            row.add_space(PINNED_INSET);
            logo(row, config);
            row.add_space(GROUP_GAP);
            // Меню File: New, Open, Save, Save As и автоматическое сохранение.
            let menu = file_menu::show(row, config, file.autosave, file.recent, file.location);
            let label = file_label(row, config, &file);
            if file.trouble.is_some() {
                file_trouble = Some(label.clone());
            }
            // Пока подсказка открыта, время «сколько прошло» должно обновляться.
            if label.hovered() {
                // Считаем подсказку в этом кадре: время записи показывается как «сколько прошло».
                label.on_hover_text(match file.is_homeless {
                    true => notices::NO_SAFETY_COPY_HINT.to_owned(),
                    false => notices::save_hint(file.location, file.saved_at),
                });
                // Обновляем подпись раз в секунду: чаще незачем.
                wake_after(row.ctx(), std::time::Duration::from_secs(1));
            }
            // Закреплённый блок: второстепенные кнопки, меню компоновки и кнопки окна.
            // Шаг между элементами закреплённого блока.
            pinned.spacing_mut().item_spacing.x = ITEM_SPACING;
            // Отступ от правого края: он же выводит кнопки из полосы захвата кромки окна.
            pinned.add_space(PINNED_INSET);
            // Кнопка закрытия окна: в раскладке справа налево она встаёт у самого края.
            let close = icon_button(
                pinned,
                BUTTON_SIZE,
                IconKind::Close,
                config.theme.text_primary,
                Selection::Normal,
                "Close",
                config,
            );
            // Кнопка разворота окна.
            let maximize = icon_button(
                pinned,
                BUTTON_SIZE,
                IconKind::Maximize,
                config.theme.text_secondary,
                Selection::Normal,
                "Maximize",
                config,
            );
            // Кнопка сворачивания окна.
            let minimize = icon_button(
                pinned,
                BUTTON_SIZE,
                IconKind::Minimize,
                config.theme.text_secondary,
                Selection::Normal,
                "Minimize",
                config,
            );
            // Отделяем кнопки окна от остальных кнопок шапки.
            pinned.add_space(GROUP_GAP);
            // Кнопка выгрузки результата.
            let export = labelled_button(
                pinned,
                Some(IconKind::Export),
                "Export",
                ButtonLook::Accent,
                Availability::enabled(),
                config,
            )
            .leads_to(&["export.video"]);
            // Кнопка списка сочетаний клавиш.
            let shortcuts = labelled_button(
                pinned,
                Some(IconKind::Keyboard),
                "Shortcuts",
                ButtonLook::Raised,
                Availability::enabled(),
                config,
            );
            // Меню компоновки: видимость панелей, масштаб интерфейса и возврат компоновки.
            // Оно закреплено: если панель скрыта или утянута, вернуть компоновку должно быть можно.
            let layout = layout_menu::show(pinned, config, workspace, memory);
            // Место между полосой и закреплённым блоком: в нём стоит имя проекта.
            let free = Rangef::new(row.min_rect().right(), pinned.min_rect().left());
            // Отдаём выбор меню File, отклики кнопок и выбор меню компоновки.
            (
                menu,
                ([close, maximize, minimize, export, shortcuts], layout),
                free,
            )
        },
    );
    let (variants, wish) = name_and_variants(ui, state, config, file.variants, (full, free));
    controls.extend(variants);
    actions.extend(wish.map(TopBarAction::Variant));
    // Выбор пункта меню File исполняет приложение: шапка только сообщает решение.
    if let Some(choice) = strip_choice {
        // Запоминаем выбранный пункт.
        actions.push(TopBarAction::File(choice));
    }
    if let Some(label) = file_trouble {
        if label.clicked() {
            actions.push(TopBarAction::AskAboutFile);
        }
        controls.push(label);
    }
    // Закрытие окна проходит через приложение: оно спросит про несохранённые правки.
    let [close, maximize, minimize, export, shortcuts] = &button_responses;
    if close.clicked() {
        // Просьба закрыть окно.
        actions.push(TopBarAction::RequestClose);
    }
    // Разворот окна выполняет приложение: панель не знает состояния окна.
    if maximize.clicked() {
        // Просьба развернуть или вернуть окно.
        actions.push(TopBarAction::ToggleMaximize);
    }
    // Сворачивание окна выполняет приложение.
    if minimize.clicked() {
        // Просьба свернуть окно.
        actions.push(TopBarAction::Minimize);
    }
    // Export открывает только диалог параметров: запуск решает владелец приложения после проверки.
    if export.clicked() {
        actions.push(TopBarAction::OpenExport);
    }
    // Справка — самостоятельный modal: шапка не хранит его состояние.
    if shortcuts.clicked() {
        actions.push(TopBarAction::OpenShortcuts);
    }
    // Действие меню компоновки исполняет приложение.
    if let Some(action) = layout_choice {
        // Запоминаем выбранное действие.
        actions.push(TopBarAction::Layout(action));
    }
    // Отклики всех контролов шапки: они отделяют кнопку от свободного места.
    controls.extend(button_responses);
    // Смотрим, стоит ли курсор на контроле шапки.
    let pointer_on_control = controls
        .iter()
        .any(|control| control.hovered() || control.is_pointer_button_down_on());
    // Перемещение окна начинается только на свободном месте шапки.
    if !pointer_on_control && titlebar_response.drag_started_by(PointerButton::Primary) {
        // Просьбу о перемещении исполняет приложение.
        actions.push(TopBarAction::MoveWindow);
    }
    // Двойной щелчок по свободному месту шапки разворачивает окно, как в системной рамке.
    if !pointer_on_control && titlebar_response.was_double_clicked() {
        // Просьба развернуть или вернуть окно.
        actions.push(TopBarAction::ToggleMaximize);
    }
    // Отдаём действия приложению.
    actions
}

/// Имя проекта посередине шапки, а рядом — кнопка с веткой, если веток несколько. В узком окне они съезжают в свободное место,
/// и имя уступает кнопке.
fn name_and_variants(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    variants: &[Variant],
    (full, free): (Rect, Rangef),
) -> (Option<Response>, Option<VariantWish>) {
    let name = state.project_name.clone();
    let has_button = variant_menu::is_needed(variants);
    let button = if has_button {
        let shown = variants.iter().find(|own| own.is_chosen);
        let shown = shown.map_or(crate::ui::variants::MAIN, crate::ui::variants::name_of);
        let label = variant_menu::shortened(ui, shown, config.layout.variants.button_text);
        list_width(ui, &label) + NAME_GAP
    } else {
        0.0
    };
    let ink = config.theme.text_primary;
    let room = (free.span() - button - 2.0 * GROUP_GAP).max(0.0);
    let mut width = fonts::strong_width(ui.painter(), &name, NAME_SIZE);
    let mut label = name;
    if width > room {
        label = variant_menu::shortened(ui, &label, room);
        width = fonts::strong_width(ui.painter(), &label, NAME_SIZE).min(room);
    }
    let whole = width + button;
    let middle = full.center().x;
    let least = free.min + GROUP_GAP;
    let most = (free.max - GROUP_GAP - whole).max(least);
    let left = (middle - whole / 2.0).clamp(least, most);
    let center = Pos2::new(left + width / 2.0, full.center().y);
    fonts::paint_strong(
        ui.painter(),
        center,
        Align2::CENTER_CENTER,
        &label,
        NAME_SIZE,
        ink,
    );
    if !has_button {
        return (None, None);
    }
    let corner = Pos2::new(left + width + NAME_GAP, full.top());
    let place = Rect::from_min_size(corner, Vec2::new(button, full.height()));
    let line = Layout::left_to_right(Align::Center);
    let mut place = ui.new_child(UiBuilder::new().max_rect(place).layout(line));
    let (button, wish) = variant_menu::show(&mut place, config, variants, &mut state.variants);
    (Some(button), wish)
}

/// Подпись говорит правду о проекте: файла ещё нет, есть правки или он записан. Если в файл не записать, она говорит об этом, пока
/// беда не пройдёт, и по щелчку спрашивают, что делать. Негде держать и страховочную копию — здесь стоит и это, сколько бы времени ни прошло: вылет стоил бы всей работы.
fn file_label(row: &mut Ui, config: &AppConfig, file: &FileStatus<'_>) -> Response {
    let with_risk = |words: &str| match file.is_homeless {
        true => format!("{words}, {}", notices::NO_SAFETY_COPY_STATE),
        false => words.to_owned(),
    };
    let Some(trouble) = file.trouble else {
        let ink = match file.is_homeless {
            true => config.theme.accent,
            false => config.theme.text_secondary,
        };
        return row.colored_label(ink, with_risk(notices::save_state_label(file.save)));
    };
    let words = egui::RichText::new(with_risk(notices::file_trouble_label(trouble)));
    let label = egui::Label::new(words.color(config.theme.accent)).sense(Sense::click());
    row.add(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

// Тесты шапки: кнопка закрытия нажимается, а перетаскивание окна начинается отдельно от кнопок.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем типы кадра без окна и события мыши.
    use egui::{
        Align, Context, Event, Layout, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2,
        ViewportCommand, ViewportId,
    };

    // Размер проверяемого окна совпадает с типовым окном редактора.
    const WINDOW: Vec2 = Vec2::new(1200.0, 640.0);
    // Высота шапки берётся из геометрии по умолчанию.
    const BAR_HEIGHT: f32 = 36.0;
    // Расстояние от правого края до центра кнопки закрытия: отступ блока плюс половина кнопки.
    const CLOSE_INSET: f32 = PINNED_INSET + BUTTON_SIZE / 2.0;

    // Собираем ввод кадра шапки: экран нужного размера и события мыши.
    fn input_with(events: Vec<Event>) -> RawInput {
        // Экран начинается в нуле и совпадает по размеру с проверяемым окном.
        RawInput {
            // Размер проверяемого окна.
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            // Время кадра: по нему egui разбирает нажатие.
            time: Some(0.0),
            // События мыши.
            events,
            // Окно в фокусе.
            focused: true,
            // Остальной ввод пуст.
            ..RawInput::default()
        }
    }

    // Прогоняем кадр шапки и собираем действия, которые она вернула.
    fn actions_of(context: &Context, events: Vec<Event>) -> Vec<TopBarAction> {
        // Состояние интерфейса: шапке нужно имя проекта.
        let mut state = UiState::with_project_name("Test".to_string());
        // Настройки рабочего пространства: их показывает меню компоновки.
        let workspace = WorkspaceSettings::default();
        let memory = WindowMemory::default();
        // Действия шапки заполняются внутри кадра.
        let mut actions = Vec::new();
        // Рисуем кадр шапки так же, как это делает панель.
        let mut output = context.run_ui(input_with(events), |ui| {
            // Отводим под шапку её высоту.
            ui.allocate_ui_with_layout(
                // Размер шапки.
                Vec2::new(WINDOW.x, BAR_HEIGHT),
                // Элементы шапки идут внутри её прямоугольника.
                Layout::left_to_right(Align::Center),
                // Рисуем саму шапку.
                |bar| {
                    // Состояние файла: проекта ещё не сохраняли.
                    let file = FileStatus {
                        // Документ ещё не записан.
                        save: SaveState::NeverSaved,
                        trouble: None,
                        is_homeless: false,
                        // Пути к файлу нет.
                        location: None,
                        // Времени записи нет.
                        saved_at: None,
                        // Автоматическое сохранение выключено.
                        autosave: false,
                        recent: &[],
                        variants: &[],
                    };
                    // Запоминаем действия кадра.
                    actions = show(
                        // Место отрисовки.
                        bar,
                        // Состояние интерфейса.
                        &mut state,
                        // Конфиг темы и размеров.
                        &AppConfig::default(),
                        // Настройки рабочего пространства.
                        &workspace,
                        &memory,
                        // Состояние файла проекта.
                        file,
                    );
                },
            );
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        output.textures_delta.clear();
        // Собираем команды окна за кадр: смена темы не в счёт, а управление окном — в счёт.
        let commands = output
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|viewport| viewport.commands.clone())
            .unwrap_or_default();
        // Шапка не имеет права двигать, сворачивать или закрывать окно сама:
        // она возвращает действия, а исполняет их приложение.
        for command in &commands {
            // Проверяем каждую команду окна.
            assert!(
                !matches!(
                    command,
                    ViewportCommand::StartDrag
                        | ViewportCommand::Maximized(_)
                        | ViewportCommand::Minimized(_)
                        | ViewportCommand::Close
                        | ViewportCommand::BeginResize(_)
                ),
                "шапка сама меняет окно командой {command:?}",
            );
        }
        // Отдаём действия кадра.
        actions
    }

    // Собираем события нажатия или отпускания кнопки мыши в точке.
    fn pointer(at: Pos2, pressed: bool) -> Vec<Event> {
        // Собираем движение курсора и нажатие кнопки.
        vec![
            // Курсор встаёт в точку.
            Event::PointerMoved(at),
            // Основная кнопка мыши нажимается или отпускается.
            Event::PointerButton {
                // Точка нажатия и отпускания.
                pos: at,
                // Основная кнопка мыши.
                button: PointerButton::Primary,
                // Нажатие или отпускание.
                pressed,
                // Модификаторы не участвуют.
                modifiers: Modifiers::default(),
            },
        ]
    }

    // Проверяем, что нажатие кнопки закрытия закрывает окно через приложение.
    #[test]
    fn close_button_asks_the_app_to_close() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Первый кадр: egui запоминает прямоугольники кнопок.
        let _ = actions_of(&context, Vec::new());
        // Точка центра кнопки закрытия.
        let at = Pos2::new(WINDOW.x - CLOSE_INSET, BAR_HEIGHT / 2.0);
        // Нажимаем кнопку.
        let _ = actions_of(&context, pointer(at, true));
        // Отпускаем кнопку: клик доходит до шапки.
        let actions = actions_of(&context, pointer(at, false));
        // Шапка просит закрыть окно.
        assert!(actions.contains(&TopBarAction::RequestClose), "{actions:?}");
        // Перетаскивание окна при нажатии на кнопку не начинается.
        assert!(!actions.contains(&TopBarAction::MoveWindow), "{actions:?}");
    }

    // Проверяем, что перетаскивание начинается только на свободном месте шапки.
    #[test]
    fn dragging_the_free_header_moves_the_window() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Первый кадр: egui запоминает прямоугольники контролов.
        let _ = actions_of(&context, Vec::new());
        // Точка свободного места шапки: между логотипом и закреплённым блоком.
        let at = Pos2::new(400.0, BAR_HEIGHT / 2.0);
        // Нажимаем кнопку мыши на свободном месте.
        let _ = actions_of(&context, pointer(at, true));
        // Сдвигаем курсор при нажатой кнопке: начинается перетаскивание.
        let actions = actions_of(
            &context,
            vec![Event::PointerMoved(Pos2::new(412.0, BAR_HEIGHT / 2.0))],
        );
        // Шапка просит начать перемещение окна.
        assert!(actions.contains(&TopBarAction::MoveWindow), "{actions:?}");
    }
}
