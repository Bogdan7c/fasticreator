//! Карточка библиотеки: сетка и список, состояния и действия прямо на карточке.
//!
//! Карточка рисует **состояние**, а не только имя файла: файл в очереди, разбор идёт, источник
//! недоступен или разбор отказал. Поэтому у состояний разные подписи, а у отказа ещё и кнопка
//! повтора: «не получилось» без возможности повторить было бы тупиком.
//!
//! Перетаскивание карточки начинается здесь же: переносится адрес источника
//! ([`DraggedMaterial`]), а не копия материала. Карточка незавершённого импорта не перетаскивается:
//! клип нельзя поставить из файла, который ещё не стал источником документа.
//!
//! Клик по карточке выбирает её, а решает об этом панель: рендер возвращает отклик карточки,
//! а не меняет состояние сам. Действия карточки рисуются поверх миниатюры и **после** её тела,
//! поэтому нажатие на кнопку достаётся кнопке, а не карточке.
//!
//! Тексты живут в `ui::notices`; здесь их нет.

// Импортируем геометрию, живописца и отклик карточки.
use crate::widgets::deed::LeadsTo as _;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, load::SizedTexture,
};

// Импортируем конфиг темы и размеров: цвета и отступы берутся из него.
use crate::config::AppConfig;
use crate::model::project::Material;
use crate::theme::UNTINTED;
use crate::theme::shape::{CARD_RADIUS, icon_in};
use crate::ui::source_path::SourcePath;
// Импортируем peaks формы волны.
use crate::media::payload::Waveform;
// Импортируем карточку и её состояние.
use crate::library::{CardEntry, CardKind, CardState, DraggedMaterial};
// Импортируем надписи состояний.
use crate::ui::notices;
// Импортируем кнопки и признаки контролов.
use crate::widgets::chrome::{draw_focus_ring, icon_button, report_button_accessibility};
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, allocate_control, selection_stroke,
};
use crate::widgets::icons::{IconKind, draw_icon};

// Импортируем намерения панели: карточка просит удаление, повтор и отмену.
use super::actions::LibraryAction;

// Пропорция миниатюры: ширина к высоте, как у кадра 16:9.
const THUMBNAIL_RATIO: f32 = 9.0 / 16.0;
// Ширина миниатюры в списке: имя и состояние важнее картинки.
const LIST_THUMBNAIL_WIDTH: f32 = 52.0;
// Высота миниатюры в списке: строка списка ниже кадра по пропорции.
const LIST_THUMBNAIL_HEIGHT: f32 = 32.0;
// Промежуток между миниатюрой списка и подписью.
const LIST_TEXT_GAP: f32 = 8.0;
// Высота строки списка: миниатюра и две строки подписи.
const LIST_ROW_HEIGHT: f32 = 46.0;
// Высота подписи под миниатюрой сетки.
//
// Подпись не решает, сколько места занимает карточка: иначе высота строки зависела бы от шрифта,
// а виртуализация списка не могла бы рассчитать шаг строки заранее.
const GRID_LABEL_HEIGHT: f32 = 18.0;

// Проверки измеряют настоящую карточку egui, а не повторяют формулу высоты.
#[cfg(test)]
#[path = "cards_layout_tests.rs"]
mod layout_tests;
// Скругление миниатюры и рамки.
const CARD_CORNER: f32 = CARD_RADIUS;
// Отступ содержимого от кромки миниатюры.
const CARD_INSET: f32 = 4.0;
// Высота плашки состояния.
const BADGE_HEIGHT: f32 = 14.0;
// Размер кнопок карточки: повтор, отмена и удаление.
const CARD_BUTTON_SIZE: f32 = 18.0;
// Расстояние между кнопками карточки.
const CARD_BUTTON_GAP: f32 = 2.0;

// Высота карточки сетки при данной ширине ячейки: миниатюра в пропорциях кадра и подпись.
//
// Эту же высоту использует виртуализация списка, поэтому она считается одним местом.
pub(super) fn grid_row_height(cell_width: f32) -> f32 {
    // Миниатюра держит пропорции кадра проекта, подпись занимает остаток строки.
    cell_width * THUMBNAIL_RATIO + GRID_LABEL_HEIGHT
}

// Высота строки списка: она постоянна и не зависит от ширины панели.
pub(super) const fn list_row_height() -> f32 {
    // Строка списка ниже карточки сетки: подпись идёт сбоку от маленькой миниатюры.
    LIST_ROW_HEIGHT
}

// Данные одного ряда карточки: что рисуем и в каком виде.
pub(super) struct CardRow<'a> {
    // Факты карточки: имя, вид, длительность и состояние.
    pub entry: CardEntry<'a>,
    // Texture готовой миниатюры, если provider завершил video request.
    pub thumbnail: Option<SizedTexture>,
    // Есть ли подтверждённый document source, для которого вообще существует visual request.
    pub has_media_source: bool,
    // Peaks готовой формы волны, если provider завершил audio request.
    pub waveform: Option<&'a Waveform>,
    // Terminal provider failure виден пользователю вместо выдуманного силуэта.
    pub media_unavailable: bool,
    // Ширина, отведённая карточке.
    pub width: f32,
    // Выбрана ли карточка: рамка и разрушительное действие показываются выбранной.
    pub selected: bool,
    // Доступен ли повтор разбора: раздел разбора должен быть объявлен исполнителем.
    pub retry_available: Availability,
}

// Рисуем карточку сеткой: миниатюра, подпись и действия поверх миниатюры.
//
// Возвращаем отклик миниатюры: по нему панель решает, что карточку выбрали.
pub(super) fn grid_card(
    // Место отрисовки карточки.
    ui: &mut Ui,
    // Данные карточки.
    row: CardRow<'_>,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) -> Response {
    // Высота карточки известна заранее: по ней же считается шаг строки при виртуализации.
    let height = grid_row_height(row.width);
    // Карточка занимает ровно эту высоту: раскладка списка не зависит от содержимого.
    let inner = ui.allocate_ui_with_layout(
        // Ячейка ряда: ширина от панели, высота от пропорций кадра.
        egui::vec2(row.width, height),
        // Содержимое идёт сверху вниз: миниатюра, затем подпись.
        egui::Layout::top_down(egui::Align::Min),
        |cell| {
            // Межстрочный промежуток принадлежит виртуализированному списку. Внутри
            // карточки миниатюра и подпись занимают ровно сумму рассчитанных высот.
            cell.spacing_mut().item_spacing.y = 0.0;
            // Ширина карточки задана панелью: ряд не вылезает за край.
            cell.set_width(row.width);
            let whole_card = Rect::from_min_size(cell.cursor().min, egui::vec2(row.width, height));
            // Миниатюра с состояниями, перетаскиванием и действиями.
            let card = thumbnail(
                cell,
                &row,
                Vec2::new(row.width, row.width * THUMBNAIL_RATIO),
                whole_card,
                config,
                actions,
            );
            // Подпись занимает остаток строки: её текст не меняет высоту карточки.
            cell.add_sized(
                egui::vec2(row.width, GRID_LABEL_HEIGHT),
                egui::Label::new(
                    egui::RichText::new(row.entry.name)
                        .size(11.0)
                        .color(config.theme.text_secondary),
                )
                .truncate()
                // Имя — часть карточки: нажатие по нему выбирает файл, а не буквы.
                .selectable(false),
            );
            // Отклик миниатюры уходит вызывающему коду.
            card
        },
    );
    // Отдаём отклик миниатюры.
    inner.inner
}

// Рисуем карточку списком: миниатюра, имя, состояние и действия справа.
//
// Возвращаем отклик миниатюры: по нему панель решает, что карточку выбрали.
pub(super) fn list_row(
    // Место отрисовки строки.
    ui: &mut Ui,
    // Данные карточки.
    row: CardRow<'_>,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) -> Response {
    // Строка идёт слева направо: миниатюра и подписи.
    let inner = ui.allocate_ui_with_layout(
        // Строка занимает всю ширину панели и постоянную высоту.
        egui::vec2(row.width, LIST_ROW_HEIGHT),
        // Миниатюра и подписи выровнены по центру строки.
        egui::Layout::left_to_right(egui::Align::Center),
        |line| {
            // Строка занимает всю ширину панели.
            line.set_width(row.width);
            line.spacing_mut().item_spacing.x = LIST_TEXT_GAP;
            let whole_row = line.max_rect();
            // Рамка вокруг маленькой миниатюры теряется: выбранную строку видно по подложке.
            if row.selected {
                line.painter()
                    .rect_filled(whole_row, CARD_CORNER, config.theme.surface_raised);
            }
            // Миниатюра списка узкая: имя и состояние важнее картинки.
            let card = thumbnail(
                line,
                &row,
                Vec2::new(LIST_THUMBNAIL_WIDTH, LIST_THUMBNAIL_HEIGHT),
                whole_row,
                config,
                actions,
            );
            let picture_right = whole_row.left() + LIST_THUMBNAIL_WIDTH;
            let captions = Rect::from_min_max(
                Pos2::new(
                    picture_right + LIST_TEXT_GAP,
                    whole_row.center().y - LIST_THUMBNAIL_HEIGHT / 2.0,
                ),
                Pos2::new(
                    whole_row.right(),
                    whole_row.center().y + LIST_THUMBNAIL_HEIGHT / 2.0,
                ),
            );
            // Две строки подписи стоят вровень с миниатюрой.
            line.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(captions)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |text| {
                    text.spacing_mut().item_spacing.y = 1.0;
                    for (caption, size, color) in [
                        (row.entry.name.to_owned(), 12.0, config.theme.text_primary),
                        // Длительность готового файла либо состояние словами.
                        (detail_line(&row.entry), 10.5, config.theme.text_secondary),
                    ] {
                        text.add(
                            egui::Label::new(egui::RichText::new(caption).size(size).color(color))
                                .truncate()
                                .selectable(false),
                        );
                    }
                },
            );
            // Отклик миниатюры уходит вызывающему коду.
            card
        },
    );
    // Отдаём отклик миниатюры строки.
    inner.inner
}

// Собираем вторую строку подписи: длительность и состояние.
pub(super) fn detail_line(entry: &CardEntry<'_>) -> String {
    // Разбираем состояние: у отказа и работы состояние важнее длительности.
    match entry.state {
        // Файл ждёт очереди: длительности ещё нет.
        CardState::Queued => notices::CARD_STATE_QUEUED.to_string(),
        // Файл разбирается: длительности ещё нет.
        CardState::Probing => notices::CARD_STATE_PROBING.to_string(),
        // Разбор отказал: показываем причину словами.
        CardState::Failed { reason } => notices::card_failure_text(reason).to_string(),
        // Источник недоступен: файла на месте нет.
        CardState::Offline => notices::CARD_STATE_OFFLINE.to_string(),
        // Готовый источник: длительность известна, вид подтверждён разбором.
        CardState::Ready if let CardKind::Table { rows, .. } = entry.kind => match rows {
            1 => "Table, 1 row".to_owned(),
            rows => format!("Table, {rows} rows"),
        },
        CardState::Ready => match entry.duration {
            // Длительность пришла от разбора и записана в документ.
            Some(duration) => crate::state::format_timecode_short(duration),
            // Готовый источник без длительности недостижим: подстраховка честная.
            None => notices::CARD_STATE_READY.to_string(),
        },
    }
}

// Рисуем миниатюру карточки вместе с состоянием, перетаскиванием и действиями.
//
// Возвращаем отклик карточки: по нему панель решает, что карточку выбрали.
fn thumbnail(
    // Место отрисовки миниатюры.
    ui: &mut Ui,
    // Данные карточки.
    row: &CardRow<'_>,
    // Размер миниатюры.
    size: Vec2,
    // Карточка целиком, вместе с подписью: нажать и потащить можно за любое место.
    whole_card: Rect,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) -> Response {
    // Тело карточки рисуется одним кодом для всех состояний.
    let response = paint_card(ui, row, size, whole_card, config, actions);
    // Перетаскивается только готовый источник: из неразобранного файла клип не поставить.
    let material = row.entry.key.material();
    if let Some(material) = material.filter(|_| row.entry.state.is_usable()) {
        response.dnd_set_drag_payload(DraggedMaterial(material));
    }
    // Отдаём отклик карточки.
    response
}

/// Таблица в миниатюре: решётка с выделенной строкой имён.
fn draw_table(
    painter: &egui::Painter,
    rect: Rect,
    (rows, columns): (usize, usize),
    config: &AppConfig,
) {
    const MOST_ROWS: usize = 4;
    const MOST_COLUMNS: usize = 4;
    let area = rect.shrink2(rect.size() * Vec2::new(0.18, 0.2));
    let rows = rows.clamp(1, MOST_ROWS) + 1;
    let columns = columns.clamp(1, MOST_COLUMNS);
    let step = Vec2::new(area.width() / columns as f32, area.height() / rows as f32);
    let names = area.with_max_y(area.top() + step.y);
    painter.rect_filled(names, 0.0, config.theme.accent);
    let line = Stroke::new(1.0, config.theme.text_disabled);
    for row in 0..=rows {
        painter.hline(area.x_range(), area.top() + step.y * row as f32, line);
    }
    for column in 0..=columns {
        painter.vline(area.left() + step.x * column as f32, area.y_range(), line);
    }
}

// Рисуем тело карточки: заготовка кадра, состояние, рамка и действия.
fn paint_card(
    // Место отрисовки.
    ui: &mut Ui,
    // Данные карточки.
    row: &CardRow<'_>,
    // Размер миниатюры.
    size: Vec2,
    // Место, которое ловит нажатие и перетаскивание.
    whole_card: Rect,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) -> Response {
    // Место занимает миниатюра, а клик и перетаскивание ловит вся карточка.
    let (id, rect) = ui.allocate_space(size);
    let response = ui.interact(whole_card, id, Sense::click_and_drag());
    // Живописец миниатюры: фигуры не выходят за её пределы.
    let painter = ui.painter_at(rect);
    // Фон миниатюры: почти чёрный.
    painter.rect_filled(rect, CARD_CORNER, config.theme.media_bg);
    // Результат media service рисуется как texture или waveform; силуэт не выдаётся за данные файла.
    draw_media_visual(&painter, rect, row, config);
    // Тонкая внутренняя граница кадра.
    painter.rect_stroke(
        // Обводим прямоугольник миниатюры по кромке.
        rect.shrink(0.5),
        // Скругление границы.
        CARD_CORNER,
        // Тонкая обводка цветом рамки контролов.
        Stroke::new(1.0, config.theme.border_control),
        // Линия идёт строго по краю.
        StrokeKind::Inside,
    );
    // Признаки контрола: выделение карточки и полная доступность — карточку не выключают.
    let state = ControlState::of(
        &response,
        Selection::of(row.selected),
        Availability::enabled(),
    );
    // Рамка выделения рисуется всегда: у невыбранной карточки она прозрачная.
    // Она стоит снаружи миниатюры, поэтому живописец миниатюры её бы обрезал.
    ui.painter().rect_stroke(
        // Обводим с отступом наружу на точку.
        rect.expand(1.0),
        // Скругление рамки на точку больше.
        CARD_CORNER + 1.0,
        // Бирюзовая обводка только у выбранной карточки.
        selection_stroke(&config.theme, state, 2.0),
        // Линия идёт снаружи миниатюры.
        StrokeKind::Outside,
    );
    // Плашка состояния: подпись объясняет, что происходит с файлом.
    paint_state_badge(&painter, rect, &row.entry, config);
    // Кольцо клавиатурного фокуса: карточка обходится с клавиатуры как обычный контрол.
    draw_focus_ring(ui, rect, CARD_CORNER, state, config);
    // Доступное имя: имя файла и состояние.
    let caption = row.entry.name;
    let detail = detail_line(&row.entry);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            row.selected,
            format!("{caption}. {detail}"),
        )
    });
    // Действия рисуются после тела карточки: нажатие на кнопку достаётся кнопке.
    let buttons = card_actions_over(ui, rect, row, config, actions);
    // Над кнопкой карточки место занимает подсказка самой кнопки.
    if ui.rect_contains_pointer(buttons) {
        return response;
    }
    // Под карточкой длинное имя обрезано, а причина отказа не помещается вовсе.
    response.on_hover_text(format!("{caption}\n{detail}"))
}

// Рисуем плашку состояния на миниатюре.
fn paint_state_badge(
    // Живописец миниатюры.
    painter: &egui::Painter,
    // Прямоугольник миниатюры.
    rect: Rect,
    // Факты карточки: состояние и вид материала.
    entry: &CardEntry<'_>,
    // Конфиг темы.
    config: &AppConfig,
) {
    // Подпись плашки зависит от состояния.
    let label = match entry.state {
        // Файл ждёт очереди.
        CardState::Queued => notices::CARD_STATE_QUEUED,
        // Файл разбирается.
        CardState::Probing => notices::CARD_STATE_PROBING,
        CardState::Ready if entry.compound().is_some() => notices::CARD_COMPOUND,
        // Готовый источник: плашки нет, она закрывала бы миниатюру.
        CardState::Ready => return,
        // Файл недоступен: источник в документе, материала нет.
        CardState::Offline => notices::CARD_STATE_OFFLINE,
        // Разбор отказал.
        CardState::Failed { .. } => notices::CARD_STATE_FAILED,
    };
    // Ширина плашки считается по подписи: текст не должен вылезать за неё.
    let width = (label.len() as f32 * 5.6 + CARD_INSET * 2.0).min(rect.width() - CARD_INSET * 2.0);
    // Плашка стоит у левого нижнего угла миниатюры.
    let badge = Rect::from_min_size(
        // Положение плашки внутри миниатюры.
        Pos2::new(
            rect.left() + CARD_INSET,
            rect.bottom() - BADGE_HEIGHT - CARD_INSET,
        ),
        // Размер плашки по подписи.
        Vec2::new(width, BADGE_HEIGHT),
    );
    // Заливаем плашку полупрозрачным чёрным: подпись читается на любом силуэте.
    painter.rect_filled(badge, CornerRadius::same(3), config.theme.overlay_bg);
    // Подпись состояния по центру плашки.
    painter.text(
        // Центр плашки.
        badge.center(),
        // Текст центрируется по обеим осям.
        Align2::CENTER_CENTER,
        // Подпись состояния.
        label,
        // Мелкий шрифт.
        FontId::proportional(9.5),
        config.theme.overlay_text,
    );
}

// Рисуем действия карточки поверх миниатюры и отдаём занятое ими место.
fn card_actions_over(
    // Место отрисовки.
    ui: &mut Ui,
    // Прямоугольник миниатюры.
    rect: Rect,
    // Данные карточки.
    row: &CardRow<'_>,
    // Конфиг темы.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) -> Rect {
    // Полоса действий стоит у правого верхнего угла миниатюры.
    let bar = Rect::from_min_size(
        // Правый верхний угол с отступом.
        Pos2::new(
            rect.right() - CARD_INSET - CARD_BUTTON_SIZE,
            rect.top() + CARD_INSET,
        ),
        // Площадка под одну кнопку: остальные встают влево.
        Vec2::splat(CARD_BUTTON_SIZE),
    );
    // Действия рисуются отдельным слоем поверх миниатюры.
    let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(bar));
    // Кнопки идут справа налево: удаление у кромки, отмена и повтор левее.
    buttons.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |strip| {
        // Расстояние между кнопками.
        strip.spacing_mut().item_spacing.x = CARD_BUTTON_GAP;
        // Рисуем действия карточки.
        card_actions(strip, row, config, actions);
    });
    buttons.min_rect()
}

// Рисуем действия карточки: повтор отказавшего разбора, отмена работы и удаление источника.
//
// Одна функция на сетку и список: различается только место, куда её зовут. Повтор и отмена
// видны всегда — они касаются незавершённого файла. Удаление источника видно только у выбранной
// карточки: разрушительное действие не встречает пользователя случайным кликом.
fn card_actions(
    // Место отрисовки кнопок.
    ui: &mut Ui,
    // Данные карточки.
    row: &CardRow<'_>,
    // Конфиг темы.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) {
    // Разбираем состояние карточки: у каждого свои действия.
    match row.entry.state {
        // Отказавший разбор можно повторить, а негодный файл — убрать.
        CardState::Failed { .. } => {
            let dismiss = icon_button(
                ui,
                CARD_BUTTON_SIZE,
                IconKind::Close,
                config.theme.text_primary,
                Selection::Normal,
                notices::CARD_DISMISS_LABEL,
                config,
            );
            if dismiss.clicked()
                && let Some(import) = row.entry.import()
            {
                actions.push(LibraryAction::CancelImport { import });
            }
            // Повтор доступен, если раздел разбора объявлен исполнителем.
            let retry = icon_button_with(
                ui,
                IconKind::Reset,
                row.retry_available,
                notices::CARD_RETRY_LABEL,
                config,
            );
            // Нажатие просит повтор разбора.
            if retry.clicked()
                && let Some(import) = row.entry.import()
            {
                // Повтор уходит приложению: очередь импорта принадлежит ему.
                actions.push(LibraryAction::RetryImport { import });
            }
        }
        // Файл в очереди или в разборе можно отменить.
        CardState::Queued | CardState::Probing => {
            // Отмена доступна всегда: разбор идёт по просьбе пользователя.
            let cancel = icon_button(
                ui,
                CARD_BUTTON_SIZE,
                IconKind::Close,
                config.theme.text_primary,
                Selection::Normal,
                notices::CARD_CANCEL_LABEL,
                config,
            );
            // Нажатие просит отменить разбор.
            if cancel.clicked()
                && let Some(import) = row.entry.import()
            {
                // Отмена уходит приложению вместе со строкой очереди.
                actions.push(LibraryAction::CancelImport { import });
            }
        }
        // Offline source сначала предлагает relink: clips и ID сохраняются, путь меняет команда.
        CardState::Offline => {
            if let Some(media) = row.entry.media() {
                let relink = icon_button(
                    ui,
                    CARD_BUTTON_SIZE,
                    IconKind::Reset,
                    config.theme.text_primary,
                    Selection::Normal,
                    notices::CARD_RELINK_LABEL,
                    config,
                );
                if relink.leads_to(&["media.source.relink"]).clicked() {
                    actions.push(LibraryAction::RelinkSource { media });
                }
            }
            // Удаление остаётся доступно только у выбранной карточки, как и у ready source.
            if row.selected
                && let Some(media) = row.entry.media()
            {
                let remove = icon_button(
                    ui,
                    CARD_BUTTON_SIZE,
                    IconKind::Trash,
                    config.theme.text_primary,
                    Selection::Normal,
                    notices::CARD_REMOVE_LABEL,
                    config,
                );
                if remove.leads_to(&["media.remove"]).clicked() {
                    actions.push(LibraryAction::DeleteSource { media });
                }
            }
        }
        // Готовый источник можно убрать из библиотеки: политику решает приложение.
        CardState::Ready => {
            let removal = match row.entry.key.material() {
                Some(Material::Media(media)) => LibraryAction::DeleteSource { media },
                Some(Material::Compound(compound)) => LibraryAction::DeleteCompound { compound },
                None => return,
            };
            // Удаление видно только у выбранной карточки.
            if row.selected {
                let remove = icon_button(
                    ui,
                    CARD_BUTTON_SIZE,
                    IconKind::Trash,
                    config.theme.text_primary,
                    Selection::Normal,
                    notices::CARD_REMOVE_LABEL,
                    config,
                );
                if remove.leads_to(removal.leads_to()).clicked() {
                    // Политику удаления знает приложение: оно и объяснит отказ.
                    actions.push(removal);
                }
            }
        }
    }
}

// Значковая кнопка с доступностью: нужна повтору разбора, который может быть выключен.
fn icon_button_with(
    // Место отрисовки кнопки.
    ui: &mut Ui,
    // Значок кнопки.
    kind: IconKind,
    // Доступность кнопки вместе с причиной.
    availability: Availability,
    // Подпись кнопки: она же доступное имя.
    label: &str,
    // Конфиг темы.
    config: &AppConfig,
) -> Response {
    // Кнопка занимает место через слой контролов: выключенная не принимает ввод.
    let response = allocate_control(
        ui,
        Vec2::splat(CARD_BUTTON_SIZE),
        Sense::click(),
        availability,
    );
    // Значок рисуется тем же семейством, что и обычная значковая кнопка.
    let painter = ui.painter_at(response.rect);
    // Состояние кнопки собирается из отклика и доступности.
    let state = ControlState::of(&response, Selection::Normal, availability);
    // Семейство значковой кнопки: выключенная теряет подсветку.
    let style = ControlStyle::ghost(&config.theme);
    // Заливка под состоянием кнопки.
    painter.rect_filled(response.rect, CARD_CORNER, style.fill(state));
    // Значок внутри кнопки.
    draw_icon(
        &painter,
        Rect::from_center_size(
            response.rect.center(),
            Vec2::splat(icon_in(CARD_BUTTON_SIZE)),
        ),
        kind,
        style.text(state),
    );
    // Кольцо фокуса видно у доступной кнопки с фокусом.
    draw_focus_ring(ui, response.rect, CARD_CORNER, state, config);
    // Доступное имя вместе с причиной недоступности.
    report_button_accessibility(&response, availability, label);
    // Причина видна в подсказке выключенной кнопки.
    match availability.reason() {
        // Выключенная кнопка объясняет, чего не хватает.
        Some(reason) => response.on_disabled_hover_text(reason),
        // Доступной кнопке объяснять нечего.
        None => response.on_hover_text(label),
    }
}

/// Какую часть высоты карточки занимает значок вместо обложки.
const SIGN_SHARE: f32 = 0.4;

// Рисуем реальный результат media service или честное состояние ожидания и отказа.
fn draw_media_visual(
    // Живописец миниатюры.
    painter: &egui::Painter,
    // Прямоугольник миниатюры.
    rect: Rect,
    // Данные карточки и read-only visual result.
    row: &CardRow<'_>,
    // Тема называет цвета линии и подписи.
    config: &AppConfig,
) {
    if let CardKind::Table { rows, columns } = row.entry.kind {
        draw_table(painter, rect, (rows, columns), config);
        return;
    }
    // У графики из титров и фигур файла для обложки нет: пустая чёрная карточка выглядела бы сломанной.
    if row.entry.compound().is_some() && row.entry.picture.is_none() {
        let sign = Rect::from_center_size(rect.center(), Vec2::splat(rect.height() * SIGN_SHARE));
        draw_icon(
            painter,
            sign,
            IconKind::Graphics,
            config.theme.text_secondary,
        );
        return;
    }
    // Очередь импорта ещё не создала document source: только CardState описывает её визуально.
    if !row.has_media_source {
        return;
    }
    let CardKind::Media(kind) = row.entry.kind else {
        return;
    };
    // Первичный вид source определяет ожидаемый visual result.
    match kind {
        // Видеокарточка показывает provider texture, а не нарисованный силуэт.
        crate::model::media::MediaKind::Video => match row.thumbnail {
            // Texture готова: painter использует handle без копирования пикселей.
            Some(texture) => {
                // Вписываем кадр без искажения: вертикальный source получает letterbox, не stretch.
                let picture = fitted_texture_rect(rect, texture.size);
                // Кадр во всю карточку повторяет её углы; вписанный с полями остаётся прямым.
                let fills_card = (picture.size() - rect.size()).abs().max_elem() < 2.0;
                let (picture, radius) = if fills_card {
                    (rect, CARD_CORNER)
                } else {
                    (picture, 0.0)
                };
                painter.add(
                    egui::epaint::RectShape::filled(picture, radius, UNTINTED).with_texture(
                        texture.id,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    ),
                );
            }
            // Provider дал terminal failure: карточка называет отсутствие результата словами.
            None if row.media_unavailable => paint_media_notice(
                painter,
                rect,
                notices::LIBRARY_THUMBNAIL_UNAVAILABLE,
                config.theme.text_disabled,
            ),
            // Request ещё выполняется: ожидание не имитирует содержимое исходного файла.
            None => paint_media_notice(
                painter,
                rect,
                notices::LIBRARY_THUMBNAIL_LOADING,
                config.theme.text_secondary,
            ),
        },
        // Аудиокарточка показывает peaks provider, а не синусоидальную декорацию.
        crate::model::media::MediaKind::Audio => match row.waveform {
            // Peaks готовы: каждая точка задаёт реальный размах от provider.
            Some(waveform) => draw_waveform(
                painter,
                rect.shrink(1.0),
                waveform,
                config.theme.clip_waveform,
            ),
            // Provider дал terminal failure: карточка называет отсутствие результата словами.
            None if row.media_unavailable => paint_media_notice(
                painter,
                rect,
                notices::LIBRARY_WAVEFORM_UNAVAILABLE,
                config.theme.text_disabled,
            ),
            // Request ещё выполняется: ожидание не имитирует amplitude данных.
            None => paint_media_notice(
                painter,
                rect,
                notices::LIBRARY_WAVEFORM_LOADING,
                config.theme.text_secondary,
            ),
        },
    }
}

// Вписываем текстуру в карточку без изменения её aspect ratio.
fn fitted_texture_rect(
    // Границы карточки.
    bounds: Rect,
    // Геометрия texture в пикселях.
    texture_size: Vec2,
) -> Rect {
    // Texture с нулевой стороной невалидна, но защита не даёт painter получить NaN geometry.
    if texture_size.x <= 0.0 || texture_size.y <= 0.0 {
        return bounds;
    }
    // Единый scale вписывает весь кадр в обе стороны карточки.
    let scale = (bounds.width() / texture_size.x).min(bounds.height() / texture_size.y);
    // Центрирование образует честные полосы letterbox вокруг портретного или квадратного source.
    Rect::from_center_size(bounds.center(), texture_size * scale)
}

// Рисуем сообщение вместо выдуманной визуализации, когда результат пока недоступен.
fn paint_media_notice(
    // Живописец миниатюры.
    painter: &egui::Painter,
    // Прямоугольник миниатюры.
    rect: Rect,
    // Честная подпись состояния.
    label: &str,
    // Цвет соответствует loading или terminal failure состоянию.
    color: Color32,
) {
    // Подпись занимает центр и не маскируется под пиксели содержимого.
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(8.0),
        color,
    );
}

// Рисуем peaks настоящего waveform payload по всей ширине карточки.
fn draw_waveform(
    // Живописец миниатюры.
    painter: &egui::Painter,
    // Прямоугольник миниатюры.
    rect: Rect,
    // Peaks от provider, упорядоченные от начала source к концу.
    waveform: &Waveform,
    // Цвет waveform из темы приложения.
    color: Color32,
) {
    // Пустой payload не пытаемся превратить в декоративную волну.
    // Без точек provider не дал наблюдаемого waveform result.
    if waveform.peaks().is_empty() {
        paint_media_notice(painter, rect, notices::LIBRARY_WAVEFORM_EMPTY, color);
        return;
    }
    // Волну рисует общий для карточек и клипов таймлайна код.
    let path = SourcePath::straight(0.0, waveform.range().duration().as_secs_f64());
    crate::ui::waveform::paint(painter, rect, waveform, &path, &|_| 1.0, color);
}

// Проверяем pure geometry: portrait thumbnail не искажается в landscape карточке.
#[cfg(test)]
mod tests {
    // Импортируем helper и egui geometry из родительского модуля.
    use super::fitted_texture_rect;
    use egui::{Pos2, Rect, Vec2};

    // Портретный source сохраняет 9:16 и центрируется в 16:9 карточке.
    #[test]
    fn portrait_thumbnail_is_letterboxed_without_stretching() {
        // Landscape bounds типичной карточки сетки.
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 90.0));
        // Вертикальная texture из fixture vertical project.
        let texture_size = Vec2::new(90.0, 160.0);
        // Вписываем texture в bounds.
        let fitted = fitted_texture_rect(bounds, texture_size);
        // Высота полностью использует карточку.
        assert_eq!(fitted.height(), 90.0);
        // Ширина сохраняет отношение сторон 9:16, не растягиваясь до 160.
        assert_eq!(fitted.width(), 50.625);
        // Поля по бокам симметричны относительно центра карточки.
        assert_eq!(fitted.center(), bounds.center());
    }
}
