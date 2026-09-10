//! Правая панель свойств: вкладки, слайдеры, числовые поля, переключатели и выравнивание.
//! Панель получает клип только для чтения и правит локальную копию стиля:
//! документ меняется командой, которую вернувшийся список несёт владельцу документа.
//!
//! Перетаскивание слайдера и числового поля — жест: нажатие открывает его, отпускание
//! подтверждает. Пока жест открыт, промежуточные значения остаются живым предпросмотром и в
//! историю правок не попадают: одна запись появляется только на подтверждении.
//! Набор числа в поле жестом не является: значение уходит документу один раз, на подтверждении.

use core::ops::RangeInclusive;

use eframe::egui::{Align, FontId, Layout, Response, Ui};

use crate::config::AppConfig;
// Импортируем действия интерфейса: панель сообщает о правках и о границах жеста.
use crate::editor::{EditorAction, EditorCommand};
use crate::model::clip_style::{AnimationPreset, ClipStyle};
use crate::model::project::{Clip, Speed};
use crate::model::settings::FrameSize;
use crate::state::UiState;
use crate::state::inspector::{InspectorTab, VideoSubtab};
use crate::widgets::chrome::{
    icon_button, keyframe_diamond, pill_tab, reset_button, text_tab, toggle_switch, track_slider,
};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
// Импортируем числовое поле: значение свойства вводится, а не только показывается.
use crate::widgets::number_field::{
    NumberEdit, NumberField, NumberFieldResponse, NumberSpec, NumberValue,
};

// Границы скорости: за ними монтаж теряет смысл, а документ хранит точную дробь.
const SPEED_MIN: f32 = 0.1;
const SPEED_MAX: f32 = 4.0;
// Шаг и точность скорости: сотые доли множителя.
// Именно поэтому 0.5x и 1.25x показываются без округления до целого.
const SPEED_STEP: f64 = 0.01;
const SPEED_DECIMALS: u8 = 2;
// Ширина дорожки слайдера в строке свойства.
const SLIDER_WIDTH: f32 = 118.0;
// Ширина числового поля значения.
const FIELD_WIDTH: f32 = 58.0;
// Размер шрифта подписи оси рядом с полем (X и Y у положения).
const AXIS_FONT_SIZE: f32 = 11.0;
// Границы угла поворота: полный оборот в обе стороны.
const ROTATION_MIN: f64 = -180.0;
const ROTATION_MAX: f64 = 180.0;
// Шаг и точность угла: десятые доли градуса, показанные с двумя знаками.
const ROTATION_STEP: f64 = 0.1;
const ROTATION_DECIMALS: u8 = 2;

// Границы жеста правки: начало и конец перетаскивания, случившиеся в этом кадре.
// Панель собирает их по откликам слайдеров и полей и превращает в начало и подтверждение жеста.
#[derive(Debug, Default)]
struct DragLifecycle {
    // Перетаскивание началось в этом кадре.
    started: bool,
    // Перетаскивание закончилось в этом кадре.
    finished: bool,
}

// Реализация слежения за границами перетаскивания.
impl DragLifecycle {
    // Читаем отклик контрола: он сам знает, когда началось и закончилось перетаскивание.
    fn follow(&mut self, response: &Response) {
        // Нажатие открывает жест: правки этого и следующих кадров станут одной записью истории.
        if response.drag_started() {
            // Отмечаем начало жеста.
            self.started = true;
        }
        // Отпускание подтверждает жест: история получает одну запись.
        if response.drag_stopped() {
            // Отмечаем конец жеста.
            self.finished = true;
        }
    }

    // Начался ли жест в этом кадре.
    fn started(&self) -> bool {
        // Панель по этому признаку добавит действие начала жеста.
        self.started
    }

    // Закончился ли жест в этом кадре.
    fn finished(&self) -> bool {
        // Панель по этому признаку добавит действие подтверждения жеста.
        self.finished
    }
}

// Параметры строки свойства: подпись, значение, диапазон и единицы измерения.
// Пакет параметров вместо длинного списка аргументов: вызов читается по именам полей.
struct PropertyRow<'a> {
    // Подпись строки: её видит пользователь и читает программа чтения с экрана.
    label: &'static str,
    // Постоянная часть идентификатора поля: по ней egui помнит фокус и незавершённый набор.
    id_salt: &'static str,
    // Значение, которое правит строка: локальная копия стиля клипа.
    value: &'a mut f32,
    // Допустимый диапазон значения.
    range: RangeInclusive<f32>,
    // Единица измерения, показываемая рядом с числом.
    suffix: &'static str,
    // Точность отображения: столько же знаков хранит слайдер.
    decimals: u8,
    // Шаг изменения при перетаскивании и стрелках.
    step: f32,
}

// Итог строки свойства: отклики обоих контролов.
// Панели они нужны для границ жеста: перетаскивание может начаться и на дорожке, и на поле.
struct RowOutcome {
    // Отклик слайдера.
    slider: Response,
    // Отклик числового поля вместе с тем, что случилось со значением.
    field: NumberFieldResponse,
}

// Привести значение к шагу и точности строки: слайдер пишет произвольную дробь.
// Без этого поле показывало бы одно число, а документ хранил другое.
fn align_to_row_spec(spec: &NumberSpec, value: &mut f32) {
    // Правила поля применяются к значению стиля целиком: диапазон, шаг и точность.
    *value = spec.normalize_value(f64::from(*value)) as f32;
}

// Собрать правила числового поля из параметров строки.
fn row_spec(row: &PropertyRow<'_>) -> NumberSpec {
    // Подпись, единицы, диапазон, шаг и точность приходят из строки без пересчёта на месте.
    NumberSpec::new(row.id_salt, row.label)
        .suffix(row.suffix)
        .range(f64::from(*row.range.start())..=f64::from(*row.range.end()))
        .step(f64::from(row.step))
        .decimals(row.decimals)
        .width(FIELD_WIDTH)
}

// Рисуем строку «подпись — слайдер — числовое поле — ромб ключа».
// Оба контрола правят одно значение: слайдер тянется мышью, поле принимает число и перетаскивание.
fn slider_row(ui: &mut Ui, row: PropertyRow<'_>, config: &AppConfig) -> RowOutcome {
    // Строка собирается одним горизонтальным блоком.
    ui.horizontal(|line| {
        line.set_width(line.available_width());
        line.colored_label(config.theme.text_secondary, row.label);
        line.add_space(8.0);
        // Правила поля нужны и слайдеру: он хранит значение с той же точностью.
        let spec = row_spec(&row);
        // Отклик слайдера возвращаем наружу как результат строки.
        let slider = track_slider(
            line,
            row.value,
            row.range.clone(),
            SLIDER_WIDTH,
            row.label,
            config,
        );
        // Слайдер мог написать произвольную дробь: приводим значение к точности строки.
        align_to_row_spec(&spec, row.value);
        // Числовое поле показывает то же значение: набор, перетаскивание и стрелки.
        let field = NumberField::new(spec, NumberValue::Single(f64::from(*row.value)), config)
            // Свойства клипа доступны всегда: запрет правки на заблокированной дорожке
            // остаётся за контроллером, который отвечает причиной отказа.
            .show(line, Availability::enabled());
        let _ = keyframe_diamond(line, config);
        // Подтверждённое или перетаскиваемое значение возвращается в локальную копию стиля.
        if let NumberEdit::Changed(next) = field.edit {
            // Поле хранит значение как f64, а стиль — как f32.
            *row.value = next as f32;
        }
        // Результатом строки становятся отклики обоих контролов.
        RowOutcome { slider, field }
    })
    // Забираем результат из внутреннего ответа блока.
    .inner
}

// Следим за границами жеста обоих контролов строки.
fn follow_row(drag: &mut DragLifecycle, outcome: &RowOutcome) {
    // Перетаскивание слайдера открывает и подтверждает жест.
    drag.follow(&outcome.slider);
    // Перетаскивание значения в числовом поле делает то же самое.
    drag.follow(&outcome.field.response);
}

// Показать числовое поле для значения стиля и вернуть его отклик.
// Так рисуются значения без слайдера: положение по осям.
fn style_number_field(
    ui: &mut Ui,
    // Правила поля: подпись, единицы, диапазон, шаг и точность.
    spec: NumberSpec,
    // Значение стиля, которое правит поле.
    value: &mut f32,
    config: &AppConfig,
) -> NumberFieldResponse {
    // Поле показывает текущее значение стиля.
    let field = NumberField::new(spec, NumberValue::Single(f64::from(*value)), config)
        // Свойства клипа доступны всегда: запрет правки решает контроллер.
        .show(ui, Availability::enabled());
    // Подтверждённое или перетаскиваемое значение возвращается в стиль.
    if let NumberEdit::Changed(next) = field.edit {
        // Поле хранит значение как f64, а стиль — как f32.
        *value = next as f32;
    }
    // Отклик нужен панели для границ жеста.
    field
}

// Готовим правила поля поворота.
// Их используют и поле значения, и приведение к точности после слайдера.
fn rotation_spec() -> NumberSpec {
    // Угол живёт в градусах, шаг — десятые доли, показ — два знака.
    NumberSpec::new("rotation", "Rotate")
        .suffix("°")
        .range(ROTATION_MIN..=ROTATION_MAX)
        .step(ROTATION_STEP)
        .decimals(ROTATION_DECIMALS)
        .width(FIELD_WIDTH)
}

// Готовим правила поля положения по одной оси.
fn position_spec(id_salt: &'static str, label: &'static str, extent: f32) -> NumberSpec {
    // Кадр проекта задаёт пределы: дальше этого клип уезжает за пределы видимой области.
    NumberSpec::new(id_salt, label)
        // Единица измерения — пиксели кадра проекта.
        .suffix("px")
        .range(-f64::from(extent)..=f64::from(extent))
        // Шаг в один пиксель: точность поля совпадает с шагом.
        .step(1.0)
        .decimals(0)
        .width(FIELD_WIDTH)
}

// Рисуем подпись оси перед полем: внутри поля место занято числом.
fn axis_label(ui: &mut Ui, text: &str, config: &AppConfig) {
    // Подпись оси приглушена: она поясняет поле, а не спорит с ним.
    ui.label(
        eframe::egui::RichText::new(text)
            .font(FontId::proportional(AXIS_FONT_SIZE))
            .color(config.theme.text_secondary),
    );
}

// Рисуем панель свойств и собираем действия правок.
// Панель читает клип из документа и работает с локальной копией стиля.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    clip: Option<&Clip>,
    frame: FrameSize,
) -> Vec<EditorAction> {
    // Команды кадра: панель собирает их, а применяет владелец документа.
    let mut commands: Vec<EditorCommand> = Vec::new();
    // Границы жеста перетаскивания: их собирают отклики контролов этого кадра.
    let mut drag = DragLifecycle::default();
    ui.add_space(6.0);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 4.0;
        row.add_space(8.0);
        for tab in InspectorTab::all() {
            // Отметка вкладки приходит из состояния инспектора.
            let selection = Selection::of(state.inspector.tab == tab);
            if text_tab(row, tab.label(), selection, config).clicked() {
                state.inspector.select_tab(tab);
            }
        }
    });
    ui.add_space(6.0);
    // Без выделенного клипа инспектор показывает понятную пустую заглушку.
    let Some(clip) = clip else {
        ui.add_space(8.0);
        ui.colored_label(
            config.theme.text_secondary,
            "Select a clip to edit its properties.",
        );
        return commands.into_iter().map(EditorAction::Command).collect();
    };
    // Идентификатор клипа: команды адресуют объект устойчивым значением, а не позицией.
    let clip_id = clip.id();
    // Локальная копия стиля: панель правит её, а документ меняется только командой.
    let mut style = clip.style().clone();
    // Раскладываем вкладки по смыслу: каждая работает со своей частью состояния клипа.
    match state.inspector.tab {
        InspectorTab::Video => show_video(ui, state, config, &mut style, frame, &mut drag),
        InspectorTab::Audio => {
            ui.add_space(8.0);
            // Громкость тянется слайдером и правится числом: оба идут одной строкой.
            let outcome = slider_row(
                ui,
                PropertyRow {
                    label: "Volume",
                    id_salt: "volume",
                    value: &mut style.volume,
                    range: 0.0..=200.0,
                    suffix: "%",
                    // Целые проценты: так громкость и отображается.
                    decimals: 0,
                    step: 1.0,
                },
                config,
            );
            // Границы жеста приходят от обоих контролов строки.
            follow_row(&mut drag, &outcome);
        }
        InspectorTab::Speed => {
            ui.add_space(8.0);
            // Скорость живёт на клипе, а не в стиле: работаем с локальным множителем.
            let mut multiplier = clip.speed().multiplier();
            let outcome = slider_row(
                ui,
                PropertyRow {
                    label: "Speed",
                    id_salt: "speed",
                    value: &mut multiplier,
                    range: SPEED_MIN..=SPEED_MAX,
                    suffix: "x",
                    // Сотые доли множителя: 0.5x и 1.25x показываются без округления до целого.
                    decimals: SPEED_DECIMALS,
                    step: SPEED_STEP as f32,
                },
                config,
            );
            // Границы жеста приходят от обоих контролов строки.
            follow_row(&mut drag, &outcome);
            // Строка изменила множитель любым способом: слайдером или набором числа.
            if multiplier != clip.speed().multiplier() {
                // Строка уже привела множитель к сотым: скорость собирается из точной дроби,
                // а при ошибке остаётся прежней, и в документ ничего не уходит.
                if let Ok(new_speed) = Speed::from_multiplier(multiplier)
                    && new_speed != clip.speed()
                {
                    // Отправляем команду с точной скоростью, а не сырым числом контрола.
                    commands.push(EditorCommand::SetClipSpeed {
                        clip: clip_id,
                        speed: new_speed,
                    });
                }
            }
        }
        InspectorTab::Animation => show_animation(ui, config, &mut style),
        InspectorTab::Adjustment => {
            ui.add_space(8.0);
            // Экспозиция и насыщенность — те же строки с живым предпросмотром.
            let exposure = slider_row(
                ui,
                PropertyRow {
                    label: "Exposure",
                    id_salt: "exposure",
                    value: &mut style.exposure,
                    range: -100.0..=100.0,
                    suffix: "",
                    decimals: 0,
                    step: 1.0,
                },
                config,
            );
            follow_row(&mut drag, &exposure);
            let saturation = slider_row(
                ui,
                PropertyRow {
                    label: "Saturation",
                    id_salt: "saturation",
                    value: &mut style.saturation,
                    range: -100.0..=100.0,
                    suffix: "",
                    decimals: 0,
                    step: 1.0,
                },
                config,
            );
            follow_row(&mut drag, &saturation);
        }
    }
    // Панель изменила локальную копию — просим заменить стиль клипа целиком.
    // Сравнение с документом само отсекает no-op: слайдер, стоящий на месте, молчит.
    if style != *clip.style() {
        // Отправляем весь стиль: остальные свойства приходят без изменений.
        commands.push(EditorCommand::SetClipStyle {
            clip: clip_id,
            style,
        });
    }
    // Собираем действия кадра в порядке выполнения: жест открывается до правок и
    // подтверждается после них, иначе подтверждение попало бы на закрытый жест.
    let mut actions: Vec<EditorAction> = Vec::new();
    // Начало жеста идёт первым действием кадра.
    if drag.started() {
        actions.push(EditorAction::BeginGesture);
    }
    // Правки свойств идут между началом и подтверждением жеста.
    actions.extend(commands.into_iter().map(EditorAction::Command));
    // Подтверждение жеста идёт последним действием кадра.
    if drag.finished() {
        actions.push(EditorAction::CommitGesture);
    }
    // Возвращаем действия кадра слою приложения.
    actions
}

fn show_video(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    style: &mut ClipStyle,
    frame: FrameSize,
    // Границы жеста: слайдеры и поля подраздела сообщают о начале и конце перетаскивания.
    drag: &mut DragLifecycle,
) {
    // Половины ширины и высоты кадра проекта для кнопок выравнивания и пределов положения.
    let half_width = frame.width() as f32 / 2.0;
    let half_height = frame.height() as f32 / 2.0;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 4.0;
        row.add_space(8.0);
        for subtab in VideoSubtab::all() {
            // Отметка подраздела тоже приходит из состояния инспектора.
            let selection = Selection::of(state.inspector.video_subtab == subtab);
            if pill_tab(row, subtab.label(), selection, config).clicked() {
                state.inspector.select_video_subtab(subtab);
            }
        }
    });
    if state.inspector.video_subtab != VideoSubtab::Basic {
        ui.add_space(16.0);
        ui.colored_label(
            config.theme.text_secondary,
            "No controls are available for this demo section.",
        );
        return;
    }
    ui.add_space(10.0);
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_primary, "Position & Size");
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            let _ = keyframe_diamond(right, config);
            if reset_button(right, config).clicked() {
                *style = ClipStyle::default();
            }
        });
    });
    ui.add_space(6.0);
    // Масштаб тянется слайдером и правится числом: его перетаскивание открывает и подтверждает жест.
    let scale = slider_row(
        ui,
        PropertyRow {
            label: "Scale",
            id_salt: "scale",
            value: &mut style.scale,
            range: 10.0..=200.0,
            suffix: "%",
            // Целые проценты: так масштаб и отображается.
            decimals: 0,
            step: 1.0,
        },
        config,
    );
    follow_row(drag, &scale);
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_secondary, "Uniform scale");
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            // Подпись тумблера нужна и рядом с ним, и программе чтения с экрана.
            if toggle_switch(
                right,
                Selection::of(style.uniform_scale),
                "Uniform scale",
                config,
            )
            .clicked()
            {
                style.uniform_scale = !style.uniform_scale;
            }
        });
    });
    let position = ui
        .horizontal(|row| {
            row.add_space(8.0);
            row.colored_label(config.theme.text_secondary, "Position");
            row.add_space(8.0);
            // Подписи осей стоят перед полями: внутри поля место занято числом.
            axis_label(row, "X", config);
            // Настоящее числовое поле вместо нарисованной подписи: значение можно ввести.
            let x = style_number_field(
                row,
                position_spec("position_x", "Position X", half_width),
                &mut style.pos_x,
                config,
            );
            axis_label(row, "Y", config);
            // Вторая ось устроена так же.
            let y = style_number_field(
                row,
                position_spec("position_y", "Position Y", half_height),
                &mut style.pos_y,
                config,
            );
            let _ = keyframe_diamond(row, config);
            // Отклики обоих полей нужны панели для границ жеста.
            (x, y)
        })
        // Забираем отклики полей из внутреннего ответа строки.
        .inner;
    // Значение положения тянется мышью: перетаскивание поля считается жестом.
    drag.follow(&position.0.response);
    // Вторая ось сообщает о жесте так же.
    drag.follow(&position.1.response);
    // Строка поворота: значение вводится числом, а тянется слайдером.
    let rotate = ui
        .horizontal(|row| {
            row.add_space(8.0);
            row.colored_label(config.theme.text_secondary, "Rotate");
            row.add_space(8.0);
            // Правила поля поворота: они же приводят значение, записанное слайдером.
            let spec = rotation_spec();
            // Угол вводится числом с шагом в десятые доли градуса.
            let field = style_number_field(row, spec.clone(), &mut style.rotation, config);
            // Отклик слайдера поворота уходит наружу вместе с результатом строки.
            let slider = track_slider(
                row,
                &mut style.rotation,
                // Границы угла приходят из общих констант поля.
                ROTATION_MIN as f32..=ROTATION_MAX as f32,
                90.0,
                "Rotate",
                config,
            );
            // Слайдер пишет произвольную дробь: приводим угол к правилам поля.
            style.rotation = spec.normalize_value(f64::from(style.rotation)) as f32;
            let _ = keyframe_diamond(row, config);
            // Результатом строки становятся отклики обоих контролов.
            (field, slider)
        })
        // Забираем отклики из внутреннего ответа блока.
        .inner;
    // Перетаскивание угла тоже считается жестом: и полем, и слайдером.
    drag.follow(&rotate.0.response);
    drag.follow(&rotate.1);
    ui.add_space(8.0);
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.spacing_mut().item_spacing.x = 4.0;
        let buttons = [
            (IconKind::AlignLeft, "Align left"),
            (IconKind::AlignCenter, "Align center"),
            (IconKind::AlignRight, "Align right"),
            (IconKind::AlignTop, "Align top"),
            (IconKind::AlignMiddle, "Align middle"),
            (IconKind::AlignBottom, "Align bottom"),
        ];
        for (kind, tooltip) in buttons {
            if icon_button(
                row,
                24.0,
                kind,
                config.theme.text_secondary,
                Selection::Selected,
                tooltip,
                config,
            )
            .clicked()
            {
                // Выравнивание сажает клип на край кадра проекта вместо
                // старых жёстких констант, рассчитанных под 1920×1080.
                match kind {
                    IconKind::AlignLeft => style.pos_x = -half_width,
                    IconKind::AlignCenter => style.pos_x = 0.0,
                    IconKind::AlignTop => style.pos_y = -half_height,
                    IconKind::AlignMiddle => style.pos_y = 0.0,
                    IconKind::AlignBottom => style.pos_y = half_height,
                    _ => {}
                }
            }
        }
    });
    ui.add_space(10.0);
    flag_row(ui, "Blend", &mut style.blend, config);
    flag_row(ui, "Stabilize", &mut style.stabilize, config);
    flag_row(ui, "Noise reduction", &mut style.denoise, config);
    flag_row(ui, "Auto reframe", &mut style.auto_reframe, config);
}

fn flag_row(ui: &mut Ui, label: &'static str, value: &mut bool, config: &AppConfig) {
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_primary, label);
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            let _ = keyframe_diamond(right, config);
            // Подпись тумблера повторяет подпись строки.
            if toggle_switch(right, Selection::of(*value), label, config).clicked() {
                *value = !*value;
            }
        });
    });
}

// Установить или снять повторно нажатый пресет анимации на стиле клипа.
fn toggle_preset(style: &mut ClipStyle, preset: AnimationPreset) {
    // Повторный клик снимает тот же пресет, другой клик заменяет его.
    style.animation = (style.animation != Some(preset)).then_some(preset);
}

fn show_animation(ui: &mut Ui, config: &AppConfig, style: &mut ClipStyle) {
    ui.add_space(10.0);
    ui.colored_label(config.theme.text_primary, "In animation");
    ui.add_space(6.0);
    ui.horizontal(|row| {
        row.add_space(8.0);
        for preset in [
            AnimationPreset::Fade,
            AnimationPreset::Slide,
            AnimationPreset::Zoom,
        ] {
            // Пресет подсвечен, если он уже применён к стилю клипа.
            let selection = Selection::of(style.animation == Some(preset));
            if pill_tab(row, preset.label(), selection, config).clicked() {
                toggle_preset(style, preset);
            }
        }
    });
}
