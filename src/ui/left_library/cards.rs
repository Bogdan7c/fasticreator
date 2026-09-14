//! Карточка библиотеки: сетка и список, состояния и действия прямо на карточке.
//!
//! Карточка рисует **состояние**, а не только имя файла: файл в очереди, разбор идёт, источник
//! недоступен или разбор отказал. Поэтому у состояний разные подписи, а у отказа ещё и кнопка
//! повтора: «не получилось» без возможности повторить было бы тупиком.
//!
//! Перетаскивание карточки начинается здесь же: переносится адрес источника
//! ([`DraggedMedia`]), а не копия материала. Карточка незавершённого импорта не перетаскивается:
//! клип нельзя поставить из файла, который ещё не стал источником документа.
//!
//! Клик по карточке выбирает её, а решает об этом панель: рендер возвращает отклик карточки,
//! а не меняет состояние сам. Действия карточки рисуются поверх миниатюры и **после** её тела,
//! поэтому нажатие на кнопку достаётся кнопке, а не карточке.
//!
//! Тексты живут в `ui::notices`; здесь их нет.

// Импортируем геометрию, живописца и отклик карточки.
use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

// Импортируем конфиг темы и размеров: цвета и отступы берутся из него.
use crate::config::AppConfig;
// Импортируем карточку и её состояние.
use crate::library::{CardEntry, CardState, DraggedMedia};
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
// Высота строки списка: миниатюра и две строки подписи.
const LIST_ROW_HEIGHT: f32 = 46.0;
// Скругление миниатюры и рамки.
const CARD_CORNER: f32 = 4.0;
// Отступ содержимого от кромки миниатюры.
const CARD_INSET: f32 = 4.0;
// Высота плашки состояния.
const BADGE_HEIGHT: f32 = 14.0;
// Размер кнопок карточки: повтор, отмена и удаление.
const CARD_BUTTON_SIZE: f32 = 18.0;
// Расстояние между кнопками карточки.
const CARD_BUTTON_GAP: f32 = 2.0;

// Данные одного ряда карточки: что рисуем и в каком виде.
pub(super) struct CardRow<'a> {
    // Факты карточки: имя, вид, длительность и состояние.
    pub entry: CardEntry<'a>,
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
    // Карточка идёт сверху вниз: миниатюра, затем подпись.
    let inner = ui.vertical(|cell| {
        // Ширина карточки задана панелью: ряд не вылезает за край.
        cell.set_width(row.width);
        // Миниатюра с состояниями, перетаскиванием и действиями.
        let card = thumbnail(
            cell,
            &row,
            row.width,
            row.width * THUMBNAIL_RATIO,
            config,
            actions,
        );
        // Подпись карточки: имя файла.
        cell.add(
            eframe::egui::Label::new(
                eframe::egui::RichText::new(row.entry.name)
                    .size(11.0)
                    .color(config.theme.text_secondary),
            )
            .truncate(),
        );
        // Отклик миниатюры уходит вызывающему коду.
        card
    });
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
    ui.horizontal(|line| {
        // Строка занимает всю ширину панели.
        line.set_width(row.width);
        // Миниатюра списка узкая: имя и состояние важнее картинки.
        let card = thumbnail(
            line,
            &row,
            LIST_THUMBNAIL_WIDTH,
            LIST_THUMBNAIL_HEIGHT,
            config,
            actions,
        );
        // Подписи занимают остаток строки и растягивают её на высоту ряда.
        line.vertical(|text| {
            // Высота ряда держится подписью: миниатюра в списке низкая.
            text.set_min_height(LIST_ROW_HEIGHT - 8.0);
            // Имя файла — первая строка подписи.
            text.add(
                eframe::egui::Label::new(
                    eframe::egui::RichText::new(row.entry.name)
                        .size(12.0)
                        .color(config.theme.text_primary),
                )
                .truncate(),
            );
            // Вторая строка: длительность и состояние словами.
            text.add(
                eframe::egui::Label::new(
                    eframe::egui::RichText::new(detail_line(&row.entry))
                        .size(10.5)
                        .color(config.theme.text_secondary),
                )
                .truncate(),
            );
        });
        // Отклик миниатюры уходит вызывающему коду.
        card
    })
    .inner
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
        CardState::Ready => match entry.duration {
            // Длительность пришла от разбора и записана в документ.
            Some(duration) => format!(
                "{} · {}",
                notices::CARD_STATE_READY,
                label_duration(duration)
            ),
            // Готовый источник без длительности недостижим: подстраховка честная.
            None => notices::CARD_STATE_READY.to_string(),
        },
    }
}

// Готовим подпись длительности в минутах и секундах.
fn label_duration(duration: crate::model::time::Time) -> String {
    // Секунды документа: длительность источника неотрицательна.
    let total = duration.as_secs_f64().max(0.0);
    // Целые минуты подписи.
    let minutes = (total / 60.0).floor() as u64;
    // Остаток секунд округляется до целой: подпись карточки не измерительный прибор.
    let seconds = (total - minutes as f64 * 60.0).round() as u64;
    // Отдаём подпись в привычном виде.
    format!("{minutes:02}:{seconds:02}")
}

// Рисуем миниатюру карточки вместе с состоянием, перетаскиванием и действиями.
//
// Возвращаем отклик карточки: по нему панель решает, что карточку выбрали.
fn thumbnail(
    // Место отрисовки миниатюры.
    ui: &mut Ui,
    // Данные карточки.
    row: &CardRow<'_>,
    // Ширина миниатюры.
    width: f32,
    // Высота миниатюры.
    height: f32,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) -> Response {
    // Размер миниатюры: отклик и отрисовка идут по одному прямоугольнику.
    let size = Vec2::new(width, height);
    // Тело карточки рисуется одним кодом для всех состояний.
    let response = paint_card(ui, row, size, config, actions);
    // Перетаскивается только готовый источник: из неразобранного файла клип не поставить.
    if let Some(media) = row.entry.media().filter(|_| row.entry.state.is_usable()) {
        // Карточка сама объявляет, что переносит: адрес источника, а не копию материала.
        //
        // Payload ставит тот же отклик, который ловит клик: иначе перетаскивание и выбор
        // карточки спорили бы за один прямоугольник двумя виджетами.
        response.dnd_set_drag_payload(DraggedMedia(media));
    }
    // Отдаём отклик карточки.
    response
}

// Рисуем тело карточки: заготовка кадра, состояние, рамка и действия.
fn paint_card(
    // Место отрисовки.
    ui: &mut Ui,
    // Данные карточки.
    row: &CardRow<'_>,
    // Размер миниатюры.
    size: Vec2,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Намерения, собранные за кадр.
    actions: &mut Vec<LibraryAction>,
) -> Response {
    // Место миниатюры: клик и перетаскивание ловятся здесь.
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    // Живописец миниатюры: фигуры не выходят за её пределы.
    let painter = ui.painter_at(rect);
    // Фон миниатюры: почти чёрный, как в оригинале.
    painter.rect_filled(rect, CARD_CORNER, Color32::from_rgb(10, 12, 14));
    // Силуэт кадра: заглушка, пока настоящие миниатюры не придут от медиасервиса (шаг 13).
    draw_placeholder(&painter, rect, row.entry.kind);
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
    painter.rect_stroke(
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
    paint_state_badge(&painter, rect, row.entry.state, config);
    // Кольцо клавиатурного фокуса: карточка обходится с клавиатуры как обычный контрол.
    draw_focus_ring(ui, rect, CARD_CORNER, state, config);
    // Доступное имя: имя файла и состояние.
    let caption = row.entry.name;
    let detail = detail_line(&row.entry);
    response.widget_info(|| {
        eframe::egui::WidgetInfo::selected(
            eframe::egui::WidgetType::Button,
            true,
            row.selected,
            format!("{caption}. {detail}"),
        )
    });
    // Действия рисуются после тела карточки: нажатие на кнопку достаётся кнопке.
    card_actions_over(ui, rect, row, config, actions);
    // Отдаём отклик карточки вызывающему коду.
    response
}

// Рисуем плашку состояния на миниатюре.
fn paint_state_badge(
    // Живописец миниатюры.
    painter: &eframe::egui::Painter,
    // Прямоугольник миниатюры.
    rect: Rect,
    // Состояние карточки.
    state: CardState,
    // Конфиг темы.
    config: &AppConfig,
) {
    // Подпись плашки зависит от состояния.
    let label = match state {
        // Файл ждёт очереди.
        CardState::Queued => notices::CARD_STATE_QUEUED,
        // Файл разбирается.
        CardState::Probing => notices::CARD_STATE_PROBING,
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
    painter.rect_filled(badge, CornerRadius::same(3), Color32::from_black_alpha(190));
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
        // Светлый текст.
        config.theme.text_primary,
    );
}

// Рисуем действия карточки поверх миниатюры.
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
) {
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
    let mut buttons = ui.new_child(eframe::egui::UiBuilder::new().max_rect(bar));
    // Кнопки идут справа налево: удаление у кромки, отмена и повтор левее.
    buttons.with_layout(
        eframe::egui::Layout::right_to_left(eframe::egui::Align::TOP),
        |strip| {
            // Расстояние между кнопками.
            strip.spacing_mut().item_spacing.x = CARD_BUTTON_GAP;
            // Рисуем действия карточки.
            card_actions(strip, row, config, actions);
        },
    );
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
        // Отказавший разбор можно повторить.
        CardState::Failed { .. } => {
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
        // Готовый источник можно убрать из библиотеки: политику решает приложение.
        CardState::Ready | CardState::Offline => {
            // Удаление видно только у выбранной карточки.
            if row.selected
                && let Some(media) = row.entry.media()
            {
                // Кнопка удаления рисуется значком корзины.
                let remove = icon_button(
                    ui,
                    CARD_BUTTON_SIZE,
                    IconKind::Trash,
                    config.theme.text_primary,
                    Selection::Normal,
                    notices::CARD_REMOVE_LABEL,
                    config,
                );
                // Нажатие просит убрать источник.
                if remove.clicked() {
                    // Удаление уходит приложению: оно знает политику и объяснит отказ.
                    actions.push(LibraryAction::DeleteSource { media });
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
        Rect::from_center_size(response.rect.center(), Vec2::splat(CARD_BUTTON_SIZE * 0.58)),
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

// Рисуем заглушку кадра: силуэт сцены вместо настоящей миниатюры.
fn draw_placeholder(
    // Живописец миниатюры.
    painter: &eframe::egui::Painter,
    // Прямоугольник миниатюры.
    rect: Rect,
    // Вид материала: у звука силуэт другой.
    kind: crate::model::media::MediaKind,
) {
    // Разбираем вид материала: звук рисуется волной, видео — сценой.
    match kind {
        // Видеоматериал: две фигуры сцены и полоса переднего плана.
        crate::model::media::MediaKind::Video => {
            // Дальняя фигура сцены.
            painter.circle_filled(
                // Центр фигуры левее середины кадра.
                Pos2::new(
                    rect.left() + rect.width() * 0.35,
                    rect.top() + rect.height() * 0.45,
                ),
                // Радиус от ширины миниатюры.
                rect.width() * 0.14,
                // Приглушённый зеленоватый цвет.
                Color32::from_rgb(38, 52, 44),
            );
            // Ближняя фигура сцены.
            painter.circle_filled(
                // Центр второй фигуры правее середины.
                Pos2::new(
                    rect.left() + rect.width() * 0.65,
                    rect.top() + rect.height() * 0.5,
                ),
                // Второй радиус поменьше.
                rect.width() * 0.11,
                // Второй оттенок силуэта.
                Color32::from_rgb(52, 58, 52),
            );
            // Полоса переднего плана занимает нижнюю треть.
            painter.rect_filled(
                // Полоса идёт по нижней части миниатюры.
                Rect::from_min_max(
                    // Левый верхний угол полосы.
                    Pos2::new(rect.left(), rect.top() + rect.height() * 0.68),
                    // Правый нижний угол миниатюры.
                    rect.right_bottom(),
                ),
                // Скругление снизу задаётся малой величиной.
                2.0,
                // Тёмный цвет переднего плана.
                Color32::from_rgb(20, 24, 22),
            );
        }
        // Звуковой материал: волна из вертикальных отрезков.
        crate::model::media::MediaKind::Audio => {
            // Число столбиков волны: по ширине миниатюры.
            let columns = 9;
            // Середина миниатюры: от неё растут столбики.
            let middle = rect.center().y;
            // Столбики идут по ширине с равным шагом.
            for index in 0..columns {
                // Доля столбика по ширине миниатюры.
                let fraction = (index as f32 + 0.5) / columns as f32;
                // Высота столбика меняется по синусу: волна выглядит волной.
                let amplitude = 0.3 + 0.7 * (fraction * core::f32::consts::PI).sin();
                // Горизонталь столбика внутри миниатюры.
                let x = rect.left() + rect.width() * fraction;
                // Полувысота столбика в точках.
                let half = rect.height() * amplitude * 0.35;
                // Рисуем столбик волны.
                painter.line_segment(
                    // Столбик идёт вверх и вниз от середины.
                    [Pos2::new(x, middle - half), Pos2::new(x, middle + half)],
                    // Обводка столбика.
                    Stroke::new(1.4, Color32::from_rgb(70, 120, 110)),
                );
            }
        }
    }
}
