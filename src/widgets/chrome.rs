//! Общие нарисованные контролы: кнопки, слайдеры, переключатели, поле поиска.
//! Панели рисуют кнопки сами ради паритета; egui берём только для ввода текста.
//!
//! Все контролы идут одним путём: место занимает [`allocate_control`], состояние собирает
//! [`ControlState::of`], кольцо клавиатурного фокуса рисует [`focus_stroke`], а доступное имя
//! уходит программе чтения с экрана через `Response::widget_info`. Поэтому фокус виден, а
//! недоступный контрол молчит для мыши и клавиатуры без отдельных проверок в каждой панели.

use egui::{
    Align2, Color32, FontId, Frame, Margin, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, WidgetType,
};

use crate::config::AppConfig;
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, accessible_label, allocate_control,
    allocate_control_with_id, focus_stroke,
};
use crate::widgets::icons::{IconKind, draw_icon};

// Толщина кольца клавиатурного фокуса.
const FOCUS_RING_WIDTH: f32 = 1.5;
// Толщина рамки контролов с обводкой.
const BORDER_WIDTH: f32 = 1.0;

/// Нарисовать кольцо клавиатурного фокуса: у доступного контрола с фокусом, иначе прозрачное.
///
/// Одна функция на весь слой контролов: иначе кольцо рисовалось бы по-разному в панелях
/// и в виджетах. Скругление приходит от формы самого контрола.
pub fn draw_focus_ring(
    ui: &Ui,
    rect: Rect,
    corner_radius: f32,
    state: ControlState,
    config: &AppConfig,
) {
    // Живописец берётся у панели: контролы панелей рисуют себя в её слое.
    draw_focus_ring_in(ui.painter_at(rect), rect, corner_radius, state, config);
}

/// Нарисовать кольцо фокуса готовым живописцем.
///
/// Нужно там, где фигура рисуется не в своём `Ui`, а в общем живописце дорожки таймлайна:
/// клипы и заголовки дорожек рисуются одной областью, и взять для каждого отдельный `Ui`
/// значило бы завести лишние дочерние области. Реализация одна на оба пути.
pub fn draw_focus_ring_in(
    painter: egui::Painter,
    rect: Rect,
    corner_radius: f32,
    state: ControlState,
    config: &AppConfig,
) {
    // Прозрачная обводка ничего не меняет: контрол без фокуса выглядит как раньше.
    painter.rect_stroke(
        rect,
        corner_radius,
        focus_stroke(&config.theme, state, FOCUS_RING_WIDTH),
        StrokeKind::Inside,
    );
}

pub fn panel_frame(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::same(0))
        .stroke(Stroke::NONE)
}

/// Рамка поверхности панели: цвет внутри, зазор до соседей снаружи.
///
/// Зазор задаётся внешним отступом рамки, а не внутренним: egui измеряет размер панели вместе
/// с внешним отступом, поэтому ручка изменения размера лежит в зазоре, а содержимое панели
/// занимает всю поверхность без собственных отступов.
pub fn panel_surface_frame(fill: Color32, outer_margin: Margin) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::ZERO)
        .outer_margin(outer_margin)
        .stroke(Stroke::NONE)
}

pub fn panel_frame_with_margin(fill: Color32, margin: Margin) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(margin)
        .stroke(Stroke::NONE)
}

/// Самодокументируемые входные параметры значковой кнопки.
///
/// Availability намеренно передаётся отдельно: она описывает доступ к действию, а эти поля —
/// его внешний вид и смысл.
pub struct IconButtonSpec<'label> {
    pub size: f32,
    pub kind: IconKind,
    pub color: Color32,
    pub selection: Selection,
    pub tooltip: &'label str,
}

pub fn icon_button(
    ui: &mut Ui,
    size: f32,
    kind: IconKind,
    color: Color32,
    selection: Selection,
    tooltip: &str,
    config: &AppConfig,
) -> Response {
    icon_button_with(
        ui,
        IconButtonSpec {
            size,
            kind,
            color,
            selection,
            tooltip,
        },
        Availability::enabled(),
        config,
    )
}

/// Значковая кнопка с доступностью: недоступная сохраняет геометрию, но не получает ввод.
pub fn icon_button_with(
    ui: &mut Ui,
    spec: IconButtonSpec<'_>,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    let response = allocate_control(ui, Vec2::splat(spec.size), Sense::click(), availability);
    let rect = response.rect;
    let painter = ui.painter_at(rect);
    // Значковая кнопка заливается только в живых состояниях: подсветка, нажатие, включённость.
    let state = ControlState::of(&response, spec.selection, availability);
    painter.rect_filled(rect, 4.0, ControlStyle::ghost(&config.theme).fill(state));
    let square = Rect::from_center_size(rect.center(), Vec2::splat(spec.size * 0.58));
    draw_icon(&painter, square, spec.kind, spec.color);
    // Кольцо фокуса говорит, куда уйдёт ввод с клавиатуры.
    draw_focus_ring(ui, rect, 4.0, state, config);
    // Доступное имя берётся из подсказки: подпись кнопки видит и программа чтения с экрана.
    report_button_accessibility(&response, availability, spec.tooltip);
    match availability.reason() {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response.on_hover_text(spec.tooltip),
    }
}

// Размер акцентной кнопки выгрузки: его же используют панели для расчёта ширины ряда.
pub fn export_button_size() -> Vec2 {
    // Размер постоянен: подпись короткая и всегда одна и та же.
    Vec2::new(78.0, 26.0)
}

// Размер кнопки с подписью: его же используют панели для расчёта ширины ряда.
pub fn outline_button_size(label: &str) -> Vec2 {
    // Ширина складывается из значка, отступов и ширины подписи.
    let width = 24.0 + label.len() as f32 * 6.6;
    // Слишком узкая кнопка не читается: держим нижнюю границу.
    Vec2::new(width.max(72.0), 26.0)
}

pub fn export_button(ui: &mut Ui, config: &AppConfig) -> Response {
    let size = export_button_size();
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    // Акцентная кнопка светлеет под курсором и темнеет при нажатии, текст остаётся контрастным.
    let style = ControlStyle::accent(&config.theme);
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    painter.rect_filled(rect, 6.0, style.fill(state));
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Vec2::splat(14.0),
    );
    draw_icon(&painter, icon, IconKind::Export, style.text(state));
    painter.text(
        Pos2::new(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Export",
        FontId::proportional(12.5),
        style.text(state),
    );
    // Кольцо фокуса рисуется поверх заливки акцента.
    draw_focus_ring(ui, rect, 6.0, state, config);
    // Подпись кнопки служит и доступным именем.
    report_button_accessibility(&response, Availability::enabled(), "Export");
    response.on_hover_text("Export")
}

pub fn outline_button(ui: &mut Ui, kind: IconKind, label: &str, config: &AppConfig) -> Response {
    let size = outline_button_size(label);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    // Вторичная кнопка: своя заливка, своя подсветка, светлеющий текст не нужен.
    let style = ControlStyle::raised(&config.theme);
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    painter.rect_filled(rect, 6.0, style.fill(state));
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(BORDER_WIDTH, config.theme.border_control),
        StrokeKind::Inside,
    );
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Vec2::splat(13.0),
    );
    draw_icon(&painter, icon, kind, style.text(state));
    painter.text(
        Pos2::new(rect.left() + 27.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        style.text(state),
    );
    // Кольцо фокуса поверх рамки кнопки.
    draw_focus_ring(ui, rect, 6.0, state, config);
    // Подпись кнопки служит и доступным именем.
    report_button_accessibility(&response, Availability::enabled(), label);
    response.on_hover_text(label)
}

/// Акцентная кнопка с доступностью: недоступная объясняет причину и не принимает ввод.
///
/// Размер, начертание и значки те же, что у обычной акцентной кнопки: различается только
/// механика ввода. Место под контрол занимает [`allocate_control`], поэтому выключенная
/// кнопка молчит и для мыши, и для клавиатуры, а причина уходит в подсказку и доступное имя.
pub fn cyan_button_with(
    ui: &mut Ui,
    kind: IconKind,
    label: &str,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    let width = 28.0 + label.len() as f32 * 6.4;
    let size = Vec2::new(width.max(68.0), 24.0);
    let response = allocate_control(ui, size, Sense::click(), availability);
    let rect = response.rect;
    let painter = ui.painter_at(rect);
    // Второе акцентное семейство: клавиша воспроизведения и ввоз файлов.
    let style = ControlStyle::accent(&config.theme);
    let state = ControlState::of(&response, Selection::Normal, availability);
    painter.rect_filled(rect, 5.0, style.fill(state));
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + 12.0, rect.center().y),
        Vec2::splat(12.0),
    );
    draw_icon(&painter, icon, kind, style.text(state));
    painter.text(
        Pos2::new(rect.left() + 21.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        style.text(state),
    );
    // Кольцо фокуса рисуется поверх заливки акцента.
    draw_focus_ring(ui, rect, 5.0, state, config);
    // Подпись кнопки служит доступным именем, а причина — его дополнением.
    report_button_accessibility(&response, availability, label);
    // Причина недоступности видна в подсказке: выключенная кнопка не молчит о причине.
    match availability.reason() {
        // Выключенная кнопка объясняет, чего не хватает.
        Some(reason) => response.on_disabled_hover_text(reason),
        // Доступной кнопке объяснять нечего.
        None => response.on_hover_text(label),
    }
}

/// Размер тумблера.
pub const SWITCH_SIZE: Vec2 = Vec2::new(34.0, 18.0);

/// Рисует тумблер, но не ловит нажатия: в строке меню их принимает сама строка.
pub fn paint_switch(
    painter: &egui::Painter,
    rect: egui::Rect,
    state: ControlState,
    config: &AppConfig,
) {
    let style = ControlStyle::switch(&config.theme);
    painter.rect_filled(rect, 9.0, style.fill(state));
    let x = if state.is_selected() {
        rect.right() - 9.0
    } else {
        rect.left() + 9.0
    };
    painter.circle_filled(Pos2::new(x, rect.center().y), 7.0, style.text(state));
}

/// Тумблер с явной доступностью: выключенный контрол не получает мышь и клавиатуру.
///
/// Контрол сам объясняет, почему недоступен, а имя слышит программа чтения с экрана.
pub fn toggle_switch_with(
    ui: &mut Ui,
    on: Selection,
    label: &str,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    let response = allocate_control(ui, SWITCH_SIZE, Sense::click(), availability);
    let rect = response.rect;
    // Включённое положение приходит из модели как отметка Selection::Selected.
    let state = ControlState::of(&response, on, availability);
    paint_switch(&ui.painter_at(rect), rect, state, config);
    // Кольцо фокуса рисуется по форме дорожки тумблера.
    draw_focus_ring(ui, rect, 9.0, state, config);
    // Доступное имя и положение: переключатель сообщает, включён он или нет.
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Checkbox,
            availability.is_enabled(),
            state.is_selected(),
            label,
        )
    });
    match availability.reason() {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response,
    }
}

const SLIDER_KNOB_RADIUS: f32 = 6.0;

/// Дорожка ползунка с подписью: значение тянется мышью и меняет владелец значения.
///
/// Подпись нужна программе чтения с экрана: ползунок без имени неотличим от соседнего.
pub fn track_slider(
    ui: &mut Ui,
    value: &mut f32,
    range: core::ops::RangeInclusive<f32>,
    width: f32,
    label: &str,
    config: &AppConfig,
) -> Response {
    let name = SliderName {
        id: ui.make_persistent_id(label),
        label,
    };
    track_slider_with(
        ui,
        name,
        value,
        range,
        width,
        Availability::enabled(),
        config,
    )
}

/// Кто этот ползунок: постоянный номер для мыши и доступное имя.
#[derive(Clone, Copy)]
pub struct SliderName<'a> {
    pub id: egui::Id,
    pub label: &'a str,
}

/// Дорожка ползунка с доступностью свойства.
///
/// Путь ввода проходит через `allocate_control`, поэтому заблокированная дорожка не получает
/// изменение даже на уровне UI. Модель всё равно повторно проверяет замок как последний барьер.
///
/// Номер в `name` даёт вызывающий код. Номер из разметки сдвинулся бы, когда правка самого ползунка
/// убирает строку над ним, и мышь потеряла бы его посреди движения.
pub fn track_slider_with(
    ui: &mut Ui,
    name: SliderName<'_>,
    value: &mut f32,
    range: core::ops::RangeInclusive<f32>,
    width: f32,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    let size = Vec2::new(width, 18.0);
    let mut response =
        allocate_control_with_id(ui, name.id, size, Sense::click_and_drag(), availability);
    let rect = response.rect;
    let painter = ui.painter_at(rect);
    // Дорожка короче места на радиус бегунка с каждой стороны: в крайних положениях он виден целиком.
    let length = (rect.width() - 2.0 * SLIDER_KNOB_RADIUS).max(1.0);
    let track = Rect::from_center_size(rect.center(), Vec2::new(length, 3.0));
    painter.rect_filled(track, 2.0, config.theme.slider_track);
    let minimum = *range.start();
    let maximum = *range.end();
    let knob_x =
        track.left() + track.width() * ((*value - minimum) / (maximum - minimum)).clamp(0.0, 1.0);
    if availability.is_enabled()
        && let Some(grip) = slider_grip(ui, &response, knob_x)
        && let Some(pos) = response.interact_pointer_pos()
    {
        let next = ((pos.x - grip - track.left()) / track.width()).clamp(0.0, 1.0);
        let moved = minimum + next * (maximum - minimum);
        // egui не видит, что виджет сменил число: без отметки `changed()` у владельца всегда ложь,
        // и ползунок двигался бы впустую.
        if moved != *value {
            *value = moved;
            response.mark_changed();
        }
    }
    let t = ((*value - minimum) / (maximum - minimum)).clamp(0.0, 1.0);
    let filled = Rect::from_min_max(
        track.left_top(),
        Pos2::new(track.left() + track.width() * t, track.bottom()),
    );
    painter.rect_filled(filled, 2.0, config.theme.slider_fill);
    let knob = Pos2::new(track.left() + track.width() * t, rect.center().y);
    painter.circle_filled(knob, SLIDER_KNOB_RADIUS, config.theme.slider_knob);
    // Кольцо фокуса обводит всю дорожку: по ней видно положение ползунка.
    let state = ControlState::of(&response, Selection::Normal, availability);
    draw_focus_ring(ui, rect, 4.0, state, config);
    // Доступное имя и число: ползунок сообщает и название свойства, и текущее значение.
    response.widget_info(|| {
        WidgetInfo::slider(availability.is_enabled(), f64::from(*value), name.label)
    });
    match availability.reason() {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response,
    }
}

/// На сколько точек мышь держит бегунок в стороне от его центра; `None` — двигать нечего.
///
/// Взятый бегунок остаётся под рукой, а не прыгает центром к указателю. Нажатие мимо него
/// переносит бегунок в эту точку.
fn slider_grip(ui: &Ui, response: &Response, knob_x: f32) -> Option<f32> {
    let from_knob = |x: f32| {
        let distance = x - knob_x;
        (distance.abs() <= SLIDER_KNOB_RADIUS).then_some(distance)
    };
    if response.clicked() {
        let clicked = response.interact_pointer_pos()?;
        // Щелчок по самому бегунку значения не меняет.
        return from_knob(clicked.x).is_none().then_some(0.0);
    }
    if response.drag_started() {
        let pressed = ui.input(|input| input.pointer.press_origin())?;
        let grip = from_knob(pressed.x).unwrap_or(0.0);
        ui.data_mut(|memory| memory.insert_temp(response.id, grip));
    }
    response
        .dragged()
        .then(|| ui.data(|memory| memory.get_temp(response.id)))
        .flatten()
}

/// Сторона крестика, очищающего поиск.
const SEARCH_CLEAR_SIZE: f32 = 20.0;

/// Строка поиска. Запрос очищает крестик справа или `Escape` во время набора.
pub fn search_field(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    clear_label: &str,
    config: &AppConfig,
) {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 6.0;
        let height = 26.0;
        let width = row.available_width();
        let (rect, _) = row.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = row.painter_at(rect);
        painter.rect_filled(rect, 6.0, config.theme.field_bg);
        painter.rect_stroke(
            rect,
            6.0,
            Stroke::new(BORDER_WIDTH, config.theme.field_border),
            StrokeKind::Inside,
        );
        let lens = Rect::from_center_size(
            Pos2::new(rect.left() + 14.0, rect.center().y),
            Vec2::splat(12.0),
        );
        draw_icon(
            &painter,
            lens,
            IconKind::Search,
            config.theme.text_secondary,
        );
        let field = Rect::from_min_max(
            Pos2::new(rect.left() + 26.0, rect.top() + 3.0),
            // Место крестика занято всегда: иначе текст прыгал бы с первой буквой.
            Pos2::new(rect.right() - SEARCH_CLEAR_SIZE - 6.0, rect.bottom() - 3.0),
        );
        let response = row.scope_builder(egui::UiBuilder::new().max_rect(field), |inner| {
            inner.add(
                egui::TextEdit::singleline(text)
                    .frame(Frame::NONE)
                    .hint_text(hint)
                    .desired_width(field.width()),
            )
        });
        // Escape egui разбирает сам и до отрисовки снимает фокус с поля.
        let escaped =
            response.inner.lost_focus() && row.input(|input| input.key_pressed(egui::Key::Escape));
        if escaped {
            text.clear();
        }
        if text.is_empty() {
            return;
        }
        let clear = Rect::from_center_size(
            Pos2::new(
                rect.right() - SEARCH_CLEAR_SIZE / 2.0 - 3.0,
                rect.center().y,
            ),
            Vec2::splat(SEARCH_CLEAR_SIZE),
        );
        let button = row.scope_builder(egui::UiBuilder::new().max_rect(clear), |inner| {
            icon_button(
                inner,
                SEARCH_CLEAR_SIZE,
                IconKind::Close,
                config.theme.text_secondary,
                Selection::Normal,
                clear_label,
                config,
            )
        });
        if button.inner.clicked() {
            text.clear();
        }
    });
}

pub fn logo(ui: &mut Ui, config: &AppConfig) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 5.0, config.theme.accent);
    let triangle = vec![
        Pos2::new(rect.left() + 7.0, rect.top() + 5.5),
        Pos2::new(rect.right() - 5.5, rect.center().y),
        Pos2::new(rect.left() + 7.0, rect.bottom() - 5.5),
    ];
    painter.add(egui::Shape::convex_polygon(
        triangle,
        config.theme.on_accent,
        Stroke::NONE,
    ));
}

/// Объявить кнопку программе чтения с экрана: роль, доступность и подпись.
///
/// Подсказка и доступное имя совпадают: то, что зрячий пользователь видит при наведении,
/// программа чтения с экрана читает при переходе фокуса.
pub fn report_button_accessibility(response: &Response, availability: Availability, label: &str) {
    // Имя собирается только тогда, когда его спрашивают.
    response.widget_info(|| {
        // Число и причину недоступности добавляет общий слой контролов.
        WidgetInfo::labeled(
            WidgetType::Button,
            availability.is_enabled(),
            accessible_label(label, availability),
        )
    });
}
