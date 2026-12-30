//! Общие нарисованные контролы: кнопки, слайдеры, переключатели, поле поиска.
//! Панели рисуют кнопки сами ради паритета; egui берём только для ввода текста.
//!
//! Все контролы идут одним путём: место занимает [`allocate_control`], состояние собирает
//! [`ControlState::of`], кольцо клавиатурного фокуса рисует [`focus_stroke`], а доступное имя
//! уходит программе чтения с экрана через `Response::widget_info`. Поэтому фокус виден, а
//! недоступный контрол молчит для мыши и клавиатуры без отдельных проверок в каждой панели.

use egui::{
    Color32, Context, Frame, Id, Margin, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, WidgetType,
};

use crate::config::AppConfig;
use crate::model::volume_scale;
use crate::theme::shape::{
    BUTTON_HEIGHT, CONTROL_RADIUS, LOGO, SMALL_ICON, SMALL_RADIUS, TINY_ICON, icon_in,
};
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, accessible_label, allocate_control,
    allocate_control_with_id, focus_stroke,
};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::shapes::paint_scope_hues;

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
    painter.rect_filled(
        rect,
        SMALL_RADIUS,
        ControlStyle::ghost(&config.theme).fill(state),
    );
    let square = Rect::from_center_size(rect.center(), Vec2::splat(icon_side(&spec)));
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

/// Квадрат набора занимает почти всё поле, а крестик и чёрточка — только его середину. В меньшем
/// поле квадрат выходит с ними одной величины, и кнопки окна смотрятся ровным рядом.
const fn icon_side(spec: &IconButtonSpec<'_>) -> f32 {
    match spec.kind {
        IconKind::Maximize => TINY_ICON,
        _ => icon_in(spec.size),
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
        scale: SliderScale::Linear,
        track: SliderTrack::Filled,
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
    pub scale: SliderScale,
    pub track: SliderTrack,
}

/// Как выглядит дорожка ползунка.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SliderTrack {
    /// Закрашена слева до ручки.
    Filled,
    /// Переходит из цвета в цвет: видно, куда ведёт каждая сторона.
    Colors([Color32; 2]),
    /// Весь круг оттенков, как он лежит на векторскопе: слева и справа красный.
    Hues,
}

/// Как место на дорожке ползунка связано с числом.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SliderScale {
    #[default]
    Linear,
    /// Равный ход — равный множитель: вдвое быстрее и вдвое медленнее стоят одинаково далеко
    /// от единицы. Диапазон обязан быть больше нуля.
    Logarithmic,
    /// Громкость в децибелах: тот же ход, что у ползунков микшера. Диапазон — вся шкала.
    Volume,
}

impl SliderScale {
    fn share_of(self, value: f32, range: &core::ops::RangeInclusive<f32>) -> f32 {
        let (low, high) = (*range.start(), *range.end());
        let share = match self {
            Self::Linear => (value - low) / (high - low),
            Self::Logarithmic => (value.max(low) / low).ln() / (high / low).ln(),
            Self::Volume => volume_scale::share_of_db(f64::from(value)),
        };
        share.clamp(0.0, 1.0)
    }

    fn value_at(self, share: f32, range: &core::ops::RangeInclusive<f32>) -> f32 {
        let (low, high) = (*range.start(), *range.end());
        match self {
            Self::Linear => low + share * (high - low),
            Self::Logarithmic => low * (high / low).powf(share),
            Self::Volume => volume_scale::volume_at(share).db() as f32,
        }
    }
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
    let knob_x = track.left() + track.width() * name.scale.share_of(*value, &range);
    if availability.is_enabled()
        && let Some(grip) = slider_grip(ui, &response, knob_x, |at| at.x)
        && let Some(pos) = response.interact_pointer_pos()
    {
        let next = ((pos.x - grip - track.left()) / track.width()).clamp(0.0, 1.0);
        let moved = name.scale.value_at(next, &range);
        // egui не видит, что виджет сменил число: без отметки `changed()` у владельца всегда ложь,
        // и ползунок двигался бы впустую.
        if moved != *value {
            *value = moved;
            response.mark_changed();
        }
    }
    let t = name.scale.share_of(*value, &range);
    match name.track {
        SliderTrack::Filled => {
            let end = Pos2::new(track.left() + track.width() * t, track.bottom());
            let filled = Rect::from_min_max(track.left_top(), end);
            painter.rect_filled(filled, 2.0, config.theme.slider_fill);
        }
        SliderTrack::Hues => paint_scope_hues(&painter, track),
        SliderTrack::Colors([left, right]) => {
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(track.left_top(), left);
            mesh.colored_vertex(track.left_bottom(), left);
            mesh.colored_vertex(track.right_top(), right);
            mesh.colored_vertex(track.right_bottom(), right);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            painter.add(egui::Shape::mesh(mesh));
        }
    }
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
///
/// `along` отдаёт положение точки вдоль дорожки, `knob` — положение бегунка на ней же.
pub(super) fn slider_grip(
    ui: &Ui,
    response: &Response,
    knob: f32,
    along: impl Fn(Pos2) -> f32,
) -> Option<f32> {
    let from_knob = |at: Pos2| {
        let distance = along(at) - knob;
        (distance.abs() <= SLIDER_KNOB_RADIUS).then_some(distance)
    };
    if response.clicked() {
        let clicked = response.interact_pointer_pos()?;
        // Щелчок по самому бегунку значения не меняет.
        return from_knob(clicked).is_none().then_some(0.0);
    }
    if response.drag_started() {
        let pressed = ui.input(|input| input.pointer.press_origin())?;
        let grip = from_knob(pressed).unwrap_or(0.0);
        ui.data_mut(|memory| memory.insert_temp(response.id, grip));
    }
    response
        .dragged()
        .then(|| ui.data(|memory| memory.get_temp(response.id)))
        .flatten()
}

/// Сторона крестика, очищающего поиск.
const SEARCH_CLEAR_SIZE: f32 = 20.0;

/// Под этим именем лежит строка поиска, в которой курсор.
const SEARCH_IN_FOCUS: &str = "search-in-focus";

/// Стоит ли курсор в строке поиска: набранное в ней не пропадает, куда бы ни щёлкнули.
pub fn is_searching(context: &Context) -> bool {
    let known = context.data(|data| data.get_temp::<Id>(Id::new(SEARCH_IN_FOCUS)));
    known.is_some() && context.memory(|memory| memory.focused()) == known
}

/// Строка поиска, у которой не спрашивают отклик.
pub fn search_field(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    clear_label: &str,
    config: &AppConfig,
) {
    let _ = search_box(ui, text, hint, clear_label, config);
}

/// Строка поиска. Запрос очищает крестик справа или `Escape` во время набора. Отдаёт отклик
/// поля: список под ней сам ставит в неё курсор и узнаёт об Enter.
pub fn search_box(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    clear_label: &str,
    config: &AppConfig,
) -> Response {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 6.0;
        let height = BUTTON_HEIGHT;
        let width = row.available_width();
        let (rect, _) = row.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = row.painter_at(rect);
        painter.rect_filled(rect, CONTROL_RADIUS, config.theme.field_bg);
        painter.rect_stroke(
            rect,
            CONTROL_RADIUS,
            Stroke::new(BORDER_WIDTH, config.theme.field_border),
            StrokeKind::Inside,
        );
        let lens = Rect::from_center_size(
            Pos2::new(rect.left() + 14.0, rect.center().y),
            Vec2::splat(SMALL_ICON),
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
        if response.inner.has_focus() {
            let search = response.inner.id;
            row.data_mut(|data| data.insert_temp(Id::new(SEARCH_IN_FOCUS), search));
        }
        // Escape egui разбирает сам и до отрисовки снимает фокус с поля.
        let escaped =
            response.inner.lost_focus() && row.input(|input| input.key_pressed(egui::Key::Escape));
        if escaped {
            text.clear();
        }
        if text.is_empty() {
            return response.inner;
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
        response.inner
    })
    .inner
}

pub fn logo(ui: &mut Ui, config: &AppConfig) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(LOGO), Sense::hover());
    fasticreator_ui::logo::paint(&ui.painter_at(rect), rect, config.theme.contrast);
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
