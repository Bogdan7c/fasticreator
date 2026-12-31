//! Числовое поле: настоящий ввод числа вместо нарисованной подписи.
//!
//! Поле умеет то, что нужно монтажному значению: набор текстом, перетаскивание мышью, шаг,
//! точность, единицы измерения, допустимый диапазон и общее состояние нескольких объектов.
//! Оно не владеет значением и не меняет документ: поле сообщает, что пользователь сделал со
//! значением ([`NumberEdit`]), а решение принимает панель, а изменение — владелец документа.
//!
//! Незавершённый набор живёт не в состоянии приложения, а в памяти egui по идентификатору поля:
//! «-», «1.» и пустая строка — это временное состояние одного ввода, и оно не должно переживать
//! смену выделения или проекта. Черновик помнит значение, которому принадлежит, поэтому чужой
//! ввод отбрасывается, а не применяется к новому объекту.
//!
//! Оформление своё, но текстовый ввод — стандартный: [`TextEdit`] без рамки рисуется внутри
//! нарисованного поля, поэтому работают обычные клавиши, выделение и вставка.

use crate::widgets::clicks::Clicks as _;
use core::ops::RangeInclusive;

use egui::{
    Align, Align2, Context, CursorIcon, FontId, Frame, Id, Key, Margin, Modifiers, Pos2, Rect,
    Response, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};

use crate::config::AppConfig;
use crate::state::typed_number::is_decimal_mark;
use crate::widgets::control::{
    Availability, ControlState, Focus, InteractionPhase, Selection, allocate_control_with_id,
    focus_stroke,
};

// Высота поля: та же, что у полей ввода в панелях.
pub(crate) const FIELD_HEIGHT: f32 = 22.0;
// Сколько пикселей перетаскивания приходится на один шаг значения.
const DRAG_PIXELS_PER_STEP: f32 = 4.0;
// Во сколько раз медленнее идёт значение при зажатом Shift: точная подгонка.
const FINE_DRAG_FACTOR: f64 = 0.1;
// Толщина кольца клавиатурного фокуса.
const FOCUS_RING_WIDTH: f32 = 1.5;
// Отступ от края поля до строки ввода: текст не должен упираться в границу.
const EDITOR_TEXT_INSET: f32 = 2.0;
// Радиус скругления поля: как у полей поиска и значений.
const FIELD_ROUNDING: f32 = crate::theme::shape::SMALL_RADIUS;
// Размер шрифта значения: как у остальных подписей полей.
const VALUE_FONT_SIZE: f32 = 11.0;
// Надпись вместо числа, когда значения выбранных объектов не совпадают.
const MIXED_LABEL: &str = "Mixed";

/// Какое значение показывает поле.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NumberValue {
    /// Одно значение: у всех выбранных объектов свойство совпадает.
    Single(f64),
    /// Значения выбранных объектов не совпадают: опорного числа нет.
    // Множественное выделение приходит на шаге 15; поле готово к нему уже сейчас.
    #[allow(dead_code)]
    Mixed,
}

impl NumberValue {
    /// Число для расчётов: у смешанного набора опорного значения нет.
    fn single(self) -> Option<f64> {
        match self {
            // Одиночное значение участвует и в шаге, и в перетаскивании.
            Self::Single(value) => Some(value),
            // Смешанное значение нельзя ни сдвинуть, ни сравнить.
            Self::Mixed => None,
        }
    }
}

/// Правила отображения и ввода числа: единицы, точность, шаг и допустимый диапазон.
///
/// Правила задаются именованными методами, чтобы вызов читался на месте:
/// `NumberSpec::new("speed", "Speed").suffix("x").step(0.01).decimals(2)`.
#[derive(Debug, Clone)]
pub struct NumberSpec<'a> {
    // Постоянная часть идентификатора поля: по ней egui помнит фокус и черновик набора.
    id_salt: &'static str,
    // Доступное имя поля: его читает программа чтения с экрана.
    label: &'a str,
    // Единица измерения, дописываемая к числу при отображении.
    suffix: &'static str,
    // Допустимый диапазон: значения вне него не принимаются.
    range: RangeInclusive<f64>,
    // Шаг изменения при перетаскивании и стрелками.
    step: f64,
    // Число знаков после запятой при отображении.
    decimals: u8,
    // Ширина поля в пикселях.
    width: f32,
}

impl<'a> NumberSpec<'a> {
    /// Правила по умолчанию: целое число, шаг 1, широкий допустимый диапазон.
    pub fn new(id_salt: &'static str, label: &'a str) -> Self {
        Self {
            id_salt,
            label,
            // Единица появляется только там, где она есть: у позиции это пиксели, у поворота градусы.
            suffix: "",
            // Диапазон по умолчанию широкий, но конечный: конкретное поле сужает его явно.
            range: default_range(),
            step: 1.0,
            decimals: 0,
            width: 58.0,
        }
    }

    /// Единица измерения, которая дописывается к числу при отображении.
    pub fn suffix(mut self, suffix: &'static str) -> Self {
        // Единица не попадает в текст набора: её не нужно стирать при вводе.
        self.suffix = suffix;
        self
    }

    /// Допустимый диапазон значения.
    pub fn range(mut self, range: RangeInclusive<f64>) -> Self {
        // Границы применяются и к перетаскиванию, и к набору текстом.
        self.range = range;
        self
    }

    /// Шаг изменения значения.
    pub fn step(mut self, step: f64) -> Self {
        // Положительный шаг обязателен: нулевой шаг означал бы бесконечно мелкое движение.
        self.step = step.max(f64::MIN_POSITIVE);
        self
    }

    /// Число знаков после запятой при отображении.
    pub fn decimals(mut self, decimals: u8) -> Self {
        // Точность не даёт показывать одно число, а хранить другое.
        self.decimals = decimals;
        self
    }

    /// Ширина поля в пикселях.
    pub fn width(mut self, width: f32) -> Self {
        // Ширина нужна там, где поле стоит в узкой строке.
        self.width = width;
        self
    }

    /// Привести набранное значение к правилам поля: диапазон и точность отображения. Шаг набора не касается: это мера
    /// протяжки, а набранное число человек назвал сам.
    ///
    /// Открыт наружу, потому что владелец значения должен хранить его с той же точностью,
    /// какую показывает поле: иначе подпись и документ разойдутся.
    pub fn normalize_value(&self, value: f64) -> f64 {
        // Сначала ограничиваем диапазоном: поле не выпускает значение за свои границы.
        let clamped = value.clamp(*self.range.start(), *self.range.end());
        // В конце убираем двоичный мусор: 0.1 + 0.2 не должно выглядеть как 0.30000000000000004.
        round_to_decimals(clamped, self.decimals)
    }

    /// То же для протяжки мышью, стрелок и ползунка: они двигают значение по шагам поля.
    pub fn snap_to_step(&self, value: f64) -> f64 {
        let stepped = if self.step > 0.0 {
            (value / self.step).round() * self.step
        } else {
            value
        };
        self.normalize_value(stepped)
    }

    /// Текст числа без единицы измерения: его показывает набор и в него пишет пользователь.
    fn number_text(&self, value: NumberValue) -> String {
        match value {
            // Число печатается с точностью поля и без хвостовых нулей: 0.5x читается лучше 0.50x.
            NumberValue::Single(number) => format_number(number, self.decimals),
            // У смешанного набора числа нет: поле показывает пустое место для нового ввода.
            NumberValue::Mixed => String::new(),
        }
    }

    /// Текст числа с единицей измерения: его показывает поле без набора.
    fn display_text(&self, value: NumberValue) -> String {
        match value {
            // Одиночное значение отображается вместе с единицей.
            NumberValue::Single(number) => {
                format!("{}{}", format_number(number, self.decimals), self.suffix)
            }
            // Смешанное значение объясняется словом, а не выдуманным числом.
            NumberValue::Mixed => MIXED_LABEL.to_owned(),
        }
    }
}

/// Что пользователь сделал со значением поля в этом кадре.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NumberEdit {
    /// Поле ничего не просит у документа: значение прежнее или ввод ещё не подтверждён.
    ///
    /// Сюда же попадает Escape: набор отбрасывается, а документ его и не видел.
    /// Открытый жест перетаскивания отменяет слой приложения, а не поле.
    Unchanged,
    /// Новое значение: панель передаёт его владельцу документа.
    Changed(f64),
}

/// Отклик поля: отклик egui нужен панели для границ жеста, `edit` — для правки значения.
#[derive(Debug, Clone)]
pub struct NumberFieldResponse {
    /// Отклик egui: по нему панель узнаёт начало и конец перетаскивания.
    pub response: Response,
    /// Что произошло со значением в этом кадре.
    pub edit: NumberEdit,
}

/// Незавершённый набор: текст черновика и значение, которому он принадлежит.
#[derive(Debug, Clone)]
struct NumberDraft {
    // Что пользователь набрал: промежуточные формы вроде «-» тоже допустимы.
    text: String,
    // Значение документа на момент набора: по нему черновик узнаёт, что устарел.
    value: NumberValue,
}

impl Default for NumberDraft {
    fn default() -> Self {
        // Пустой черновик нужен только для извлечения из памяти egui; на смысл набора он не влияет.
        Self {
            text: String::new(),
            value: NumberValue::Single(0.0),
        }
    }
}

/// Начало перетаскивания: значение и точка отсчёта движения мыши.
///
/// Начало запоминается один раз, а не прибавляется шаг за шагом: тогда промежуточные округления
/// не накапливаются и значение не «уезжает» за курсором. Точка отсчёта хранится здесь же,
/// потому что на кадре отпускания мыши отклик уже не помнит начала нажатия.
#[derive(Debug, Clone, Copy)]
struct DragOrigin {
    // Значение на момент начала жеста.
    value: f64,
    // Положение курсора в начале жеста.
    from: Pos2,
}

/// Числовое поле: значение приходит из документа, а решение об изменении принимает панель.
pub struct NumberField<'a> {
    // Правила поля: текст, шаг, диапазон и ширина.
    spec: NumberSpec<'a>,
    // Текущее значение: одно число или общее состояние нескольких объектов.
    value: NumberValue,
    // Конфиг нужен для цветов и размеров поля.
    config: &'a AppConfig,
}

impl<'a> NumberField<'a> {
    /// Собрать поле из правил и текущего значения.
    pub fn new(spec: NumberSpec<'a>, value: NumberValue, config: &'a AppConfig) -> Self {
        // Значение приходит снаружи: поле его не хранит и не меняет.
        Self {
            spec,
            value,
            config,
        }
    }

    /// Показать поле и вернуть отклик с тем, что случилось со значением.
    pub fn show(self, ui: &mut Ui, availability: Availability) -> NumberFieldResponse {
        // Идентификатор поля: по нему egui помнит фокус и черновик незавершённого набора.
        let id = ui.make_persistent_id(self.spec.id_salt);
        // Пока фокус на поле, пользователь набирает число: показываем текстовый ввод.
        // Недоступное поле набор не открывает даже со старым фокусом.
        if availability.is_enabled() && ui.memory(|memory| memory.has_focus(id)) {
            // Набор идёт своим путём: там же решается судьба черновика.
            return self.show_editor(ui, id, availability);
        }
        // Обычный вид: значение, перетаскивание и стрелки.
        let mut shown = self.show_value(ui, id, availability);
        // Фокус мог уйти раньше, чем очередь дошла до этого поля: щёлкнули по полю выше или
        // нажали команду файла. Набранное при этом не пропадает.
        let abandoned = self.finish_abandoned_draft(ui, &shown.response, availability);
        if abandoned != NumberEdit::Unchanged {
            shown.edit = abandoned;
        }
        shown
    }

    /// Забрать черновик поля, у которого уже нет фокуса.
    ///
    /// Подтверждается только набор, прерванный сейчас. Старый черновик просто забывается:
    /// иначе он изменил бы клип, к которому вернулись спустя время.
    fn finish_abandoned_draft(
        &self,
        ui: &Ui,
        response: &Response,
        availability: Availability,
    ) -> NumberEdit {
        let Some(draft) = ui.data_mut(|data| data.remove_temp::<NumberDraft>(response.id)) else {
            return NumberEdit::Unchanged;
        };
        let just_interrupted = response.lost_focus();
        let cancelled = ui.input(|input| input.key_pressed(Key::Escape));
        if !just_interrupted || cancelled || !availability.is_enabled() || draft.value != self.value
        {
            return NumberEdit::Unchanged;
        }
        self.parsed(&draft.text)
            .map_or(NumberEdit::Unchanged, |parsed| self.accept(parsed))
    }

    /// Разобрать набранное. Нетронутый текст — не набор: поле показывает значение округлённым, и разбор его же
    /// подписи подменил бы точное число приблизительным.
    fn parsed(&self, text: &str) -> Option<f64> {
        let is_untouched = text == self.spec.number_text(self.value);
        (!is_untouched).then(|| parse_value(text)).flatten()
    }

    /// Привести набранное число к правилам поля и сравнить с прежним значением.
    fn accept(&self, parsed: f64) -> NumberEdit {
        let next = self.spec.normalize_value(parsed);
        match self.value.single() {
            // Повтор прежнего значения изменением не считается.
            Some(current) if current == next => NumberEdit::Unchanged,
            _ => NumberEdit::Changed(next),
        }
    }

    /// Показать значение и принять ввод мышью и стрелками.
    fn show_value(&self, ui: &mut Ui, id: Id, availability: Availability) -> NumberFieldResponse {
        // Место под поле занимает общий слой контролов: недоступное поле ввода не получает.
        // Номер виджета задаём сами: по нему egui помнит фокус и черновик незавершённого набора.
        let response = allocate_control_with_id(
            ui,
            id,
            Vec2::new(self.spec.width, FIELD_HEIGHT),
            Sense::click_and_drag(),
            availability,
        );
        // Клик открывает набор: фокус просим сами, кастомный контрол egui не фокусирует.
        if response.clicked() {
            // Следующий кадр покажет текстовый ввод вместо значения.
            response.request_focus();
        }
        // Курсор перетаскивания показывает, что значение можно тянуть: рамки у поля нет.
        if response.hovered() {
            // Тот же курсор, что и при перетаскивании значения.
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        // Стрелки вверх и вниз двигают значение на шаг поля.
        let mut edit = self.edit_from_arrows(ui, &response, availability);
        // Перетаскивание меняет значение живым ходом: панель превращает его в предпросмотр жеста.
        if let Some(dragged) = self.edit_from_drag(ui, id, &response) {
            // Перетаскивание сильнее стрелок: они не могут случиться в одном кадре, но порядок явный.
            edit = dragged;
        }
        // Оформление поля и доступное имя идут после ввода: цвета зависят от состояния.
        // Фокус берётся из отклика: кольцо видно, когда поле получило ввод с клавиатуры.
        let state = ControlState::of(&response, Selection::Normal, availability);
        self.paint(ui, response.rect, state);
        // Значение поля рисуется поверх фона: пока набора нет, его показывает сам виджет.
        self.paint_value_text(ui, response.rect, state);
        self.report_accessibility(&response, availability);
        // Отдаём панели отклик и итог кадра.
        NumberFieldResponse { response, edit }
    }

    /// Показать набор числа: стандартный текстовый ввод внутри нарисованного поля.
    fn show_editor(self, ui: &mut Ui, id: Id, availability: Availability) -> NumberFieldResponse {
        // Черновик из памяти egui: он устаревает, если значение сменил кто-то другой.
        let (mut text, resumed) = self.take_draft(ui, id);
        // Место под поле занимаем сами: фон и кольцо фокуса рисуются раньше текста.
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(self.spec.width, FIELD_HEIGHT), Sense::click());
        // Рисуем оформление поля до ввода: иначе фон закрыл бы текст.
        // Набор идёт только у поля с фокусом, поэтому кольцо фокуса здесь всегда видно.
        self.paint(
            ui,
            rect,
            ControlState::from_marks(
                // Фаза мыши на кольцо не влияет.
                InteractionPhase::Idle,
                Selection::Normal,
                availability,
                Focus::Focused,
            ),
        );
        // Внутренний прямоугольник под текст: поле остаётся шире, чем строка ввода.
        let text_rect = rect.shrink(EDITOR_TEXT_INSET);
        // Новый набор — с чистой историей: Ctrl+Z не вернёт набранное в прошлый раз.
        // Всё число выделяют до того, как ввод прочтёт набранное: первый же знак, даже пришедший с первым кадром поля,
        // заменяет число целиком, а не приписывается к нему.
        if !resumed {
            ui.data_mut(|data| data.remove::<TextEditState>(id));
            select_all(ui.ctx(), id, &text);
        }
        // Стандартный ввод внутри кастомного оформления: своего разбора клавиш не пишем.
        let response = ui
            .scope_builder(UiBuilder::new().max_rect(text_rect), |inner| {
                inner.add(
                    TextEdit::singleline(&mut text)
                        // Рамку и фон рисует само поле: у текстового ввода их нет.
                        .frame(Frame::NONE)
                        // Идентификатор поля делает набор продолжением того же контрола.
                        .id(id)
                        .font(FontId::proportional(VALUE_FONT_SIZE))
                        // Число стоит по центру поля, как у остальных значений.
                        .horizontal_align(Align::Center)
                        .margin(Margin::ZERO)
                        .desired_width(text_rect.width()),
                )
            })
            .inner;
        // Продолжение набора выделение не трогает: пользователь правит то, что набрал сам.
        // Двойной щелчок — просьба выделить снова: egui взял бы «слово», то есть число без минуса
        // или одну его половину до точки, и новое число приписалось бы к остатку старого.
        if response.was_double_clicked() {
            // Выделение ставим в память текстового ввода egui.
            select_all(ui.ctx(), id, &text);
        }
        // Что произошло со значением в этом кадре.
        let edit = self.finish_editing(ui, id, &response, &text);
        // Доступное имя в наборе не повторяем: текстовый ввод сам сообщает роль и своё содержимое.
        // Отдаём панели отклик текстового ввода: он же несёт конец набора.
        NumberFieldResponse { response, edit }
    }

    /// Решить судьбу набора: подтвердить, отменить или продолжить.
    fn finish_editing(&self, ui: &Ui, id: Id, response: &Response, text: &str) -> NumberEdit {
        // Escape отказывается от набора: документ остаётся прежним.
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            // Черновик больше не нужен: следующий набор начнётся с текущего значения.
            ui.data_mut(|data| data.remove_temp::<NumberDraft>(id));
            // Документ значения не видел: панель ничего не предпринимает.
            return NumberEdit::Unchanged;
        }
        // Enter и уход фокуса подтверждают набор: значение уходит владельцу документа.
        if ui.input(|input| input.key_pressed(Key::Enter)) || response.lost_focus() {
            if text == self.spec.number_text(self.value) {
                ui.data_mut(|data| data.remove_temp::<NumberDraft>(id));
                return NumberEdit::Unchanged;
            }
            // Разбираем текст: промежуточные формы вроде «-» числом не считаются.
            let Some(parsed) = parse_value(text) else {
                // Недописанное число документ не меняет: значение остаётся прежним.
                if ui.input(|input| input.key_pressed(Key::Enter)) {
                    // Enter на недописанном числе оставляет поле в наборе: ввод можно исправить.
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
                // Ни значения, ни жеста: панель ничего не предпринимает.
                return NumberEdit::Unchanged;
            };
            // Черновик отслужил: дальше поле показывает значение документа.
            ui.data_mut(|data| data.remove_temp::<NumberDraft>(id));
            return self.accept(parsed);
        }
        // Набор продолжается: черновик переживёт кадр вместе с фокусом.
        ui.data_mut(|data| {
            data.insert_temp(
                id,
                NumberDraft {
                    // В памяти остаётся ровно то, что набрал пользователь.
                    text: text.to_owned(),
                    // Значение-владелец: если оно сменится, черновик будет отброшен.
                    value: self.value,
                },
            );
        });
        // Набор ещё не закончен: панель ничего не меняет.
        NumberEdit::Unchanged
    }

    /// Взять черновик набора и признак того, что набор продолжается.
    ///
    /// Чужой или устаревший черновик не подходит: он помнит значение, которому принадлежал,
    /// поэтому ввод в одном объекте не применяется к другому после смены выделения.
    fn take_draft(&self, ui: &Ui, id: Id) -> (String, bool) {
        // Достаём черновик, оставшийся от прошлого кадра.
        match ui
            .data_mut(|data| data.remove_temp::<NumberDraft>(id))
            .filter(|draft| draft.value == self.value)
        {
            // Набор продолжается: поле показывает то, что набрал пользователь.
            Some(draft) => (draft.text, true),
            // Набор начинается: своё значение берёт текст самого числа, смешанное — пустое место.
            None => (self.spec.number_text(self.value), false),
        }
    }

    /// Изменить значение стрелками вверх и вниз на шаг поля.
    fn edit_from_arrows(
        &self,
        ui: &Ui,
        response: &Response,
        availability: Availability,
    ) -> NumberEdit {
        // Стрелки работают только у доступного поля с клавиатурным фокусом.
        if !availability.is_enabled() || !response.has_focus() {
            // Поле не забирает клавиши у остальных слоёв интерфейса.
            return NumberEdit::Unchanged;
        }
        // Смешанному набору не от чего считать шаг: опорного числа нет.
        let Some(current) = self.value.single() else {
            // Ввод текстом для смешанного набора остаётся единственным путём.
            return NumberEdit::Unchanged;
        };
        // Стрелки забираем у остальных обработчиков: шаг кадра — тоже стрелка (шаг 19).
        let direction = ui.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                // Вверх — больше.
                1.0
            } else if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                // Вниз — меньше.
                -1.0
            } else {
                // Стрелки не нажимали.
                0.0
            }
        });
        // Без нажатия стрелки поле молчит.
        if direction == 0.0 {
            // Ни значения, ни события.
            return NumberEdit::Unchanged;
        }
        // Считаем шаг поля в выбранную сторону.
        self.stepped_edit(current, current + direction * self.spec.step)
    }

    /// Изменить значение перетаскиванием мыши.
    fn edit_from_drag(&self, ui: &Ui, id: Id, response: &Response) -> Option<NumberEdit> {
        // Кадр без движения мыши и без конца жеста значения не меняет.
        if !response.dragged() && !response.drag_stopped() {
            // Считаем только само перетаскивание и последний его кадр.
            return None;
        }
        // Протяжка кончилась, а кнопку мыши никто не отпускал: её отменили клавишей Escape.
        // Прежнее значение возвращает владелец документа, полю менять уже нечего.
        if response.drag_stopped() && !ui.input(|input| input.pointer.any_released()) {
            ui.data_mut(|data| data.remove::<DragOrigin>(id));
            return None;
        }
        // Смешанному набору не от чего считать движение.
        let current = self.value.single()?;
        // Где курсор находится сейчас: положение берём у указателя, а не у отклика,
        // потому что на кадре отпускания мыши отклик о движении уже не сообщает.
        let at = ui.input(|input| input.pointer.latest_pos())?;
        // Точка отсчёта — место нажатия: движение считается от него, а не от первого кадра,
        // иначе значение отставало бы на путь, пройденный до распознавания перетаскивания.
        let pressed_at = ui.input(|input| input.pointer.press_origin());
        // Начало перетаскивания запоминается один раз, на первом кадре жеста.
        let origin = ui.data_mut(|data| {
            *data.get_temp_mut_or_insert_with(id, move || DragOrigin {
                // Значение, от которого считается движение.
                value: current,
                // Если начало нажатия неизвестно, отсчёт идёт от текущего положения курсора.
                from: pressed_at.unwrap_or(at),
            })
        });
        // Вправо и вверх значение растёт, влево и вниз — уменьшается.
        let travelled = (at.x - origin.from.x) - (at.y - origin.from.y);
        // Shift замедляет ход: значение подгоняется точно.
        let fine = ui.input(|input| input.modifiers.shift);
        // Шаг одного шага поля в экранных пикселях.
        let step_value = if fine {
            // Точный ход: десятая часть шага.
            self.spec.step * FINE_DRAG_FACTOR
        } else {
            // Обычный ход.
            self.spec.step
        };
        // Сырое значение: начало плюс пройденный путь, переведённый в шаги.
        let raw = origin.value + f64::from(travelled / DRAG_PIXELS_PER_STEP) * step_value;
        // Курсор показывает, что значение тянется по горизонтали.
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        // Приводим значение к правилам поля и сравниваем с текущим.
        let edit = self.stepped_edit(current, raw);
        // Отпускание мыши заканчивает жест: последний кадр доводит значение до точки отпускания,
        // а запомненное начало больше не нужно.
        if response.drag_stopped() {
            // Следующий жест начнётся с нового значения.
            ui.data_mut(|data| data.remove::<DragOrigin>(id));
        }
        // Отдаём панели итог кадра.
        Some(edit)
    }

    /// Привести сырое значение к правилам поля: повтор не считается изменением.
    fn stepped_edit(&self, current: f64, raw: f64) -> NumberEdit {
        // Нормализация применяет диапазон, шаг и точность поля.
        let next = self.spec.snap_to_step(raw);
        // Совпадение с текущим значением — не изменение: документ и история молчат.
        if next == current {
            NumberEdit::Unchanged
        } else {
            NumberEdit::Changed(next)
        }
    }

    /// Нарисовать значение поля: число с единицей измерения или надпись смешанного набора.
    fn paint_value_text(&self, ui: &Ui, rect: Rect, state: ControlState) {
        // У выключенного поля текст тускнеет: видно, что значение не редактируется.
        let color = if state.availability().is_enabled() {
            // Работающее поле пишет основным цветом.
            self.config.theme.text_primary
        } else {
            // Недоступное поле пишет приглушённым.
            self.config.theme.text_disabled
        };
        // Число стоит по центру поля, как у остальных значений панели.
        ui.painter_at(rect).text(
            rect.center(),
            Align2::CENTER_CENTER,
            self.spec.display_text(self.value),
            FontId::proportional(VALUE_FONT_SIZE),
            color,
        );
    }

    /// Нарисовать поле: фон значения и кольцо клавиатурного фокуса.
    ///
    /// Рамки в покое нет: значение рисуется так же, как рисовалось раньше, а вход в поле
    /// показывают курсор перетаскивания и кольцо фокуса. Так внешний вид панели сохраняется.
    fn paint(&self, ui: &Ui, rect: Rect, state: ControlState) {
        // Фон и кольцо лежат под текстом поля.
        let painter = ui.painter_at(rect);
        // Фон поля тот же, что у остальных полей ввода: это и есть вид значения.
        painter.rect_filled(rect, FIELD_ROUNDING, self.config.theme.field_bg);
        painter.rect_stroke(
            rect,
            FIELD_ROUNDING,
            Stroke::new(1.0, self.config.theme.field_border),
            StrokeKind::Inside,
        );
        // Кольцо фокуса рисуется поверх фона: видно, куда уйдёт ввод с клавиатуры.
        painter.rect_stroke(
            rect,
            FIELD_ROUNDING,
            focus_stroke(&self.config.theme, state, FOCUS_RING_WIDTH),
            StrokeKind::Inside,
        );
    }

    /// Объяснить поле программе чтения с экрана: роль, значение и причину недоступности.
    fn report_accessibility(&self, response: &Response, availability: Availability) {
        // Имя и значение собираются только тогда, когда их действительно спрашивают.
        response.widget_info(|| {
            // Числовое поле — это счётчик со стрелками, а не обычная кнопка.
            WidgetInfo::labeled(
                WidgetType::DragValue,
                availability.is_enabled(),
                self.accessibility_text(availability),
            )
        });
    }

    /// Доступное имя поля: название, текущее значение и причина недоступности.
    fn accessibility_text(&self, availability: Availability) -> String {
        // Название поля называет его свойство: «Scale», «Position X», «Speed».
        let name = match availability.reason() {
            // Недоступное поле объясняет, почему им нельзя воспользоваться.
            Some(reason) => format!("{}. {reason}", self.spec.label),
            // Доступному полю достаточно названия.
            None => self.spec.label.to_owned(),
        };
        // Значение добавляется к имени: на слух поле без числа бесполезно.
        format!("{name}: {}", self.spec.display_text(self.value))
    }
}

/// Диапазон значения по умолчанию: широкий, но конечный.
fn default_range() -> RangeInclusive<f64> {
    // Поле без явного диапазона всё равно не выпускает бесконечность и NaN.
    -10_000.0..=10_000.0
}

/// Напечатать число с точностью поля и без хвостовых нулей.
///
/// Так скорость 0.5x читается как «0.5x», а не «1x» и не «0.50x»: округление до целого
/// потеряло бы само значение.
fn format_number(value: f64, decimals: u8) -> String {
    // Печатаем ровно с заданной точностью: дальше хвостовые нули убираются.
    let printed = format!("{value:.decimals$}", decimals = usize::from(decimals));
    // Точка без знаков после неё не нужна: «1.» читалось бы как незаконченный набор.
    let trimmed = match printed.split_once('.') {
        // Дробная часть есть: убираем хвостовые нули.
        Some((whole, fraction)) => {
            // Хвостовые нули не несут смысла.
            let fraction = fraction.trim_end_matches('0');
            if fraction.is_empty() {
                // Все знаки оказались нулями: число целое.
                whole.to_owned()
            } else {
                // Собираем число обратно с нужной дробной частью.
                format!("{whole}.{fraction}")
            }
        }
        // Дробной части нет: печатать нечего.
        None => printed,
    };
    // Отрицательный ноль — это ноль: минус без значения путал бы пользователя.
    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed
    }
}

/// Привести число к заданной точности.
fn round_to_decimals(value: f64, decimals: u8) -> f64 {
    // Множитель переводит разряды в целую часть, где округление работает точно.
    let factor = 10f64.powi(i32::from(decimals));
    // Округляем и возвращаем разряды на место.
    (value * factor).round() / factor
}

/// Разобрать текст в число.
///
/// Незавершённые формы набора («-», пустая строка) числом не считаются: их разбор происходит
/// только на подтверждении, поэтому во время набора они спокойно лежат в черновике.
pub(crate) fn parse_value(text: &str) -> Option<f64> {
    // Пробелы и типографский минус приходят из вставки: убираем их так же, как egui.
    let cleaned: String = text
        .chars()
        // Пробелы внутри числа — это разделители разрядов, а не знак.
        .filter(|symbol| !symbol.is_whitespace())
        .map(|symbol| match symbol {
            // Юникодный минус — тот же минус.
            '−' => '-',
            // Запятая, а при русской раскладке «ю» на клавише точки — та же точка.
            mark if is_decimal_mark(mark) => '.',
            other => other,
        })
        .collect();
    // Единица после числа не мешает: «50%» и «12px» значат то же, что 50 и 12.
    let cleaned =
        cleaned.trim_end_matches(|symbol: char| !symbol.is_ascii_digit() && symbol != '.');
    // Числом считается только конечное значение: «inf» и «NaN» полю не подходят.
    cleaned
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

/// Выделить весь текст поля: первый же ввод заменяет прежнее.
pub(crate) fn select_all(context: &Context, id: Id, text: &str) {
    // Состояние текстового ввода egui: у него хранится выделение. Поля может ещё не быть на экране — тогда состояние заводят здесь,
    // и поле встретит первые буквы уже с выделением.
    let mut state = TextEdit::load_state(context, id).unwrap_or_default();
    // Конец строки в символах, а не в байтах: так выделение не разорвёт многобайтный символ.
    let end = CCursor::new(text.chars().count());
    // Выделяем всё число целиком.
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
    // Возвращаем состояние в память egui.
    TextEdit::store_state(context, id, state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::ClippedShape;
    use egui::{Color32, Context, Event, RawInput, Shape};

    // Рисуем поле в отдельном кадре без окна и собираем его фигуры.
    // Фокус можно запросить до кадра: так проверяется видимый клавиатурный фокус.
    fn frame_shapes(
        value: NumberValue,
        availability: Availability,
        request_focus: bool,
    ) -> Vec<ClippedShape> {
        // Правила поля: сотые доли с единицей измерения.
        let app_config = AppConfig::default();
        let spec = speed_spec();
        let context = Context::default();
        // Фигуры последнего кадра.
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut output = context.run_ui(RawInput::default(), |ui| {
                // Номер виджета тот же, что у поля: по нему ставится фокус.
                let id = ui.make_persistent_id(spec.id_salt);
                if request_focus {
                    // Запрашиваем фокус как это делал бы клик по полю.
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
                // Показываем поле: его фигуры попадут в вывод кадра.
                let _ = NumberField::new(spec.clone(), value, &app_config).show(ui, availability);
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        shapes
    }

    // Ищем нарисованный текст по его содержимому.
    fn painted_text(shapes: &[ClippedShape], text: &str) -> bool {
        // Обходим фигуры кадра в поисках подписи.
        fn walk(shape: &Shape, text: &str) -> bool {
            match shape {
                // Текстовая фигура несёт нарисованную строку.
                Shape::Text(drawn) => drawn.galley.text() == text,
                // Вложенные списки фигур разбираются рекурсивно.
                Shape::Vec(nested) => nested.iter().any(|it| walk(it, text)),
                // Остальные фигуры текста не несут.
                _ => false,
            }
        }
        shapes.iter().any(|clipped| walk(&clipped.shape, text))
    }

    // Ищем обводку нужного цвета: по ней видно кольцо клавиатурного фокуса.
    fn painted_stroke(shapes: &[ClippedShape], color: Color32) -> bool {
        // Обходим фигуры кадра в поисках обводки.
        fn walk(shape: &Shape, color: Color32) -> bool {
            match shape {
                // Прямоугольник поля несёт обводку.
                Shape::Rect(rect) => rect.stroke.color == color,
                // Вложенные списки фигур разбираются рекурсивно.
                Shape::Vec(nested) => nested.iter().any(|it| walk(it, color)),
                // Остальные фигуры обводки не несут.
                _ => false,
            }
        }
        shapes.iter().any(|clipped| walk(&clipped.shape, color))
    }

    #[test]
    // Проверяем, что поле показывает значение с единицей измерения.
    fn field_paints_its_value_with_units() {
        // Поле без фокуса показывает число вместе с единицей.
        let shapes = frame_shapes(NumberValue::Single(1.25), Availability::enabled(), false);
        // Значение видно на кадре целиком.
        assert!(painted_text(&shapes, "1.25x"), "поле не показало значение");
        // Кольца фокуса у поля без фокуса нет.
        assert!(
            !painted_stroke(&shapes, AppConfig::default().theme.focus_ring),
            "поле нарисовало кольцо фокуса без фокуса"
        );
    }

    #[test]
    // Проверяем, что поле с фокусом рисует кольцо и открывает набор числа.
    fn focused_field_shows_focus_ring_and_editor() {
        // Поле с фокусом показывает текстовый ввод вместо готового значения.
        let shapes = frame_shapes(NumberValue::Single(1.25), Availability::enabled(), true);
        // Кольцо фокуса видно: пользователь понимает, куда уйдёт ввод с клавиатуры.
        assert!(
            painted_stroke(&shapes, AppConfig::default().theme.focus_ring),
            "поле не нарисовало кольцо клавиатурного фокуса"
        );
        // Готовое значение с единицей уступило место тексту набора.
        assert!(
            !painted_text(&shapes, "1.25x"),
            "поле в наборе показывает готовое значение вместо текста"
        );
    }

    #[test]
    // Проверяем, что недоступное поле пишет значение приглушённым цветом.
    fn unavailable_field_dims_its_value() {
        // Недоступное поле остаётся видимым, но теряет цвет.
        let shapes = frame_shapes(
            NumberValue::Single(0.5),
            Availability::disabled("Finish the gesture first"),
            false,
        );
        // Значение видно и у недоступного поля.
        assert!(
            painted_text(&shapes, "0.5x"),
            "недоступное поле потеряло значение"
        );
        // Кольца фокуса у недоступного поля нет: фокус туда не доходит.
        assert!(
            !painted_stroke(&shapes, AppConfig::default().theme.focus_ring),
            "недоступное поле нарисовало кольцо фокуса"
        );
    }

    // Правила поля скорости: дробное значение с сотыми долями и единицей «x».
    fn speed_spec() -> NumberSpec<'static> {
        NumberSpec::new("speed", "Speed")
            .suffix("x")
            .range(0.1..=4.0)
            .step(0.01)
            .decimals(2)
    }

    #[test]
    fn an_untouched_text_is_not_an_edit_and_typing_ignores_the_drag_step() {
        let app_config = AppConfig::default();
        let spec = NumberSpec::new("bars", "Bars").step(1.0).decimals(2);
        // Четыре четверти при размере 3/4: в подписи округлённое число.
        let field = NumberField::new(spec.clone(), NumberValue::Single(4.0 / 3.0), &app_config);
        assert_eq!(field.parsed("1.33"), None);
        assert_eq!(field.parsed("1.34"), Some(1.34));
        assert_eq!(field.accept(2.5), NumberEdit::Changed(2.5));
        // Протяжка и стрелки идут по шагам.
        assert_eq!(spec.snap_to_step(2.4), 2.0);
    }

    #[test]
    // Проверяем, что дробная скорость показывается без округления до целого.
    fn fractional_speed_keeps_its_value() {
        // Правила поля скорости.
        let spec = speed_spec();
        // Утверждаем, что половина скорости читается как 0.5x.
        assert_eq!(spec.display_text(NumberValue::Single(0.5)), "0.5x");
        // Утверждаем, что четверть шага сверх единицы не теряется.
        assert_eq!(spec.display_text(NumberValue::Single(1.25)), "1.25x");
        // Утверждаем, что целая скорость печатается без хвостовых нулей.
        assert_eq!(spec.display_text(NumberValue::Single(2.0)), "2x");
        // Утверждаем, что текст набора не содержит единицу измерения.
        assert_eq!(spec.number_text(NumberValue::Single(1.25)), "1.25");
    }

    #[test]
    // Проверяем, что смешанное значение объясняется словом, а не выдуманным числом.
    fn mixed_value_is_labelled_not_invented() {
        // Правила поля скорости.
        let spec = speed_spec();
        // Утверждаем, что смешанный набор показывает надпись.
        assert_eq!(spec.display_text(NumberValue::Mixed), MIXED_LABEL);
        // Утверждаем, что числа у смешанного набора нет: шаг и перетаскивание не с чего считать.
        assert_eq!(NumberValue::Mixed.single(), None);
        // Утверждаем, что набор начинается с пустого места, чтобы новое число вводилось целиком.
        assert_eq!(spec.number_text(NumberValue::Mixed), "");
    }

    #[test]
    // Проверяем, что промежуточные формы набора числом не считаются.
    fn intermediate_forms_are_not_numbers() {
        // Утверждаем, что голый минус — это ещё не число.
        assert_eq!(parse_value("-"), None);
        // Утверждаем, что пустая строка — это ещё не число.
        assert_eq!(parse_value(""), None);
        // Утверждаем, что законченное отрицательное число разбирается.
        assert_eq!(parse_value("-1.5"), Some(-1.5));
        // Утверждаем, что хвостовая точка при наборе читается как целое.
        assert_eq!(parse_value("1."), Some(1.0));
        // Утверждаем, что пробелы и типографский минус приходят от вставки и не мешают разбору.
        assert_eq!(parse_value("− 2"), Some(-2.0));
        // Утверждаем, что бесконечность полю не подходит.
        assert_eq!(parse_value("inf"), None);
        assert_eq!(parse_value("7,5"), Some(7.5));
        assert_eq!(parse_value("50 %"), Some(50.0));
        assert_eq!(parse_value("-12px"), Some(-12.0));
        assert_eq!(parse_value("abc"), None);
        assert_eq!(parse_value("1,000.5"), None);
    }

    #[test]
    // Проверяем, что значение приводится к шагу, диапазону и точности поля.
    fn normalization_applies_step_range_and_precision() {
        // Правила поля скорости.
        let spec = speed_spec();
        // Утверждаем, что значение выше границы упирается в неё.
        assert_eq!(spec.normalize_value(9.0), 4.0);
        // Утверждаем, что значение ниже границы упирается в неё.
        assert_eq!(spec.normalize_value(0.0), 0.1);
        // Утверждаем, что значение приводится к шагу сотых.
        assert_eq!(spec.normalize_value(1.254), 1.25);
        // Утверждаем, что двоичный мусор убирается точностью поля.
        assert_eq!(spec.normalize_value(0.1 + 0.2), 0.3);
    }

    #[test]
    // Проверяем, что повтор значения изменением не считается, а сдвиг на шаг — считается.
    fn repeated_value_is_not_a_change() {
        // Собираем настоящее поле: виджет строится без окна, ему нужен только конфиг.
        let config = AppConfig::default();
        // Поле скорости с текущим значением 1.25x.
        let field = NumberField::new(speed_spec(), NumberValue::Single(1.25), &config);
        // Приводим к правилам поля то же самое значение: оно совпадает с текущим.
        assert_eq!(field.stepped_edit(1.25, 1.254), NumberEdit::Unchanged);
        // Сдвиг на шаг поля — настоящее изменение.
        assert_eq!(field.stepped_edit(1.25, 1.26), NumberEdit::Changed(1.26));
        // Значение за границей диапазона упирается в границу, а не уходит за неё.
        assert_eq!(field.stepped_edit(1.25, 9.0), NumberEdit::Changed(4.0));
    }

    #[test]
    // Проверяем печать числа: точность поля, хвостовые нули и отрицательный ноль.
    fn number_printing_is_readable() {
        // Утверждаем, что целое число печатается без дробной части.
        assert_eq!(format_number(45.0, 2), "45");
        // Утверждаем, что дробная часть сохраняется.
        assert_eq!(format_number(45.5, 2), "45.5");
        // Утверждаем, что лишние нули не печатаются.
        assert_eq!(format_number(0.50, 2), "0.5");
        // Утверждаем, что ноль без знака: минус перед нулём путал бы пользователя.
        assert_eq!(format_number(-0.0, 2), "0");
    }

    /// Быстрая рука не теряет цифр: сколько бы нажатий ни попало в один кадр, число то, что набрано.
    #[test]
    fn digits_and_enter_may_share_a_frame() {
        let config = AppConfig::default();
        let typed = |text: &str| Event::Text(text.to_owned());
        let enter = || Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let frames = [
            vec![vec![typed("2"), typed("0"), typed("0"), enter()]],
            vec![
                vec![typed("2")],
                vec![typed("0")],
                vec![typed("0"), enter()],
            ],
            vec![vec![typed("2"), typed("0")], vec![typed("0"), enter()]],
            vec![
                vec![typed("2")],
                vec![typed("0"), typed("0")],
                vec![enter()],
            ],
        ];
        for typed_by_frame in frames {
            let context = Context::default();
            let mut value = 100.0;
            let mut show = |events: Vec<Event>, focus: bool| {
                let input = RawInput {
                    events,
                    ..Default::default()
                };
                let mut output = context.run_ui(input, |ui| {
                    let spec = NumberSpec::new("Scale", "Scale")
                        .range(1.0..=400.0)
                        .step(1.0);
                    if focus {
                        let id = ui.make_persistent_id(spec.id_salt);
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    let shown = NumberField::new(spec, NumberValue::Single(value), &config)
                        .show(ui, Availability::enabled());
                    if let NumberEdit::Changed(next) = shown.edit {
                        value = next;
                    }
                });
                output.textures_delta.clear();
            };
            show(Vec::new(), true);
            for events in typed_by_frame.clone() {
                show(events, false);
            }
            show(Vec::new(), false);
            assert_eq!(value, 200.0, "{typed_by_frame:?}");
        }
    }

    /// При русской раскладке клавиша точки даёт «ю»: набранное с ней число принимается.
    #[test]
    fn russian_layout_decimal_point_is_accepted() {
        let config = AppConfig::default();
        let context = Context::default();
        let mut value = 1.0;
        let enter = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let typed = |text: &str| Event::Text(text.to_owned());
        let frames = [
            Vec::new(),
            vec![typed("0"), typed("ю"), typed("5"), enter],
            Vec::new(),
        ];
        for (number, events) in frames.into_iter().enumerate() {
            let input = RawInput {
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |ui| {
                let spec = speed_spec();
                if number == 0 {
                    let id = ui.make_persistent_id(spec.id_salt);
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
                let shown = NumberField::new(spec, NumberValue::Single(value), &config)
                    .show(ui, Availability::enabled());
                if let NumberEdit::Changed(next) = shown.edit {
                    value = next;
                }
            });
            output.textures_delta.clear();
        }
        assert_eq!(value, 0.5);
        assert_eq!(parse_value("-2Ю25"), Some(-2.25));
    }
}
