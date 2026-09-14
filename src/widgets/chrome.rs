//! Общие нарисованные контролы: кнопки, слайдеры, переключатели, поле поиска.
//! Панели рисуют кнопки сами ради паритета; egui берём только для ввода текста.
//!
//! Все контролы идут одним путём: место занимает [`allocate_control`], состояние собирает
//! [`ControlState::of`], кольцо клавиатурного фокуса рисует [`focus_stroke`], а доступное имя
//! уходит программе чтения с экрана через `Response::widget_info`. Поэтому фокус виден, а
//! недоступный контрол молчит для мыши и клавиатуры без отдельных проверок в каждой панели.

use eframe::egui::{
    Align2, Color32, FontId, Frame, Margin, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, WidgetType,
};

use crate::config::AppConfig;
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, accessible_label, allocate_control,
    focus_stroke,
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
    painter: eframe::egui::Painter,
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

pub fn panel_frame_with_margin(fill: Color32, margin: Margin) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(margin)
        .stroke(Stroke::NONE)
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
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let painter = ui.painter_at(rect);
    // Значковая кнопка заливается только в живых состояниях: подсветка, нажатие, включённость.
    let state = ControlState::of(&response, selection, Availability::enabled());
    painter.rect_filled(rect, 4.0, ControlStyle::ghost(&config.theme).fill(state));
    let square = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.58));
    draw_icon(&painter, square, kind, color);
    // Кольцо фокуса говорит, куда уйдёт ввод с клавиатуры.
    draw_focus_ring(ui, rect, 4.0, state, config);
    // Доступное имя берётся из подсказки: подпись кнопки видит и программа чтения с экрана.
    report_button_accessibility(&response, Availability::enabled(), tooltip);
    response.on_hover_text(tooltip)
}

// Размер акцентной кнопки выгрузки: его же используют панели для расчёта ширины ряда.
pub fn export_button_size() -> Vec2 {
    // Размер постоянен: подпись короткая и всегда одна и та же.
    Vec2::new(78.0, 26.0)
}

// Размер кнопки с подписью: его же используют панели для расчёта ширины ряда.
pub fn outline_button_size(label: &str) -> Vec2 {
    // Ширина складывается из значка, отступов и ширины подписи.
    let width = 18.0 + label.len() as f32 * 6.6;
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
        Pos2::new(rect.left() + 13.0, rect.center().y),
        Vec2::splat(13.0),
    );
    draw_icon(&painter, icon, kind, style.text(state));
    painter.text(
        Pos2::new(rect.left() + 22.0, rect.center().y),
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

/// Тумблер с подписью: включённое положение приходит из модели как [`Selection::Selected`].
///
/// Подпись нужна и рядом с тумблером, и программе чтения с экрана, поэтому она здесь:
/// безымянный переключатель на слух неотличим от соседнего.
pub fn toggle_switch(ui: &mut Ui, on: Selection, label: &str, config: &AppConfig) -> Response {
    let size = Vec2::new(34.0, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    // Включённое положение приходит из модели как отметка Selection::Selected.
    let state = ControlState::of(&response, on, Availability::enabled());
    let style = ControlStyle::switch(&config.theme);
    painter.rect_filled(rect, 9.0, style.fill(state));
    let x = if state.is_selected() {
        rect.right() - 9.0
    } else {
        rect.left() + 9.0
    };
    painter.circle_filled(Pos2::new(x, rect.center().y), 7.0, style.text(state));
    // Кольцо фокуса рисуется по форме дорожки тумблера.
    draw_focus_ring(ui, rect, 9.0, state, config);
    // Доступное имя и положение: переключатель сообщает, включён он или нет.
    // Доступность здесь полная: панели не выключают тумблеры, а выключенный контрол
    // прошёл бы через allocate_control и объявил бы себя сам.
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, true, state.is_selected(), label)
    });
    response
}

pub fn keyframe_diamond(ui: &mut Ui, config: &AppConfig) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Ромб ключевого кадра: серый в покое, бирюзовый под курсором.
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    let color = ControlStyle::accent_hint(&config.theme).text(state);
    draw_icon(&painter, rect.shrink(2.0), IconKind::Diamond, color);
    // Кольцо фокуса видно и на маленьком ромбе.
    draw_focus_ring(ui, rect, 3.0, state, config);
    // Доступное имя ромба: подсказка объясняет то же самое зрячему пользователю.
    report_button_accessibility(&response, Availability::enabled(), "Keyframe");
    response.on_hover_text("Keyframe")
}

pub fn reset_button(ui: &mut Ui, config: &AppConfig) -> Response {
    icon_button(
        ui,
        18.0,
        IconKind::Reset,
        config.theme.text_secondary,
        // Сброс включается кликом, отметки модели у него нет.
        Selection::Normal,
        "Reset",
        config,
    )
}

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
    let size = Vec2::new(width, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 3.0));
    painter.rect_filled(track, 2.0, config.theme.slider_track);
    let minimum = *range.start();
    let maximum = *range.end();
    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let next = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *value = minimum + next * (maximum - minimum);
        }
    }
    let t = ((*value - minimum) / (maximum - minimum)).clamp(0.0, 1.0);
    let filled = Rect::from_min_max(
        track.left_top(),
        Pos2::new(track.left() + track.width() * t, track.bottom()),
    );
    painter.rect_filled(filled, 2.0, config.theme.slider_fill);
    let knob = Pos2::new(rect.left() + rect.width() * t, rect.center().y);
    painter.circle_filled(knob, 6.0, config.theme.slider_knob);
    // Кольцо фокуса обводит всю дорожку: по ней видно положение ползунка.
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    draw_focus_ring(ui, rect, 4.0, state, config);
    // Доступное имя и число: ползунок сообщает и название свойства, и текущее значение.
    // Доступность здесь полная: панели рисуют только работающие ползунки.
    response.widget_info(|| WidgetInfo::slider(true, f64::from(*value), label));
    response
}

pub fn pill_tab(ui: &mut Ui, label: &str, selection: Selection, config: &AppConfig) -> Response {
    let width = (label.len() as f32 * 7.2 + 18.0).max(58.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Вкладка-плашка: заливка появляется под курсором, у нажатой и у выбранной.
    let state = ControlState::of(&response, selection, Availability::enabled());
    let style = ControlStyle::tab_pill(&config.theme);
    painter.rect_filled(rect, 5.0, style.fill(state));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        style.text(state),
    );
    // Кольцо фокуса обводит плашку целиком.
    draw_focus_ring(ui, rect, 5.0, state, config);
    // Доступное имя вкладки и её выбранность.
    report_option_accessibility(&response, selection, label);
    response
}

pub fn text_tab(ui: &mut Ui, label: &str, selection: Selection, config: &AppConfig) -> Response {
    let width = (label.len() as f32 * 7.4 + 12.0).max(44.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Вкладка одной подписью: заливки нет, цвет текста несёт всё состояние.
    let state = ControlState::of(&response, selection, Availability::enabled());
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        ControlStyle::tab_text(&config.theme).text(state),
    );
    // Кольцо фокуса обводит подпись вкладки.
    draw_focus_ring(ui, rect, 4.0, state, config);
    // Доступное имя вкладки и её выбранность.
    report_option_accessibility(&response, selection, label);
    response
}

pub fn search_field(ui: &mut Ui, text: &mut String, tooltip: &str, config: &AppConfig) {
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
            Pos2::new(rect.right() - 6.0, rect.bottom() - 3.0),
        );
        row.scope_builder(eframe::egui::UiBuilder::new().max_rect(field), |inner| {
            inner.add(
                eframe::egui::TextEdit::singleline(text)
                    .frame(Frame::NONE)
                    .hint_text(tooltip)
                    .desired_width(field.width()),
            );
        });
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
    painter.add(eframe::egui::Shape::convex_polygon(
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

/// Объявить переключатель вкладки: роль и признак выбранности.
fn report_option_accessibility(response: &Response, selection: Selection, label: &str) {
    // Имя и выбранность нужны программе чтения с экрана, чтобы отличить активную вкладку.
    // Доступность здесь полная: вкладки панелей не выключаются.
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selection.is_selected(),
            label,
        )
    });
}
