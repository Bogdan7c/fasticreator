//! Общие строки инспектора: заголовок секции и «название, ползунок, число».

use super::SpreadRequest;
use super::columns::{label_width, slider_width};
use super::effect_list::EffectListRequest;
use super::effect_presets::PresetRequest;
use super::live_preview::LivePreview;
use super::masks::MaskRequest;
use super::selection_view::PropertyValue;
use super::titles::TitleRequest;
use super::{HandRequest, PinRequest, PivotRequest, TrackRequest};
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::copies::ZoneNumber;
use crate::model::ids::ClipId;
use crate::model::knobs::Number;
use crate::model::simulation::ForceNumber;
use crate::model::time::{Time, TimeRange};
use crate::state::effect_note::{EffectAction, EffectSubject};
use crate::state::last_choice::LastChoice;
use crate::state::recording::RecordRequest;
use crate::theme::fonts;
use crate::ui::anchor::note_heading;
use crate::ui::editor_request::EditorActionRequest;
use crate::widgets::chrome::{
    IconButtonSpec, SliderName, SliderScale, SliderTrack, icon_button_with, toggle_switch_with,
    track_slider_with,
};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
use crate::widgets::number_field::{NumberEdit, NumberField, NumberSpec, NumberValue};
use crate::widgets::segmented::{self, segmented};
use crate::widgets::spoken;
use crate::workspace::scopes::ScopeKind;
use egui::{
    Align, ComboBox, Label, Layout, Pos2, Rect, Response, RichText, Sense, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetType,
};
use property::{Knob, NumberKnob};
use std::ops::RangeInclusive;

/// Подписи занимают столбец одной ширины (в узкой панели он уже, см. `columns`): ползунки соседних строк стоят друг под другом.
pub(super) const LABEL_WIDTH: f32 = 92.0;
pub(super) const ROW_HEIGHT: f32 = 22.0;
/// Строка со списком или кнопкой: они выше ползунка.
pub(super) const TALL_ROW_HEIGHT: f32 = 26.0;
/// Высота, при которой весь список виден без прокрутки.
const LIST_HEIGHT: f32 = 460.0;
/// Кнопка сброса секции у правого края её заголовка.
const RESET_BUTTON: f32 = 20.0;
/// Ползунок занимает место между подписью и числом: чем он длиннее, тем точнее правка,
/// но длиннее этого он уже неудобен.
const WIDEST_SLIDER: f32 = 320.0;
/// Поле между числом и полосой прокрутки панели: здесь сброс, ромбик ключа и стрелки по его бокам.
pub(super) const RIGHT_MARGIN: f32 = 64.0;
/// Поле справа от того, что тянется на всю панель: кругов, графиков, переключателей.
pub(super) const WIDE_MARGIN: f32 = 24.0;
const ROW_RESET: f32 = 16.0;
/// Между сбросом и ромбиком помещается стрелка к предыдущему ключу.
const ROW_RESET_OFFSET: f32 = 30.0;
const KEY_SLOT: f32 = 16.0;
/// Справа от ромбика помещается стрелка к следующему ключу.
const KEY_SLOT_INSET: f32 = 14.0;
/// Ширина числового поля свойства.
pub(super) const FIELD_WIDTH: f32 = 58.0;

/// Подпись строки в общем столбце; длинная обрезается многоточием.
pub(super) fn label_column(ui: &mut Ui, label: &str, config: &AppConfig) {
    let text = RichText::new(label).color(config.theme.text_secondary);
    let width = label_width(ui, ui.available_width(), config);
    ui.allocate_ui_with_layout(
        Vec2::new(width, ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |column| {
            column.set_min_width(width);
            // Выделяемая надпись забирала бы наведение себе, и подсказка строки не появлялась бы.
            column.add(Label::new(text).truncate().selectable(false));
        },
    );
}

/// Строка, за которой спрятано редкое. Открытое остаётся открытым и у следующего клипа; `part` —
/// какой раздел раскрывают.
pub(super) fn details_open(ui: &mut Ui, part: &'static str, config: &AppConfig) -> bool {
    let id = egui::Id::new((part, "details"));
    let mut open = ui.data(|kept| kept.get_temp(id)).unwrap_or(false);
    ui.horizontal(|row| {
        label_column(row, "Details", config);
        let label = if open { "Hide" } else { "Show" };
        if row.link(label).clicked() {
            open = !open;
        }
    });
    ui.data_mut(|kept| kept.insert_temp(id, open));
    open
}

/// Подсказка над названием ручки: что изменится на картинке.
pub(super) fn explain(ui: &Ui, knob: &Knob, left_middle: Pos2, config: &AppConfig) {
    let width = label_width(ui, ui.available_width(), config);
    let center = left_middle + Vec2::new(width / 2.0, 0.0);
    let place = Rect::from_center_size(center, Vec2::new(width, ROW_HEIGHT));
    let id = ui.make_persistent_id(("knob-about", knob.id().as_str()));
    ui.interact(place, id, Sense::hover())
        .on_hover_text(knob.about());
}

/// События gesture из всех числовых контролов текущего кадра.
#[derive(Debug, Default)]
pub(super) struct DragLifecycle {
    /// Начало drag должно быть отправлено контроллеру раньше живой правки.
    pub(super) started: bool,
    /// Конец drag подтверждает одну запись истории после всех правок кадра.
    pub(super) finished: bool,
    /// Поле текста потеряло фокус: следующий набор — отдельная запись истории.
    pub(super) typing_finished: bool,
}

impl DragLifecycle {
    /// Прочитать границы перетаскивания одного контрола.
    pub(super) fn follow(&mut self, response: &Response) {
        self.started |= response.drag_started();
        self.finished |= response.drag_stopped();
    }
}

/// Всё, что инспектор просит за кадр.
#[derive(Debug, Default)]
pub(super) struct Edits {
    pub(super) drag: DragLifecycle,
    /// Правки внутри общего жеста кадра.
    pub(super) commands: Vec<EditorCommand>,
    /// Готовые действия со своим жестом: меню ключей.
    pub(super) ready: Vec<EditorAction>,
    /// Клип, который пора выбрать: ручку для его формулы нашли в другом.
    pub(super) select: Option<ClipId>,
    /// Куда поставить курсор.
    pub(super) seek: Option<Time>,
    pub(super) mask: Option<MaskRequest>,
    /// Нажали на настройки открытой маски.
    pub(super) touches_mask: bool,
    /// Что сказать человеку.
    pub(super) notice: Option<&'static str>,
    pub(super) title: Option<TitleRequest>,
    pub(super) hand: Option<HandRequest>,
    pub(super) pivot: Option<PivotRequest>,
    pub(super) pins: Option<PinRequest>,
    /// Открыть эту зону копий.
    pub(super) zone: Option<(ClipId, ZoneNumber)>,
    /// Какую силу частиц открыть.
    pub(super) force: Option<(ClipId, ForceNumber)>,
    /// Выбрать на диске картинку для частиц этого клипа.
    pub(super) particle_file: Option<ClipId>,
    pub(super) recording: Option<RecordRequest>,
    /// Что просят сделать с эффектом, кроме правки ручек.
    pub(super) effect: Option<(EffectSubject, EffectAction)>,
    pub(super) effect_list: Option<EffectListRequest>,
    pub(super) spread: Option<SpreadRequest>,
    pub(super) preset: Option<PresetRequest>,
    pub(super) preview: Option<LivePreview>,
    /// Видны ли плитки эффектов: их рисуют, только пока на них смотрят.
    pub(super) shows_effect_tiles: bool,
    pub(super) track: Option<TrackRequest>,
    /// Отрезок монтажа, который нужно проиграть: показать анимацию.
    pub(super) play: Option<TimeRange>,
    /// Действие, общее с меню и клавиатурой.
    pub(super) request: Option<EditorActionRequest>,
    /// Прибор, по которому видно, что делает ручка под мышью.
    pub(super) scope: Option<ScopeKind>,
    /// Что нарисовано открытым.
    pub(super) in_sight: Vec<LastChoice>,
}

/// Чем поменяли число: ползунок попадает приблизительно, а поле — точно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NumberEditor {
    Slider,
    Field,
}

/// Результат числовой строки: только явно подтверждённое или перетянутое значение.
pub(super) struct NumberRow {
    /// Значение, которое пользователь действительно попросил установить.
    pub(super) value: Option<f32>,
    pub(super) edited_with: NumberEditor,
    /// Ползунок или число держат мышью, даже если значение ещё не сдвинулось.
    pub(super) is_dragged: bool,
    /// Место в конце строки под ромбик ключевого кадра.
    pub(super) key_slot: Rect,
}

/// Пределы числа, набранного руками.
pub(super) enum TypedRange {
    AsSlider,
    /// Документ разрешает больше, чем удобно водить ползунком.
    Wider(RangeInclusive<f32>),
}

/// Число, к которому возвращает кнопка сброса строки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Home {
    At(f32),
    /// Возвращать не к чему, или сброс рисует тот, кто показал строку.
    Absent,
}

/// Описание строки: единицы, границы и точность находятся рядом с использованием свойства.
pub(super) struct NumberRowSpec<'a> {
    /// Видимая и доступная подпись свойства.
    pub(super) label: &'a str,
    /// Постоянная часть egui ID; selection добавляется внешней `push_id` областью.
    pub(super) id_salt: &'static str,
    /// Размах ползунка.
    pub(super) range: RangeInclusive<f32>,
    /// Что можно набрать в поле.
    pub(super) typed: TypedRange,
    /// Единица рядом с числом.
    pub(super) suffix: &'static str,
    /// Точность отображения и нормализации.
    pub(super) decimals: u8,
    /// Шаг drag и стрелок.
    pub(super) step: f64,
    pub(super) scale: SliderScale,
    pub(super) home: Home,
}

impl NumberRowSpec<'static> {
    /// Строка ручки клипа, маски или титра.
    pub(super) fn of(described: &'static Number, home: Home) -> Self {
        Self::described(described.knob(), described.number(), home)
    }
}

impl<'a> NumberRowSpec<'a> {
    /// Всё, кроме исходного числа, взято из описания ручки.
    pub(super) fn described(knob: &'a Knob, number: &NumberKnob, home: Home) -> Self {
        let (slider, limits) = (number.slider(), number.limits());
        Self {
            label: knob.name(),
            id_salt: knob.id().as_str(),
            range: slider.least..=slider.most,
            typed: TypedRange::Wider(limits.least..=limits.most),
            suffix: number.unit().suffix(),
            decimals: number.decimals(),
            step: f64::from(number.step()),
            scale: SliderScale::Linear,
            home,
        }
    }
}

impl NumberRowSpec<'_> {
    /// Исходное число, если показано другое. Разницу, которой не видно в поле, сброс не замечает.
    fn way_home(&self, shown: Option<f32>) -> Option<f32> {
        let Home::At(home) = self.home else {
            return None;
        };
        let visible = 0.5 * 10_f32.powi(-i32::from(self.decimals));
        // У клипов с разными значениями сброс общий.
        let is_home = shown.is_some_and(|shown| (shown - home).abs() < visible);
        (!is_home).then_some(home)
    }
}

/// Заголовок секции и отдельная, однозначно подписанная кнопка её локального reset.
pub(super) fn section_header(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    reset_label: Option<&str>,
    availability: Availability,
) -> bool {
    let button = reset_label.map(|label| HeaderButton {
        icon: IconKind::Reset,
        label,
    });
    section_header_with(ui, config, title, button, availability)
        .is_some_and(|response| response.clicked())
}

/// Кнопка у правого края заголовка.
pub(super) struct HeaderButton<'a> {
    pub(super) icon: IconKind,
    pub(super) label: &'a str,
}

/// Заголовок секции; отдаёт отклик своей кнопки.
pub(super) fn section_header_with(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    button: Option<HeaderButton<'_>>,
    availability: Availability,
) -> Option<Response> {
    header(ui, config, title, |end| {
        button.map(|button| {
            let spec = IconButtonSpec {
                size: RESET_BUTTON,
                kind: button.icon,
                color: config.theme.text_secondary,
                selection: Selection::Normal,
                tooltip: button.label,
            };
            icon_button_with(end, spec, availability, config)
        })
    })
}

/// Линия, название и то, что стоит у правого края.
pub(super) fn header<T>(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    end: impl FnOnce(&mut Ui) -> T,
) -> T {
    ui.add_space(8.0);
    // Линия отделяет раздел от предыдущего.
    let line = ui.cursor().top();
    note_heading(ui.ctx(), title, line);
    ui.painter().hline(
        ui.max_rect().x_range(),
        line,
        egui::Stroke::new(1.0, config.theme.panel_edge),
    );
    ui.add_space(8.0);
    let answer = ui
        .horizontal(|row| {
            row.label(fonts::strong(title, 12.5, config.theme.text_primary));
            row.with_layout(Layout::right_to_left(Align::Center), |place| {
                place.add_space(4.0);
                end(place)
            })
            .inner
        })
        .inner;
    ui.add_space(2.0);
    answer
}

/// Заголовок части, которую включают отдельно. `true` — переключатель нажали.
pub(super) fn switch_header(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    on: bool,
    availability: Availability,
) -> bool {
    header(ui, config, title, |end| {
        toggle_switch_with(end, Selection::of(on), title, availability, config).clicked()
    })
}

/// В более низком окне четыре круга или длинный список правок заняли бы всю вкладку.
const TALL_ENOUGH: f32 = 560.0;

/// Мало ли у вкладки высоты: тогда инструменты показаны в сжатом виде.
pub(super) fn is_low(ui: &Ui) -> bool {
    ui.clip_rect().height() < TALL_ENOUGH
}

/// Строка со списком. Содержимое списка рисует `menu`. Отдаёт место всей строки.
pub(super) fn combo_row(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    shown: &str,
    availability: Availability,
    menu: impl FnOnce(&mut Ui),
) -> Rect {
    // Высота строки задана заранее: подпись встаёт по середине списка.
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    let line = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        // Сам список тоже занимает всю высоту строки.
        row.spacing_mut().interact_size.y = TALL_ROW_HEIGHT;
        label_column(row, label, config);
        if !availability.is_enabled() {
            row.disable();
        }
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        // Длинное имя обрывается у правого края поля и не заходит на место ромба ключа.
        row.allocate_ui(Vec2::new(width, TALL_ROW_HEIGHT), |field| {
            let list = ComboBox::from_id_salt(label)
                .selected_text(shown)
                .width(width)
                .truncate()
                .height(LIST_HEIGHT);
            spoken::called(field, label, |field| {
                list.show_ui(field, |list| {
                    list.spacing_mut().item_spacing.y = 2.0;
                    menu(list);
                })
            });
        });
    });
    Rect::from_min_size(line.response.rect.min, size)
}

/// Нарисовать одну строку «название, slider, number field» и вернуть только настоящее изменение.
pub(super) fn number_row(
    ui: &mut Ui,
    config: &AppConfig,
    row: NumberRowSpec<'_>,
    value: PropertyValue<f32>,
    availability: Availability,
    drag: &mut DragLifecycle,
) -> NumberRow {
    let track = SliderTrack::Filled;
    number_row_on(ui, config, row, track, value, availability, drag)
}

/// Та же строка со своей дорожкой ползунка.
pub(super) fn number_row_on(
    ui: &mut Ui,
    config: &AppConfig,
    row: NumberRowSpec<'_>,
    track: SliderTrack,
    value: PropertyValue<f32>,
    availability: Availability,
    drag: &mut DragLifecycle,
) -> NumberRow {
    let way_home = row.way_home(value.single().copied());
    let label = row.label;
    let line = ui.horizontal(|line| {
        line.set_width(line.available_width());
        let right = line.max_rect().right();
        label_column(line, row.label, config);
        let typed = match &row.typed {
            TypedRange::AsSlider => &row.range,
            TypedRange::Wider(limits) => limits,
        };
        let number_spec = NumberSpec::new(row.id_salt, row.label)
            .suffix(row.suffix)
            .range(f64::from(*typed.start())..=f64::from(*typed.end()))
            .step(row.step)
            .decimals(row.decimals)
            .width(FIELD_WIDTH);
        let original = value.single().copied();
        let taken = FIELD_WIDTH + line.spacing().item_spacing.x + RIGHT_MARGIN;
        let slider_room = slider_width(line.available_width() - taken, WIDEST_SLIDER, config);
        let mut edited = false;
        let mut edited_with = NumberEditor::Slider;
        let mut is_dragged = false;
        let mut current = match value {
            PropertyValue::Single(mut value) => {
                if let Some(width) = slider_room {
                    let before = value;
                    let name = SliderName {
                        id: line.make_persistent_id((row.id_salt, "slider")),
                        label: row.label,
                        scale: row.scale,
                        track,
                    };
                    let response = track_slider_with(
                        line,
                        name,
                        &mut value,
                        row.range,
                        width,
                        availability,
                        config,
                    );
                    drag.follow(&response);
                    is_dragged = response.is_pointer_button_down_on();
                    edited = value != before;
                }
                NumberValue::Single(f64::from(value))
            }
            PropertyValue::Mixed => {
                // У mixed нет честной позиции ручки: оставляем место и показываем явно `Mixed` в поле.
                if let Some(width) = slider_room {
                    line.add_sized(Vec2::new(width, 18.0), Label::new("Mixed"));
                }
                NumberValue::Mixed
            }
        };
        let field = NumberField::new(number_spec.clone(), current, config).show(line, availability);
        drag.follow(&field.response);
        is_dragged |= field.response.is_pointer_button_down_on();
        if let NumberEdit::Changed(value) = field.edit {
            current = NumberValue::Single(value);
            edited = true;
            edited_with = NumberEditor::Field;
        }
        // Без движения пользователя правки нет, даже если показанное число округлено: иначе
        // 80,33 % между ключевыми кадрами само превращалось бы в новый ключ «80 %».
        let value = number_value(&current)
            .filter(|_| edited)
            .map(|value| match edited_with {
                NumberEditor::Slider => number_spec.snap_to_step(value) as f32,
                NumberEditor::Field => number_spec.normalize_value(value) as f32,
            })
            .filter(|next| original != Some(*next));
        NumberRow {
            value,
            edited_with,
            is_dragged,
            key_slot: key_slot(right, field.response.rect.center().y),
        }
    });
    let mut shown = line.inner;
    if let Some(home) = way_home
        && reset_beside(ui, config, shown.key_slot, label, availability)
    {
        shown.value = Some(home);
        shown.edited_with = NumberEditor::Field;
    }
    shown
}

/// Кнопка сброса слева от места ключа. Места в строке не занимает: ползунок под мышью не сдвинется,
/// когда она появится.
pub(super) fn reset_beside(
    ui: &mut Ui,
    config: &AppConfig,
    key_slot: Rect,
    name: &str,
    availability: Availability,
) -> bool {
    let center = key_slot.center() - Vec2::new(ROW_RESET_OFFSET, 0.0);
    let place = Rect::from_center_size(center, Vec2::splat(ROW_RESET));
    let hint = format!("Reset {name}");
    let button = IconButtonSpec {
        size: ROW_RESET,
        kind: IconKind::Reset,
        color: config.theme.text_secondary,
        selection: Selection::Normal,
        tooltip: &hint,
    };
    let mut beside = ui.new_child(UiBuilder::new().id_salt(("reset", name)).max_rect(place));
    icon_button_with(&mut beside, button, availability, config).clicked()
}

/// Место ромбика в строке, которая кончается на `right`.
pub(super) fn key_slot(right: f32, middle: f32) -> Rect {
    let center = Pos2::new(right - KEY_SLOT_INSET - KEY_SLOT / 2.0, middle);
    Rect::from_center_size(center, Vec2::splat(KEY_SLOT))
}

/// Извлечь число для локального сравнения строки.
fn number_value(value: &NumberValue) -> Option<f64> {
    match value {
        NumberValue::Single(value) => Some(*value),
        NumberValue::Mixed => None,
    }
}

/// Строка с выбором из двух-четырёх слов, которые видны сразу. Отдаёт то, что теперь выбрано.
pub(super) fn segmented_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    config: &AppConfig,
    label: &'static str,
    choices: &[(T, &str)],
    current: T,
    availability: Availability,
) -> T {
    let mut wanted = current;
    let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, label, config);
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        row.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
            if !availability.is_enabled() {
                place.disable();
            }
            segmented(place, choices, &mut wanted, config);
        });
    });
    wanted
}

/// Строка с переключателем. `current: None` — у выделенных клипов выбрано разное. Отдаёт новый выбор.
pub(super) fn choice_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    config: &AppConfig,
    availability: Availability,
    label: &str,
    choices: &[(T, &'static str)],
    current: Option<T>,
) -> Option<T> {
    // Строка сразу нужной высоты: подпись встаёт по середине переключателя.
    let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, label, config);
        // Правый край вровень с числовыми полями.
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        row.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
            if !availability.is_enabled() {
                place.disable();
            }
            let options: Vec<_> = choices
                .iter()
                .map(|(value, label)| (Some(*value), *label))
                .collect();
            let mut chosen = current;
            segmented(place, &options, &mut chosen, config);
            chosen.filter(|_| chosen != current)
        })
        .inner
    })
    .inner
}

/// Одна из пронумерованных вещей клипа: булавка или зона.
pub(super) struct NumberChip {
    pub(super) number: u64,
    /// Имя для читалки экрана.
    pub(super) name: String,
    pub(super) is_chosen: bool,
}

/// Номера в ряд. Отдаёт место того, на который нажали.
pub(super) fn number_chips(ui: &mut Ui, chips: impl Iterator<Item = NumberChip>) -> Option<usize> {
    ui.horizontal_wrapped(|row| {
        let mut clicked = None;
        for (place, chip) in chips.enumerate() {
            let response = row.selectable_label(chip.is_chosen, chip.number.to_string());
            let response = response.on_hover_text("Show it on the picture");
            response.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::SelectableLabel,
                    true,
                    chip.is_chosen,
                    &chip.name,
                )
            });
            if response.clicked() {
                clicked = Some(place);
            }
        }
        clicked
    })
    .inner
}
