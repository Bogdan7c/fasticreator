//! Левая библиотека: вкладки, поиск, фильтр, порядок, сетка и список карточек.
//!
//! Панель ничего не решает сама и ничего не меняет: она читает документ и очередь импорта,
//! рисует карточки и возвращает типизированные намерения ([`LibraryAction`]). Импорт, удаление
//! источника и разбор файла — не правки документа, поэтому у библиотеки свой язык намерений;
//! переводит их в команды и запросы слой приложения. Так одна и та же кнопка не заводит
//! второй путь правки документа.
//!
//! Состояния provider различаются честно: loading, empty, ready, error и unavailable не
//! смешиваются с пустой библиотекой проекта или пустым результатом поиска и фильтра.
//!
//! Тексты для пользователя живут в `ui::notices`.

// Импортируем геометрию и прокрутку содержимого панели.
use eframe::egui::{Align, Layout, Popup, ScrollArea, Sense, Ui, Vec2, WidgetInfo, WidgetType};

// Импортируем конфиг темы и размеров.
use crate::config::AppConfig;
// Импортируем честное происхождение кадра.
use crate::media::FrameOrigin;
// Импортируем waveform payload для read-only visual DTO.
use crate::media::payload::Waveform;
// Импортируем frame texture handle: панель рисует заимствованный ресурс, не владея им.
use eframe::egui::TextureHandle;
// Импортируем библиотеку: вкладки, запрос показа и адреса карточек.
use crate::library::{
    CardFilter, CardSort, CardView, LibrarySection, LibraryTab, collect_cards, resolve_card,
};
// Импортируем очередь импорта и путь материала: файлы ждут разбора в ней.
use crate::library::ImportQueue;
// Импортируем идентификатор источника: по нему панель отмечает недоступные файлы.
use crate::model::ids::MediaId;
// Импортируем адрес содержимого источника: им адресуется результат расчёта по источнику.
use crate::model::media::MediaContentKey;
// Импортируем документ: карточки берутся из его источников.
use crate::model::project::Project;
use crate::state::UiState;
// Импортируем надписи и общие контролы панели.
use crate::ui::notices;
use crate::widgets::chrome::{cyan_button_with, draw_focus_ring, icon_button, search_field};
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};
use crate::widgets::icons::{IconKind, IconState, draw_icon, draw_icon_state};
use crate::widgets::overflow::overflow_bar;

// Подмодуль намерений панели: что библиотека просит у приложения.
pub(crate) mod actions;
mod empty;
// Отдельные панели текста, subtitles, graphics, effects, transitions и filters.
mod creative;
// Подмодуль карточек: сетка, список и действия на карточке.
mod cards;

// Импортируем намерения наружу: их применяет слой приложения.
pub use actions::LibraryAction;
// Импортируем данные карточки: панель собирает ряды по ним.
use cards::{CardRow, grid_card, grid_row_height, list_row, list_row_height};

/// Что панель библиотеки сделала за кадр.
///
/// Панель не решает, какие расчёты по источникам нужны: она сообщает, что именно нарисовала,
/// а запросы к медиасервису подаёт владелец кэша из видимой части. Так работа следует за экраном,
/// а не за размером документа: тысяча источников не превращается в тысячу миниатюр.
pub struct LibraryFrame {
    // Намерения пользователя, собранные за кадр.
    pub actions: Vec<LibraryAction>,
    // Адреса содержимого источников, которые действительно были нарисованы в этом кадре.
    pub visible: Vec<MediaContentKey>,
}

// Ключ прокрутки строки вкладок библиотеки.
const LIBRARY_TABS_STRIP: &str = "library_tabs";
// Высота строки вкладок библиотеки: её задаёт вид вкладки с иконкой и подписью.
const TAB_HEIGHT: f32 = 52.0;
// Наименьшая ширина вкладки: уже этого подпись не читается.
const MIN_TAB_WIDTH: f32 = 44.0;
// Высота строки подразделов левой колонки.
const SECTION_HEIGHT: f32 = 28.0;
// Ключ прокрутки списка карточек.
const LIBRARY_GRID_SCROLL: &str = "library_grid";
// Наименьшая ширина карточки в сетке.
const MIN_CELL_WIDTH: f32 = 72.0;
// Наибольшая ширина карточки: шире она выглядит растянутой.
const MAX_CELL_WIDTH: f32 = 140.0;
// Промежуток между карточками в ряду.
const GRID_GAP: f32 = 8.0;
// Отступ между рядами карточек.
const GRID_ROW_GAP: f32 = 10.0;
// Отступ между строками списка.
const LIST_ROW_GAP: f32 = 4.0;

// Всё, что панели нужно знать о внешнем мире помимо документа.
// Один read-only visual result карточки: UI знает содержимое, но не знает владельца cache.
pub(crate) struct LibraryVisual<'a> {
    // Texture video thumbnail, если она готова.
    pub thumbnail: Option<&'a TextureHandle>,
    // Происхождение готовой текстуры для честной маркировки mock результата.
    pub thumbnail_origin: Option<FrameOrigin>,
    // Peaks audio waveform, если они готовы.
    pub waveform: Option<&'a Waveform>,
    // Provider завершился terminal failure: UI не рисует выдуманный placeholder.
    pub unavailable: bool,
}

// Контракт read-only visual results: панель зависит от него, а не от app-owned cache.
pub(crate) trait LibraryVisuals {
    // Строим короткоживущий view для адреса содержимого источника.
    //
    // Адрес включает ревизию привязки к файлу, поэтому результат прежнего файла того же
    // источника не может быть показан как результат нового.
    fn visual_for(&self, content: MediaContentKey) -> LibraryVisual<'_>;
}

// Всё, что панели нужно знать о внешнем мире помимо документа.
pub struct LibraryInputs<'a> {
    // Очередь импорта: файлы, которые ещё не стали источниками.
    pub imports: &'a ImportQueue,
    // Источники открытого проекта, файлы которых недоступны.
    pub unresolved: &'a [MediaId],
    // Доступен ли разбор файлов: причину недоступности называет исполнитель.
    pub analysis: Availability,
    // Read-only визуальные данные: конкретный cache owner остаётся за границей UI.
    pub media: &'a dyn LibraryVisuals,
}

// Рисуем панель библиотеки и возвращаем её итог за кадр.
pub fn show(
    // Место отрисовки: полоса левой панели целиком.
    ui: &mut Ui,
    // Состояние интерфейса: вкладка, подраздел, запрос показа и выделение карточки.
    state: &mut UiState,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Документ проекта: источники берутся только на чтение.
    document: &Project,
    // Данные библиотеки: очередь импорта, недоступные файлы и возможности разбора.
    inputs: LibraryInputs<'_>,
) -> LibraryFrame {
    // Намерения кадра: панель собирает их, а применяет приложение.
    let mut actions = Vec::new();
    // Адреса содержимого нарисованных карточек: по ним владелец кэша подаёт запросы.
    let mut visible = Vec::new();
    // Ширина строки вкладок: по ней вкладки делят место, а при нехватке строка прокручивается.
    let tabs_width = ui.available_width();
    // Вкладки делят ширину панели, но не становятся уже читаемой подписи.
    let tab_count = LibraryTab::ALL.len() as f32;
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
            // Перебираем вкладки слева направо.
            for tab in LibraryTab::ALL {
                // Отметка вкладки приходит из состояния библиотеки.
                let selection = Selection::of(state.library.tab == tab);
                // Нажатие меняет вкладку: выделение карточки при этом снимается.
                if tab_button(band, tab, tab_width, selection, config) {
                    state.library.select_tab(tab);
                }
            }
        },
    );
    // Небольшой отступ между вкладками и содержимым.
    ui.add_space(2.0);
    // Левая колонка подразделов и содержимое делят остаток панели.
    //
    // Размер ряда задаётся явно: `Ui::horizontal` отводит дочернему ряду высоту в одну строку,
    // и тогда список карточек получил бы высоту текста, а карточки обрезались бы по низу.
    let body = ui.available_size();
    ui.allocate_ui_with_layout(
        // Ряд занимает всю оставшуюся площадь панели.
        body,
        // Колонка подразделов слева, содержимое справа.
        Layout::left_to_right(Align::Min),
        |row| {
            // Колонка и содержимое стоят вплотную к своим краям.
            row.spacing_mut().item_spacing.x = 0.0;
            // Колонка подразделов: откуда берём материал.
            row.vertical(|column| {
                // Ширина колонки задана геометрией окна.
                column.set_width(config.layout.icon_rail_width);
                // Отступ сверху совпадает с отступом содержимого.
                column.add_space(6.0);
                // Перебираем подразделы сверху вниз.
                for section in LibrarySection::ALL {
                    // Отметка подраздела приходит из состояния библиотеки.
                    let selection = Selection::of(state.library.section == section);
                    // Нажатие меняет подраздел, не трогая выделение карточки.
                    if section_button(
                        column,
                        section,
                        config.layout.icon_rail_width,
                        selection,
                        config,
                    ) {
                        state.library.select_section(section);
                    }
                }
            });
            // Небольшой промежуток между колонкой и содержимым.
            row.add_space(8.0);
            // Содержимое: поиск, строка действий и список карточек.
            row.vertical(|content| {
                // Отступ сверху совпадает с колонкой подразделов.
                content.add_space(6.0);
                // Пустой документ — отдельное состояние, а не пустой результат фильтра.
                // Pending/failed imports остаются карточками: нельзя скрыть retry/cancel за tile.
                if state.library.tab == LibraryTab::Media
                    && document.media_sources().is_empty()
                    && inputs.imports.jobs().is_empty()
                    && !state.library.is_searching()
                    && state.library.query.filter == CardFilter::All
                {
                    // Ранее заполненный view не должен удерживать устаревшие card keys после Undo/New.
                    state.library.card_keys_mut().clear();
                    empty::show(content, inputs.analysis, config, &mut actions);
                    return;
                }
                // Поиск по имени файла: строка поиска живёт в состоянии библиотеки.
                search_field(
                    content,
                    &mut state.library.query.search,
                    notices::LIBRARY_SEARCH_HINT,
                    config,
                );
                // Отступ перед строкой действий.
                content.add_space(8.0);
                // Строка действий: ввоз файлов, фильтр, порядок и вид списка.
                library_actions_row(content, state, config, inputs.analysis, &mut actions);
                // Отступ перед списком карточек.
                content.add_space(8.0);
                // Список карточек занимает остаток высоты панели.
                library_body(
                    content,
                    state,
                    config,
                    document,
                    &inputs,
                    &mut actions,
                    &mut visible,
                );
            });
        },
    );
    // Отдаём приложению и намерения, и то, что действительно было на экране.
    LibraryFrame { actions, visible }
}

// Рисуем строку действий библиотеки: ввоз файлов, фильтр, порядок и вид списка.
fn library_actions_row(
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
    // Строка идёт слева направо: кнопка ввоза, затем настройки списка.
    ui.horizontal(|row| {
        // Расстояние между группами строки.
        row.spacing_mut().item_spacing.x = 8.0;
        // Ввоз файлов: кнопка выключается, если разбор недоступен, и объясняет причину.
        let import = cyan_button_with(
            row,
            IconKind::Plus,
            notices::LIBRARY_IMPORT_LABEL,
            analysis,
            config,
        );
        // Нажатие просит приложение открыть диалог выбора файлов.
        if import.clicked() {
            // Диалог открывает приложение: панель не знает про системные окна.
            actions.push(LibraryAction::ImportFiles);
        }
        // Настройки списка прижаты к правому краю полосы.
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            // Расстояние между кнопками настроек.
            right.spacing_mut().item_spacing.x = 4.0;
            // Вид списка: сетка или список. Кнопка действительно переключает вид.
            view_button(right, state, config);
            // Порядок карточек: меню с тремя вариантами.
            sort_button(right, state, config);
            // Фильтр по типу материала: меню с тремя вариантами.
            filter_button(right, state, config);
        });
    });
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
        22.0,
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

// Рисуем кнопку с подписью: она объясняет своё действующее значение.
fn labelled_icon_button(
    // Место отрисовки кнопки.
    ui: &mut Ui,
    // Значок кнопки.
    kind: IconKind,
    // Подпись: она же доступное имя.
    label: &str,
    // Конфиг темы.
    config: &AppConfig,
) -> eframe::egui::Response {
    // Ширина кнопки складывается из значка и подписи.
    let width = 22.0 + label.len() as f32 * 6.2;
    // Место занимает слой контролов: кнопка всегда доступна.
    let response = crate::widgets::control::allocate_control(
        ui,
        Vec2::new(width, 22.0),
        Sense::click(),
        Availability::enabled(),
    );
    // Живописец кнопки: фигуры не выходят за её пределы.
    let painter = ui.painter_at(response.rect);
    // Признаки контрола: доступность полная, отметки модели нет.
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    // Семейство значковой кнопки: подсветка только под курсором.
    let style = ControlStyle::ghost(&config.theme);
    // Значок слева.
    draw_icon(
        &painter,
        eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::new(response.rect.left(), response.rect.center().y - 6.0),
            Vec2::splat(12.0),
        ),
        kind,
        config.theme.text_secondary,
    );
    // Подпись справа от значка.
    painter.text(
        // Точка начала текста внутри кнопки.
        eframe::egui::Pos2::new(response.rect.left() + 16.0, response.rect.center().y),
        // Текст идёт влево от точки.
        eframe::egui::Align2::LEFT_CENTER,
        // Подпись кнопки.
        label,
        // Размер текста строки действий.
        eframe::egui::FontId::proportional(11.0),
        // Цвет подписи: приглушённый, как у настроек списка.
        style.text(state),
    );
    // Кольцо фокуса: кнопка обходится с клавиатуры.
    draw_focus_ring(ui, response.rect, 4.0, state, config);
    // Подпись кнопки служит и доступным именем.
    crate::widgets::chrome::report_button_accessibility(&response, Availability::enabled(), label);
    // Подсказка повторяет подпись.
    response.on_hover_text(label)
}

// Рисуем список карточек или честное пустое состояние.
//
// Список виртуализирован по строкам: рисуются только строки, попавшие в видимую часть панели.
// Иначе тысяча источников означала бы тысячу карточек в каждом кадре.
fn library_body(
    // Место отрисовки содержимого.
    ui: &mut Ui,
    // Состояние интерфейса: выделение карточки и буфер адресов.
    state: &mut UiState,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Документ проекта: источники берутся только на чтение.
    document: &Project,
    // Данные библиотеки: очередь импорта и недоступные файлы.
    inputs: &LibraryInputs<'_>,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
    // Адреса содержимого нарисованных карточек.
    visible: &mut Vec<MediaContentKey>,
) {
    // Creative-вкладки имеют отдельные provider panels; они не подменяют друг друга демо-карточками.
    if creative::show(ui, state, config, document, actions) {
        return;
    }
    // Собираем адреса карточек в буфер состояния: память берётся один раз.
    let mut keys = core::mem::take(state.library.card_keys_mut());
    // Отбор и порядок задаёт запрос показа; недоступность файлов приходит списком.
    collect_cards(
        document,
        inputs.imports,
        state.library.tab,
        &state.library.query,
        inputs.unresolved,
        &mut keys,
    );
    // Пустая библиотека и пустой результат поиска — разные состояния.
    if keys.is_empty() {
        // Текст зависит от того, искал ли пользователь.
        let text = if state.library.is_searching() || state.library.query.filter != CardFilter::All
        {
            // Поиск или фильтр ничего не нашли.
            notices::LIBRARY_NO_RESULTS
        } else {
            // В проект ещё ничего не ввезли.
            notices::LIBRARY_EMPTY
        };
        // Объясняем состояние словами, а не пустотой.
        ui.colored_label(config.theme.text_secondary, text);
        // Возвращаем буфер состояния на место.
        *state.library.card_keys_mut() = keys;
        // Дальше рисовать нечего.
        return;
    }
    // Число колонок: у сетки оно зависит от ширины панели, у списка всегда одна.
    let columns = match state.library.view() {
        // Сетка: колонки помещаются по ширине полосы.
        CardView::Grid => fitting_columns(3, ui.available_width()),
        // Список: одна карточка в ряду.
        CardView::List => 1,
    };
    // Ширина карточки: при списке она занимает всю полосу.
    let cell_width = match state.library.view() {
        // Ширина карточки сетки: остаток ширины панели после промежутков.
        CardView::Grid => cell_width_for(ui.available_width(), columns),
        // Ширина строки списка: вся полоса панели.
        CardView::List => ui.available_width(),
    };
    // Шаг строки и её высота: по ним считается, какие строки вообще видны.
    let row_step = match state.library.view() {
        // Высота карточки сетки зависит от ширины ячейки: картинка держит пропорции кадра.
        CardView::Grid => grid_row_height(cell_width),
        // Строка списка имеет постоянную высоту: миниатюра там низкая.
        CardView::List => list_row_height(),
    };
    // Рядов ровно столько, сколько нужно раскладке по колонкам.
    let row_count = keys.len().div_ceil(columns);
    // Промежуток между рядами задаёт шаг виртуализации: он же виден на экране.
    let row_gap = match state.library.view() {
        // В сетке ряды разделены заметнее.
        CardView::Grid => GRID_ROW_GAP,
        // В списке строки идут плотно.
        CardView::List => LIST_ROW_GAP,
    };
    // Виртуализация читает промежуток из стиля перед вызовом, поэтому ставим его здесь.
    let previous_gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = row_gap;
    // Список карточек прокручивается и рисует только видимые строки: библиотека бывает длинной.
    ScrollArea::vertical()
        .id_salt(LIBRARY_GRID_SCROLL)
        .show_rows(ui, row_step, row_count, |list, rows| {
            // Перебираем только те строки, которые попали в видимую часть панели.
            for row_index in rows {
                // Адреса карточек этой строки: у сетки несколько в ряду, у списка одна.
                let first = row_index * columns;
                let end = (first + columns).min(keys.len());
                let row_keys = &keys[first..end];
                // Ряд идёт слева направо.
                list.horizontal(|row| {
                    // Расстояние между карточками ряда.
                    row.spacing_mut().item_spacing.x = if columns == 1 {
                        // В списке карточки идут друг за другом по вертикали.
                        0.0
                    } else {
                        // В сетке карточки разделены промежутком.
                        GRID_GAP
                    };
                    // Перебираем адреса карточек ряда.
                    for key in row_keys {
                        // Факты карточки берутся у владельца по адресу.
                        let Some(entry) =
                            resolve_card(*key, document, inputs.imports, inputs.unresolved)
                        else {
                            // Адрес устарел: карточку пропускаем, а выделение проверит приложение.
                            continue;
                        };
                        // Адрес содержимого нужен и presentation contract, и владельцу кэша.
                        let content = entry.content_key();
                        // Read-only visual view строится по адресу содержимого источника.
                        let visual = content.map(|content| inputs.media.visual_for(content));
                        // Нарисованная карточка источника попадает в видимую часть библиотеки.
                        if let Some(content) = content {
                            // Адрес содержимого уходит приложению: по нему пойдут запросы.
                            visible.push(content);
                        }
                        // Собираем данные ряда: факты, ширину, выделение и доступность повтора.
                        let card = CardRow {
                            // Факты карточки.
                            entry,
                            // Texture готового video thumbnail остаётся во владении cache.
                            thumbnail: visual.as_ref().and_then(|visual| visual.thumbnail),
                            // Происхождение готовой текстуры необходимо для честной mock маркировки.
                            thumbnail_origin: visual
                                .as_ref()
                                .and_then(|visual| visual.thumbnail_origin),
                            // Import cards ещё не имеют source и не могут показать media loading state.
                            has_media_source: content.is_some(),
                            // Peaks готовой audio waveform остаются во владении cache.
                            waveform: visual.as_ref().and_then(|visual| visual.waveform),
                            // Terminal provider failure не подменяется старым силуэтом.
                            media_unavailable: visual.is_some_and(|visual| visual.unavailable),
                            // Ширина, отведённая карточке.
                            width: cell_width,
                            // Выделение карточки приходит из состояния библиотеки.
                            selected: state.library.is_card_selected(*key),
                            // Повтор разбора доступен по возможностям исполнителя.
                            retry_available: inputs.analysis,
                        };
                        // Разбираем вид списка: сетка и список рисуются по-разному.
                        let card = match state.library.view() {
                            // Сетка: миниатюра с подписью под ней.
                            CardView::Grid => grid_card(row, card, config, actions),
                            // Список: строка с подписью и состоянием.
                            CardView::List => list_row(row, card, config, actions),
                        };
                        // Клик по карточке выбирает её: адрес устойчив к смене фильтра.
                        if card.clicked() {
                            // Выделение живёт в состоянии библиотеки, а не в документе.
                            state.library.select_card(*key);
                        }
                    }
                });
            }
        });
    // Раскладка возвращается к прежнему промежутку: список не влияет на соседей панели.
    ui.spacing_mut().item_spacing.y = previous_gap;
    // Возвращаем буфер состояния на место: следующий кадр пересоберёт адреса сам.
    *state.library.card_keys_mut() = keys;
}

// Считаем, сколько колонок карточек помещается в полосу.
fn fitting_columns(
    // Сколько колонок хотел бы пользователь: верхняя граница.
    requested: usize,
    // Ширина полосы содержимого.
    width: f32,
) -> usize {
    // Начинаем с запрошенного числа и уменьшаем, пока карточки не станут слишком узкими.
    let mut columns = requested.clamp(1, 3);
    // Проверяем каждое уменьшение по настоящей ширине карточки.
    while columns > 1 && share_of_width(width, columns) < MIN_CELL_WIDTH {
        // На одну колонку меньше.
        columns -= 1;
    }
    // Отдаём число колонок, которое помещается.
    columns
}

// Делим ширину полосы между колонками: промежутки отнимаем, остаток делим поровну.
fn share_of_width(width: f32, columns: usize) -> f32 {
    // Промежутки между колонками.
    let gaps = GRID_GAP * (columns as f32 - 1.0);
    // Остаток ширины на одну карточку.
    (width - gaps) / columns as f32
}

// Считаем ширину карточки сетки: не уже читаемой и не шире приятной.
fn cell_width_for(width: f32, columns: usize) -> f32 {
    // Держим ширину карточки в читаемых пределах.
    share_of_width(width, columns).clamp(MIN_CELL_WIDTH, MAX_CELL_WIDTH)
}

// Рисуем кнопку вкладки библиотеки: значок и подпись.
fn tab_button(
    // Место отрисовки вкладки.
    ui: &mut Ui,
    // Вкладка, которую рисуем.
    tab: LibraryTab,
    // Ширина вкладки.
    width: f32,
    // Отметка выбранной вкладки.
    selection: Selection,
    // Конфиг темы и размеров.
    config: &AppConfig,
) -> bool {
    // Вкладка занимает отведённое место и ловит клик.
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, TAB_HEIGHT), Sense::click());
    // Живописец вкладки: значки и подпись не выходят за её пределы.
    let painter = ui.painter_at(rect);
    // Вкладка одной подписью: всё состояние несёт цвет текста.
    // Доступность полная: вкладки библиотеки панель не выключает.
    let state = ControlState::of(&response, selection, Availability::enabled());
    // Цвет подписи и значка выбирает семейство вкладки.
    let color = ControlStyle::tab_text(&config.theme).text(state);
    // Значок вкладки стоит над подписью.
    let square = eframe::egui::Rect::from_center_size(
        eframe::egui::Pos2::new(rect.center().x, rect.top() + 16.0),
        Vec2::new(18.0, 18.0),
    );
    // Выбранная вкладка рисуется залитым значком, остальные — контурным.
    let icon_state = match selection {
        Selection::Selected => IconState::Active,
        Selection::Normal => IconState::Rest,
    };
    // Рисуем значок вкладки.
    draw_icon_state(
        &painter,
        square,
        crate::widgets::icons::for_tab(tab),
        icon_state,
        color,
    );
    // Подпись вкладки.
    painter.text(
        eframe::egui::Pos2::new(rect.center().x, rect.top() + 30.0),
        eframe::egui::Align2::CENTER_TOP,
        tab.label(),
        eframe::egui::FontId::proportional(10.0),
        color,
    );
    // Кольцо клавиатурного фокуса: видно, на какую вкладку уйдёт ввод.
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
    // Отдаём признак нажатия.
    response.on_hover_text(tab.label()).clicked()
}

// Рисуем строку подраздела левой колонки.
fn section_button(
    // Место отрисовки строки.
    ui: &mut Ui,
    // Подраздел, который рисуем.
    section: LibrarySection,
    // Ширина колонки.
    width: f32,
    // Отметка выбранного подраздела.
    selection: Selection,
    // Конфиг темы и размеров.
    config: &AppConfig,
) -> bool {
    // Строка занимает отведённое место и ловит клик.
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, SECTION_HEIGHT), Sense::click());
    // Живописец строки: заливка и подпись не выходят за её пределы.
    let painter = ui.painter_at(rect);
    // Строка списка: заливка и цвет подписи считаются из одного состояния.
    // Доступность полная: строки подразделов панель не выключает.
    let state = ControlState::of(&response, selection, Availability::enabled());
    // Семейство строки: мягкая заливка выбранной строки.
    let style = ControlStyle::row(&config.theme);
    // Заливаем строку с небольшим отступом.
    painter.rect_filled(rect.shrink(2.0), 4.0, style.fill(state));
    // Подпись подраздела с отступом от левого края.
    painter.text(
        eframe::egui::Pos2::new(rect.left() + 10.0, rect.center().y),
        eframe::egui::Align2::LEFT_CENTER,
        section.label(),
        eframe::egui::FontId::proportional(12.0),
        style.text(state),
    );
    // Кольцо клавиатурного фокуса обводит строку подраздела.
    draw_focus_ring(ui, rect.shrink(2.0), 4.0, state, config);
    // Имя строки нужно программе чтения с экрана: рядом с ней нет значков.
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selection.is_selected(),
            section.label(),
        )
    });
    // Отдаём признак нажатия.
    response.clicked()
}
