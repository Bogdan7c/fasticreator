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
use crate::ui::timeline::chosen_or_shown;
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::{self, Onward};
use egui::{Align, Layout, ScrollArea, Ui, Vec2};
use std::iter;

// Импортируем конфиг темы и размеров.
use crate::config::AppConfig;
// Импортируем waveform payload для read-only visual DTO.
use crate::media::payload::Waveform;
// Импортируем frame texture handle: панель рисует заимствованный ресурс, не владея им.
use egui::load::SizedTexture;
// Импортируем библиотеку: вкладки, запрос показа и адреса карточек.
use crate::library::{AudioShelf, CardView, EffectShelf, LibraryTab, collect_cards, resolve_card};
// Импортируем очередь импорта и путь материала: файлы ждут разбора в ней.
use crate::library::ImportQueue;
// Импортируем идентификатор источника: по нему панель отмечает недоступные файлы.
use crate::model::ids::MediaId;
// Импортируем адрес содержимого источника: им адресуется результат расчёта по источнику.
use crate::model::media::PictureKey;
// Импортируем документ: карточки берутся из его источников.
use crate::model::project::Project;
use crate::state::{UiState, last_choice::LastChoice};
// Импортируем надписи и общие контролы панели.
use crate::ui::notices;
use crate::widgets::chrome::search_field;
use crate::widgets::control::{Availability, Selection};
use crate::widgets::overflow::overflow_bar;
use crate::widgets::segmented::segmented;

// Подмодуль намерений панели: что библиотека просит у приложения.
pub(crate) mod actions;
/// Субтитры и речь монтажа текстом.
mod captions;
mod chart_art;
mod empty;
mod world_art;
// Плитки титров, эффектов и переходов.
mod creative;
pub use creative::TILE_RATIO;

mod hover_preview;
mod own_effects;
mod sound_art;
mod tabs;
mod templates;
mod tile_art;
// Строка действий над списком: ввоз, фильтр, порядок и вид.
mod toolbar;
#[cfg(test)]
mod toolbar_tests;
// Подмодуль карточек: сетка, список и действия на карточке.
pub use tile_art::paint_effect;

mod cards;

// Импортируем намерения наружу: их применяет слой приложения.
mod source_menu;
pub use actions::{EffectPlace, GapsAction, LibraryAction, SpeechCorrection, TranscriptAction};
// Импортируем данные карточки: панель собирает ряды по ним.
use cards::{CardRow, grid_card, grid_row_height, list_row, list_row_height};
use tabs::tab_button;
use toolbar::{labelled_icon_button, labelled_icon_width, library_actions_row};

/// Что панель библиотеки сделала за кадр.
///
/// Панель не решает, какие расчёты по источникам нужны: она сообщает, что именно нарисовала,
/// а запросы к медиасервису подаёт владелец кэша из видимой части. Так работа следует за экраном,
/// а не за размером документа: тысяча источников не превращается в тысячу миниатюр.
#[derive(Default)]
pub struct LibraryFrame {
    // Намерения пользователя, собранные за кадр.
    pub actions: Vec<LibraryAction>,
    // Адреса содержимого источников, которые действительно были нарисованы в этом кадре.
    pub visible: Vec<PictureKey>,
}

// Ключ прокрутки строки вкладок библиотеки.
const LIBRARY_TABS_STRIP: &str = "library_tabs";
// Наименьшая ширина вкладки: уже этого подпись не читается.
const MIN_TAB_WIDTH: f32 = 44.0;
// Высота строки подразделов левой колонки.
// Ключ прокрутки списка карточек.
const LIBRARY_GRID_SCROLL: &str = "library_grid";
// Наименьшая ширина карточки в сетке.
const MIN_CELL_WIDTH: f32 = 72.0;
// Наибольшая ширина карточки: шире она выглядит растянутой.
const MAX_CELL_WIDTH: f32 = 160.0;
// Промежуток между карточками в ряду.
const GRID_GAP: f32 = 8.0;
// Отступ между рядами карточек.
const GRID_ROW_GAP: f32 = 10.0;
// Отступ между строками списка.
const LIST_ROW_GAP: f32 = 4.0;

/// Поле между краем панели и содержимым.
const CONTENT_INSET: f32 = 12.0;
/// Поле вокруг вкладок.
const TABS_INSET: f32 = 5.0;

// Всё, что панели нужно знать о внешнем мире помимо документа.
// Один read-only visual result карточки: UI знает содержимое, но не знает владельца cache.
pub(crate) struct LibraryVisual<'a> {
    // Texture video thumbnail, если она готова.
    pub thumbnail: Option<SizedTexture>,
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
    fn visual_for(&self, content: PictureKey) -> LibraryVisual<'_>;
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
    if ui.rect_contains_pointer(ui.max_rect()) && ui.input(|input| input.pointer.any_pressed()) {
        state.title_tool.finish_writing();
    }
    // Намерения кадра: панель собирает их, а применяет приложение.
    let mut actions = Vec::new();
    // Адреса содержимого нарисованных карточек: по ним владелец кэша подаёт запросы.
    let mut visible = Vec::new();
    // Ширина строки вкладок: по ней вкладки делят место, а при нехватке строка прокручивается.
    ui.add_space(TABS_INSET);
    let tabs_width = ui.available_width() - TABS_INSET * 2.0;
    // Вкладки делят ширину панели, но не становятся уже читаемой подписи.
    let tab_count = LibraryTab::ALL.len() as f32;
    // Ширина одной вкладки: доля строки, но не меньше читаемой.
    let tab_width = (tabs_width / tab_count).floor().max(MIN_TAB_WIDTH);
    // Строка вкладок не переносится: при узкой панели она прокручивается.
    let strip = egui::Rect::from_min_size(
        ui.cursor().min + Vec2::new(TABS_INSET, 0.0),
        Vec2::new(tabs_width, tabs::HEIGHT),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
        overflow_bar(
            ui,
            LIBRARY_TABS_STRIP,
            Vec2::new(tabs_width, tabs::HEIGHT),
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
        )
    });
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
            row.add_space(CONTENT_INSET);
            // Содержимое: поиск, строка действий и список карточек.
            row.vertical(|content| {
                // Справа такое же поле, как слева: поиск и карточки не упираются в край панели.
                content.set_max_width((content.available_width() - CONTENT_INSET).max(0.0));
                // Отступ сверху совпадает с колонкой подразделов.
                content.add_space(6.0);
                // Пустой документ — отдельное состояние, а не пустой результат фильтра.
                // Pending/failed imports остаются карточками: нельзя скрыть retry/cancel за tile.
                if state.library.tab == LibraryTab::Media
                    && document.media_sources().is_empty()
                    && document.compounds().is_empty()
                    && document.tables().iter().next().is_none()
                    && inputs.imports.jobs().is_empty()
                    && !state.library.is_narrowed()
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
                    state.library.tab.search_hint(),
                    notices::CLEAR_SEARCH_LABEL,
                    config,
                );
                // Отступ перед строкой действий.
                content.add_space(8.0);
                // Ввоз файлов, фильтр и порядок относятся только к файлам проекта.
                let is_audio = state.library.tab == LibraryTab::Audio;
                if is_audio {
                    let shelf = &mut state.library.audio_shelf;
                    segmented(content, &AudioShelf::CHOICES, shelf, config);
                    content.add_space(8.0);
                }
                let shows_files = !is_audio || state.library.audio_shelf == AudioShelf::Files;
                if state.library.tab.shows_sources() && shows_files {
                    library_actions_row(content, state, config, inputs.analysis, &mut actions);
                    content.add_space(8.0);
                }
                if state.library.tab == LibraryTab::Effects {
                    let shelf = &mut state.library.effect_shelf;
                    segmented(content, &EffectShelf::CHOICES, shelf, config);
                    content.add_space(8.0);
                }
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
    visible: &mut Vec<PictureKey>,
) {
    // У титров, эффектов и переходов свой каталог плиток.
    if state.library.tab == LibraryTab::Subtitles {
        captions::show(ui, state, config, actions);
        if captions::shows_chosen_words(state) {
            state.see(LastChoice::Words);
        }
        return;
    }
    // Эффект ложится на выделенные клипы, переход — на один их стык, а когда не выделено ничего, берут то, что под курсором времени.
    let onward = Onward::from_here(ui);
    let catalogue = creative::show(ui, state, config, actions);
    let who = match state.library.tab {
        LibraryTab::Effects => deed::WHO_CAN,
        _ => deed::ONE_OF_THEM,
    };
    let who = iter::once_with(|| who.to_owned());
    onward.belongs_to(ui, who.chain(chosen_or_shown(state)));
    if let Some(catalogue) = catalogue {
        if let Some(chosen) = catalogue.chosen {
            state.see(LastChoice::Card(chosen));
        }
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
        let text = if state.library.is_narrowed() {
            // Поиск или фильтр ничего не нашли.
            notices::LIBRARY_NO_RESULTS
        } else if state.library.tab == LibraryTab::Audio {
            notices::AUDIO_FILES_EMPTY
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
    let chosen = keys
        .iter()
        .find(|key| state.library.is_card_selected(**key));
    if let Some(chosen) = chosen.copied() {
        state.see(LastChoice::Card(chosen));
    }
    // Число колонок: у сетки оно зависит от ширины панели, у списка всегда одна.
    let columns = match state.library.view() {
        // Сетка: колонки помещаются по ширине полосы.
        CardView::Grid => fitting_columns(ui.available_width()),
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
        // Иначе в низком окне список распирает панель, и она заезжает на таймлайн.
        .min_scrolled_height(0.0)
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
                        let content = entry.picture_key();
                        // Read-only visual view строится по адресу содержимого источника.
                        let visual = content.map(|content| inputs.media.visual_for(content));
                        // Нарисованная карточка источника попадает в видимую часть библиотеки.
                        if let Some(content) = content {
                            // Адрес содержимого уходит приложению: по нему пойдут запросы.
                            visible.push(content);
                        }
                        let file = match entry.state {
                            crate::library::CardState::Offline => source_menu::SourceFile::Missing,
                            _ => source_menu::SourceFile::Present,
                        };
                        // Собираем данные ряда: факты, ширину, выделение и доступность повтора.
                        let card = CardRow {
                            // Факты карточки.
                            entry,
                            // Texture готового video thumbnail остаётся во владении cache.
                            thumbnail: visual.as_ref().and_then(|visual| visual.thumbnail),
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
                        let onward = Onward::from_here(row);
                        // Разбираем вид списка: сетка и список рисуются по-разному.
                        let card = match state.library.view() {
                            // Сетка: миниатюра с подписью под ней.
                            CardView::Grid => grid_card(row, card, config, actions),
                            // Список: строка с подписью и состоянием.
                            CardView::List => list_row(row, card, config, actions),
                        };
                        // Клик по карточке выбирает её: адрес устойчив к смене фильтра.
                        let wishes = &state.library.proxy_wishes;
                        source_menu::show(&card, *key, file, document, wishes, config, actions);
                        onward.belongs_to(row, key.named());
                        if card.was_double_clicked()
                            && let Some(compound) = entry.compound()
                        {
                            actions.push(LibraryAction::OpenCompound { compound });
                        }
                        if card.was_double_clicked()
                            && let Some(table) = entry.table()
                        {
                            actions.push(LibraryAction::OpenTable(table));
                        }
                        if card.clicked() || card.secondary_clicked() {
                            // Выделение живёт в состоянии библиотеки, а не в документе.
                            state.choose_card(*key);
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

/// Сколько колонок занимает полосу целиком: карточки не шире приятной и не уже читаемой ширины.
fn fitting_columns(width: f32) -> usize {
    let widest_cards = ((width + GRID_GAP) / (MAX_CELL_WIDTH + GRID_GAP)).ceil();
    let narrowest_cards = ((width + GRID_GAP) / (MIN_CELL_WIDTH + GRID_GAP)).floor();
    widest_cards.min(narrowest_cards).max(1.0) as usize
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

#[cfg(test)]
mod grid_tests {
    use super::*;

    /// Ряд карточек заполняет панель при любой ширине, а не жмётся к левому краю.
    #[test]
    fn cards_fill_the_panel_at_any_width() {
        for width in (160..1600).map(|width| width as f32) {
            let columns = fitting_columns(width);
            let used =
                cell_width_for(width, columns) * columns as f32 + GRID_GAP * (columns as f32 - 1.0);
            assert!((width - used).abs() < 0.5, "{width}: занято {used}");
        }
    }

    #[test]
    fn a_very_narrow_panel_keeps_one_column() {
        assert_eq!(fitting_columns(10.0), 1);
    }
}
