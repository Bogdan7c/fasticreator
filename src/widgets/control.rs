//! Типизированные состояния контролов: фаза взаимодействия, отметка модели, доступность и фокус.
//!
//! Здесь только слой представления: признаки нигде не хранятся между кадрами — их каждый кадр
//! даёт egui из ввода, а модуль превращает их в конкретные цвета и в правило «работает или нет».
//! Значения контролов (ползунки, активный инструмент, выделение клипа) принадлежат своим
//! владельцам в `state` и `model` — этот модуль их не касается.
//!
//! Четыре признака независимы и не сливаются в один перечень состояний:
//! фаза ([`InteractionPhase`]) говорит про мышь, отметка ([`Selection`]) — про модель,
//! доступность ([`Availability`]) — про право пользователя воспользоваться контролом,
//! фокус ([`Focus`]) — про клавиатуру. Их сочетание описывает [`ControlState`].
//!
//! Семейства контролов описаны конструкторами [`ControlStyle`]: панель выбирает семейство,
//! а цвет конкретного состояния подставляют [`ControlStyle::fill`] и [`ControlStyle::text`].
//!
//! Недоступность устроена одним способом для всех контролов: место под контрол занимает
//! [`allocate_control`] (или [`allocate_control_with_id`] для контролов с собственным состоянием),
//! а выключенный контрол живёт в дочерней панели без ввода. egui снимает с него клик,
//! перетаскивание и интерес клавиатурного фокуса, поэтому недоступный контрол молчит и для мыши,
//! и для Tab с Enter — его не нужно «гасить» проверкой в каждой панели.
//!
//! Дочерняя панель тратит ровно один номер разметки — столько же, сколько обычный контрол:
//! egui сопоставляет нажатие и отпускание по номеру виджета, и сдвиг номеров терял бы уже
//! начатый клик. Живописец родителя при этом не приглушается: цвета недоступного контрола
//! выбирает [`ControlStyle`], а не общий полупрозрачный слой egui, иначе цвета складывались бы.

use eframe::egui::{Color32, Id, Response, Sense, Stroke, Ui, UiBuilder, Vec2};

use crate::config::AppTheme;

/// Фаза взаимодействия контрола в текущем кадре.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionPhase {
    /// Курсор мимо контрола, кнопка мыши не нажата.
    Idle,
    /// Курсор стоит над контролом.
    Hovered,
    /// Кнопка мыши нажата именно на этом контроле.
    Pressed,
    /// Контрол тянут мышью: ползунок, дорожка, полоса прокрутки.
    Dragged,
}

impl InteractionPhase {
    /// Считать фазу из отклика egui.
    /// Порядок проверок задаёт приоритет: перетаскивание старше нажатия, нажатие старше курсора.
    pub fn from_response(response: &Response) -> Self {
        // Тянут мышью — самая сильная фаза.
        if response.dragged() {
            Self::Dragged
        // Кнопка мыши нажата на этом контроле.
        } else if response.is_pointer_button_down_on() {
            Self::Pressed
        // Курсор над контролом, мышь не нажата.
        } else if response.hovered() {
            Self::Hovered
        // Мышь не участвует в этом контроле.
        } else {
            Self::Idle
        }
    }
}

/// Отметка контрола по состоянию модели, а не по мыши.
///
/// Отдельный тип вместо `bool`, чтобы вызов читался без заглядывания в сигнатуру:
/// `icon_button(..., Selection::Selected, "Layout")` против `icon_button(..., true, "Layout")`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// Обычное состояние контрола.
    Normal,
    /// Контрол выбран, включён или применён по состоянию модели.
    Selected,
}

impl Selection {
    /// Перевести флаг модели в отметку контрола.
    pub fn of(model_flag: bool) -> Self {
        // Один и тот же переключатель встречается и в модели, и в UI.
        if model_flag {
            Self::Selected
        } else {
            Self::Normal
        }
    }

    /// Выбран ли контрол по модели.
    pub fn is_selected(self) -> bool {
        self == Self::Selected
    }
}

/// Доступность контрола вместе с причиной недоступности.
///
/// Доступность — признак состояния, а не оформление: недоступный контрол не принимает ни мышь,
/// ни клавиатуру, а причина уходит в подсказку и в доступное имя, чтобы выключенность не выглядела
/// поломкой. Причина необязательна: контролу, который всегда работает, объяснять нечего.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    // Работает ли контрол прямо сейчас.
    enabled: bool,
    // Почему контрол выключен: фраза для подсказки.
    reason: Option<&'static str>,
}

impl Availability {
    /// Контрол работает: ввод доходит до него.
    pub const fn enabled() -> Self {
        // Неработающему контролу причина не нужна — её просто нет.
        Self {
            enabled: true,
            reason: None,
        }
    }

    /// Контрол выключен, и рядом лежит объяснение для пользователя.
    pub const fn disabled(reason: &'static str) -> Self {
        // Причина обязательна: выключенный контрол без объяснения выглядит поломкой.
        Self {
            enabled: false,
            reason: Some(reason),
        }
    }

    /// Может ли контрол выполнять действие.
    pub fn is_enabled(self) -> bool {
        // Панель и виджет спрашивают это, чтобы отличить работающий контрол от погашенного.
        self.enabled
    }

    /// Причина недоступности: есть только у выключенного контрола.
    pub fn reason(self) -> Option<&'static str> {
        // Причина нужна подсказке и доступному имени.
        self.reason
    }
}

/// Клавиатурный фокус контрола в текущем кадре.
///
/// Фокус не хранится между кадрами и не выводится из нажатия мыши: его ведёт egui,
/// а контрол только показывает его пользователю и получает по нему клавиатурный ввод.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// Контрол не получает клавиатурный ввод.
    Unfocused,
    /// На контроле стоит клавиатурный фокус: видно кольцо, ввод доходит сюда.
    Focused,
}

impl Focus {
    /// Перевести признак фокуса egui в отметку контрола.
    pub fn of(focused: bool) -> Self {
        // Признак приходит из отклика egui и живёт один кадр.
        if focused {
            Self::Focused
        } else {
            Self::Unfocused
        }
    }

    /// Стоит ли на контроле клавиатурный фокус.
    pub fn is_focused(self) -> bool {
        // По этому признаку виджет рисует кольцо фокуса.
        self == Self::Focused
    }
}

/// Состояние контрола: мышь, модель, доступность и клавиатурный фокус вместе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlState {
    // Фаза берётся из отклика egui, а не хранится между кадрами.
    phase: InteractionPhase,
    // Отметка модели: выбранная вкладка, активный инструмент, включённый тумблер.
    selection: Selection,
    // Доступность приходит от владельца состояния вместе с причиной выключенности.
    availability: Availability,
    // Клавиатурный фокус приходит из отклика egui.
    focus: Focus,
}

impl ControlState {
    /// Состояние по отклику egui: фаза и фокус от egui, отметка и доступность от владельца.
    pub fn of(response: &Response, selection: Selection, availability: Availability) -> Self {
        // Все четыре признака одного контрола собираются в одном месте.
        Self::from_marks(
            // Фазу мыши считает egui из ввода этого кадра.
            InteractionPhase::from_response(response),
            // Отметку модели называет панель: контрол о документе не знает.
            selection,
            // Доступность приходит с причиной, чтобы объяснить выключенность.
            availability,
            // Фокус ведёт egui: контрол только показывает его.
            Focus::of(response.has_focus()),
        )
    }

    /// Полное состояние из явных признаков: нужно виджетам и тестам без отклика egui.
    /// Например, поле рисует своё оформление до появления ввода.
    pub fn from_marks(
        phase: InteractionPhase,
        selection: Selection,
        availability: Availability,
        focus: Focus,
    ) -> Self {
        // Признаки независимы: ни один не выводится из остальных.
        Self {
            phase,
            selection,
            availability,
            focus,
        }
    }

    /// Фаза взаимодействия мыши.
    pub fn phase(self) -> InteractionPhase {
        self.phase
    }

    /// Выбран ли контрол по модели.
    pub fn is_selected(self) -> bool {
        self.selection.is_selected()
    }

    /// Курсор на контроле или мышь уже нажата — основа для смены цвета текста.
    pub fn is_engaged(self) -> bool {
        // Покой остаётся только у Idle: остальные фазы означают участие мыши.
        self.phase != InteractionPhase::Idle
    }

    /// Доступность контрола вместе с причиной недоступности.
    pub fn availability(self) -> Availability {
        // Панель спрашивает это там, где ей важно отличить работающий контрол от погашенного.
        self.availability
    }

    /// Стоит ли на контроле клавиатурный фокус.
    pub fn is_focused(self) -> bool {
        // Виджет по этому признаку рисует кольцо фокуса.
        self.focus.is_focused()
    }
}

/// Место под контрол, у которого честно выключен ввод.
///
/// Недоступность реализуется одним способом для всех контролов: egui вычитает из чувствительности
/// клик и перетаскивание, не заводит интерес клавиатурного фокуса и не показывает наведение.
/// Поэтому недоступный контрол не срабатывает ни мышью, ни Tab с Enter, а не «гасится» проверкой
/// в панели, которую легко забыть. Чувствительность при этом не меняется между кадрами:
/// `Sense` остаётся прежним, выключается только сам факт взаимодействия.
///
/// Живописец не трогаем: цвета недоступного контрола выбирает [`ControlStyle`], а не общий
/// полупрозрачный слой egui.
pub fn allocate_control(
    ui: &mut Ui,
    size: Vec2,
    sense: Sense,
    availability: Availability,
) -> Response {
    // Доступный контрол занимает место и получает ввод обычным порядком.
    if availability.is_enabled() {
        return ui.allocate_exact_size(size, sense).1;
    }
    // Недоступный контрол живёт в дочерней панели без ввода и занимает место её средствами:
    // панель тратит ровно один номер разметки — столько же, сколько обычный контрол, поэтому
    // номера соседних контролов не зависят от доступности. Подробности: заголовок модуля.
    ui.scope_builder(UiBuilder::new().disabled(), |disabled| {
        disabled.allocate_exact_size(size, sense).1
    })
    .inner
}

/// Занять место под контрол с номером виджета, который ведёт вызывающий код.
///
/// Нужно контролам с собственным состоянием: черновик набора и клавиатурный фокус живут
/// по одному номеру, поэтому номер нельзя брать из разметки — он должен переживать кадры.
pub fn allocate_control_with_id(
    ui: &mut Ui,
    // Номер виджета: он же связывает контрол с его состоянием между кадрами.
    id: Id,
    size: Vec2,
    sense: Sense,
    availability: Availability,
) -> Response {
    // Место занимает разметка, а контрол отвечает по своему номеру.
    if availability.is_enabled() {
        // Доступный контрол получает ввод обычным порядком.
        let (_, rect) = ui.allocate_space(size);
        return ui.interact(rect, id, sense);
    }
    // Выключенный контрол отвечает так же, но в дочерней панели без ввода.
    ui.scope_builder(UiBuilder::new().disabled(), |disabled| {
        let (_, rect) = disabled.allocate_space(size);
        disabled.interact(rect, id, sense)
    })
    .inner
}

/// Доступное имя контрола: что он делает, а для выключенного — ещё и почему.
///
/// Имя читает программа чтения с экрана, поэтому причина входит в него, а не остаётся
/// только во всплывающей подсказке.
pub fn accessible_label(action: &str, availability: Availability) -> String {
    // У недоступного контрола имя объясняет причину, у доступного — только действие.
    match availability.reason() {
        // Причина есть: она дописывается к действию.
        Some(reason) => format!("{action}. {reason}"),
        // Доступному контролу объяснять нечего.
        None => action.to_owned(),
    }
}

/// Цвета одного семейства контролов: чем заливать и чем писать в каждом состоянии.
///
/// Поля закрыты, потому что семейства создаются именованными конструкторами,
/// а виджет запрашивает готовый цвет под своё состояние.
#[derive(Debug, Clone, Copy)]
pub struct ControlStyle {
    // Заливка в покое.
    fill_rest: Color32,
    // Заливка под курсором.
    fill_hovered: Color32,
    // Заливка при нажатии.
    fill_pressed: Color32,
    // Заливка выбранного контрола.
    fill_selected: Color32,
    // Заливка недоступного контрола: обычно серая или прозрачная.
    fill_disabled: Color32,
    // Цвет текста и значка в покое.
    text_rest: Color32,
    // Цвет текста и значка под курсором и при нажатии.
    text_hovered: Color32,
    // Цвет текста и значка выбранного контрола.
    text_selected: Color32,
    // Цвет текста и значка недоступного контрола.
    text_disabled: Color32,
}

impl ControlStyle {
    /// Значковая кнопка без заливки: подсветка появляется только под курсором и при нажатии.
    pub fn ghost(theme: &AppTheme) -> Self {
        Self {
            // В покое значок стоит прямо на панели.
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: theme.surface_hover,
            // Нажатие темнее подсветки: палец «вдавливает» кнопку.
            fill_pressed: theme.surface_raised,
            // Включённая кнопка (например Layout) держит заливку карточки.
            fill_selected: theme.card_bg,
            // Недоступная кнопка не подсвечивается: заливки нет.
            fill_disabled: Color32::TRANSPARENT,
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.text_primary,
            // Недоступная кнопка тускнеет одинаково во всех семействах.
            text_disabled: theme.text_disabled,
        }
    }

    /// Вторичная кнопка с заливкой и рамкой (Share, Shortcuts).
    pub fn raised(theme: &AppTheme) -> Self {
        Self {
            fill_rest: theme.surface_raised,
            fill_hovered: theme.surface_hover,
            fill_pressed: theme.surface_pressed,
            fill_selected: theme.surface_selected,
            // Недоступная вторичная кнопка держит форму, но теряет подсветку.
            fill_disabled: theme.surface_raised,
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.text_primary,
            text_disabled: theme.text_disabled,
        }
    }

    /// Акцентная кнопка (Export, Import): заливка акцентом, текст на нём тёмный.
    pub fn accent(theme: &AppTheme) -> Self {
        Self {
            fill_rest: theme.accent,
            fill_hovered: theme.accent_hover,
            fill_pressed: theme.accent_pressed,
            fill_selected: theme.accent_pressed,
            // Выключенный акцент теряет цвет: зовущая кнопка не должна звать, пока не работает.
            fill_disabled: theme.surface_raised,
            text_rest: theme.on_accent,
            text_hovered: theme.on_accent,
            text_selected: theme.on_accent,
            text_disabled: theme.text_disabled,
        }
    }

    /// Вкладка одной подписью: заливки нет, меняется только цвет текста.
    pub fn tab_text(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: Color32::TRANSPARENT,
            fill_pressed: Color32::TRANSPARENT,
            fill_selected: Color32::TRANSPARENT,
            fill_disabled: Color32::TRANSPARENT,
            text_rest: theme.text_secondary,
            // Под курсором подпись читается ярче.
            text_hovered: theme.text_primary,
            text_selected: theme.accent_teal,
            text_disabled: theme.text_disabled,
        }
    }

    /// Вкладка-плашка: выбранная получает заливку, под курсором мягкую подсветку.
    pub fn tab_pill(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: theme.surface_subtle_hover,
            // Нажатие показывает, чем вкладка станет после клика.
            fill_pressed: theme.surface_selected,
            fill_selected: theme.surface_selected,
            // Недоступная вкладка не выглядит ни выбранной, ни нажатой.
            fill_disabled: Color32::TRANSPARENT,
            text_rest: theme.text_secondary,
            text_hovered: theme.text_secondary,
            text_selected: theme.text_primary,
            text_disabled: theme.text_disabled,
        }
    }

    /// Кнопка инструмента таймлайна: активный инструмент подсвечен тёмно-бирюзовым.
    pub fn tool(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: theme.card_bg,
            fill_pressed: theme.tool_active_bg,
            fill_selected: theme.tool_active_bg,
            // Недоступная кнопка инструмента не показывает ни подсветки, ни активности.
            fill_disabled: Color32::TRANSPARENT,
            text_rest: theme.text_secondary,
            text_hovered: theme.text_secondary,
            text_selected: theme.accent_teal,
            text_disabled: theme.text_disabled,
        }
    }

    /// Строка списка: выбранная залита карточкой, под курсором мягко подсвечена.
    pub fn row(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: theme.window_bg,
            fill_pressed: theme.surface_selected,
            fill_selected: theme.card_bg,
            fill_disabled: Color32::TRANSPARENT,
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.accent_teal,
            text_disabled: theme.text_disabled,
        }
    }

    /// Ромб ключевого кадра: серый в покое, бирюзовый под курсором и при выборе.
    pub fn accent_hint(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: Color32::TRANSPARENT,
            fill_pressed: Color32::TRANSPARENT,
            fill_selected: Color32::TRANSPARENT,
            fill_disabled: Color32::TRANSPARENT,
            text_rest: theme.text_secondary,
            text_hovered: theme.accent_teal,
            text_selected: theme.accent_teal,
            text_disabled: theme.text_disabled,
        }
    }

    /// Тумблер: включённый залит акцентом, выключенный серой дорожкой.
    pub fn switch(theme: &AppTheme) -> Self {
        Self {
            fill_rest: theme.switch_off,
            fill_hovered: theme.switch_off,
            fill_pressed: theme.switch_off,
            fill_selected: theme.accent,
            // Недоступный тумблер выглядит выключенным: включённость читалась бы как обещание.
            fill_disabled: theme.switch_off,
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.text_primary,
            text_disabled: theme.text_disabled,
        }
    }

    /// Заливка под текущее состояние: недоступность старше всего, дальше отметка, потом мышь.
    pub fn fill(self, state: ControlState) -> Color32 {
        // Выключенный контрол не подсвечивается: он показывает только своё выключенное состояние.
        if !state.availability().is_enabled() {
            // Недоступность сильнее и отметки модели, и мыши.
            return self.fill_disabled;
        }
        if state.is_selected() {
            // Выбранный контрол выглядит одинаково независимо от мыши.
            self.fill_selected
        } else {
            // Дальше решает только фаза взаимодействия.
            match state.phase() {
                InteractionPhase::Idle => self.fill_rest,
                InteractionPhase::Hovered => self.fill_hovered,
                InteractionPhase::Pressed | InteractionPhase::Dragged => self.fill_pressed,
            }
        }
    }

    /// Цвет текста и значка под текущее состояние.
    pub fn text(self, state: ControlState) -> Color32 {
        if !state.availability().is_enabled() {
            // Выключенный контрол пишет тускло: подпись видна, но не зовёт.
            self.text_disabled
        } else if state.is_selected() {
            // Выбранная подпись не зависит от курсора.
            self.text_selected
        } else if state.is_engaged() {
            // Курсор и нажатие подсвечивают подпись одинаково.
            self.text_hovered
        } else {
            self.text_rest
        }
    }
}

/// Обводка выделения для плашек и карточек: у выбранной бирюзовая, у остальных прозрачная.
///
/// Толщину задаёт вызывающий виджет: рамка клипа и рамка миниатюры лежат по своим краям.
pub fn selection_stroke(theme: &AppTheme, state: ControlState, width: f32) -> Stroke {
    // Прозрачная обводка вместо ветки с пропуском отрисовки: виджет рисует рамку всегда.
    let color = if state.is_selected() {
        theme.accent_teal
    } else {
        Color32::TRANSPARENT
    };
    Stroke::new(width, color)
}

/// Кольцо клавиатурного фокуса: у контрола с фокусом оно видно, у остальных прозрачное.
///
/// Отдельная обводка, а не цвет заливки: фокус не должен спорить с выбором и нажатием,
/// иначе по кадру нельзя понять, куда уйдёт ввод с клавиатуры.
pub fn focus_stroke(theme: &AppTheme, state: ControlState, width: f32) -> Stroke {
    // Кольцо получает только работающий контрол: недоступный фокус не удерживает.
    let focused = state.is_focused() && state.availability().is_enabled();
    // Прозрачная обводка вместо пропуска отрисовки: виджет рисует кольцо всегда.
    let color = if focused {
        theme.focus_ring
    } else {
        Color32::TRANSPARENT
    };
    Stroke::new(width, color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput};

    // Состояние контрола без отклика egui: доступное и без клавиатурного фокуса.
    fn plain_state(phase: InteractionPhase, selection: Selection) -> ControlState {
        // Так контролы видны в кадре, где мышь и клавиатура не участвуют.
        ControlState::from_marks(phase, selection, Availability::enabled(), Focus::Unfocused)
    }

    // Прогоняем контрол через заданные кадры и снимаем состояние последнего кадра.
    // Ввод задаётся по кадрам: нажатие мыши повторяют, а Tab нажимают один раз.
    // Возвращаем состояние и признак нажатия: клик панель читает отдельно от цвета.
    fn run_control_frames(
        availability: Availability,
        selection: Selection,
        frames: Vec<Vec<Event>>,
    ) -> (ControlState, bool) {
        let context = Context::default();
        // Снимаем состояние и нажатие последнего кадра.
        let mut observed = (plain_state(InteractionPhase::Idle, selection), false);
        for events in frames {
            let input = RawInput {
                events,
                ..RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                // Контрол лежит в левом верхнем углу экрана под курсором из событий.
                let response =
                    allocate_control(ui, Vec2::splat(40.0), Sense::click(), availability);
                observed = (
                    ControlState::of(&response, selection, availability),
                    response.clicked(),
                );
            });
            // Текстуры в тесте не рисуются, но egui требует их подтверждения до выхода из кадра.
            output.textures_delta.clear();
        }
        observed
    }

    // Прогоняем два кадра с одним и тем же вводом: состояние указателя при этом не меняется.
    fn control_state_with(
        availability: Availability,
        selection: Selection,
        events: Vec<Event>,
    ) -> (ControlState, bool) {
        // Один и тот же ввод приходит в оба кадра.
        run_control_frames(availability, selection, vec![events.clone(), events])
    }

    // Прогоняем пустой кадр и кадр с нажатием Tab.
    // Первый кадр нужен egui, чтобы запомнить контрол, второй переводит на него фокус.
    fn control_state_after_tab(
        availability: Availability,
        selection: Selection,
    ) -> (ControlState, bool) {
        // Tab нажимается один раз: повторное нажатие уже уводит фокус дальше.
        run_control_frames(availability, selection, vec![Vec::new(), tab_press()])
    }

    // Прогоняем кадры без ввода и снимаем фазу работающего контрола.
    fn phase_with_events(events: Vec<Event>) -> InteractionPhase {
        // Доступность и отметка по умолчанию: фаза проверяется на обычном контроле.
        control_state_with(Availability::enabled(), Selection::Normal, events)
            .0
            .phase()
    }

    // Собираем нажатие Tab: так egui переводит клавиатурный фокус на следующий контрол.
    fn tab_press() -> Vec<Event> {
        vec![Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]
    }

    // Собираем нажатие левой кнопки мыши в точке.
    fn press_at(at: Pos2) -> Vec<Event> {
        vec![
            // Курсор встаёт в точку нажатия.
            Event::PointerMoved(at),
            // Левая кнопка нажимается и остаётся зажатой.
            Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::default(),
            },
        ]
    }

    #[test]
    // Проверяем, что наведение курсора действительно даёт фазу Hovered.
    fn pointer_over_control_reports_hovered() {
        // Ставим курсор внутрь будущего прямоугольника контрола.
        let phase = phase_with_events(vec![Event::PointerMoved(Pos2::new(20.0, 20.0))]);
        // Утверждаем, что фаза пришла из ввода, а не осталась покоем.
        assert_eq!(phase, InteractionPhase::Hovered);
    }

    #[test]
    // Проверяем, что зажатая кнопка мыши даёт фазу Pressed, а не Hovered.
    fn held_pointer_reports_pressed() {
        // Наводим курсор и сразу зажимаем левую кнопку на том же месте.
        let phase = phase_with_events(press_at(Pos2::new(20.0, 20.0)));
        // Утверждаем, что нажатие старше простого наведения.
        assert_eq!(phase, InteractionPhase::Pressed);
    }

    #[test]
    // Проверяем, что фаза покоя остаётся покоем без ввода.
    fn control_without_pointer_stays_idle() {
        // Кадры идут без событий мыши.
        let phase = phase_with_events(Vec::new());
        // Утверждаем, что контрол не подсвечивается сам по себе.
        assert_eq!(phase, InteractionPhase::Idle);
    }

    #[test]
    // Проверяем, что недоступный контрол не принимает ни мышь, ни клавиатурный фокус.
    fn unavailable_control_ignores_pointer_and_focus() {
        // Наводим курсор и зажимаем кнопку прямо на недоступном контроле.
        let (state, clicked) = control_state_with(
            Availability::disabled("Nothing to undo"),
            Selection::Normal,
            press_at(Pos2::new(20.0, 20.0)),
        );
        // Ни одна фаза мыши не наступает: egui не завёл взаимодействие для выключенного контрола.
        assert_eq!(state.phase(), InteractionPhase::Idle);
        // Нажатие не доходит до контрола.
        assert!(!clicked);
        // Выключенный контрол не удерживает клавиатурный фокус.
        assert!(!state.is_focused());
    }

    #[test]
    // Проверяем, что Tab ставит фокус на доступный контрол и не ставит его на недоступный.
    fn keyboard_focus_skips_unavailable_control() {
        // Доступный контрол получает фокус с клавиатуры.
        let (reachable, _) = control_state_after_tab(Availability::enabled(), Selection::Normal);
        // Утверждаем, что Tab действительно доходит до контрола.
        assert!(
            reachable.is_focused(),
            "доступный контрол не получил фокус с клавиатуры"
        );
        // Недоступного контрола нет в порядке обхода: фокус к нему не приходит.
        let (skipped, _) = control_state_after_tab(
            Availability::disabled("History is empty"),
            Selection::Normal,
        );
        // Утверждаем, что выключенный контрол не получает клавиатурный ввод.
        assert!(
            !skipped.is_focused(),
            "недоступный контрол получил фокус с клавиатуры"
        );
    }

    #[test]
    // Проверяем приоритеты: выбор модели старше нажатия, нажатие старше наведения.
    fn selection_and_press_outrank_hover() {
        // Берём семейство вкладок-плашек как показательное.
        let theme = AppTheme::default();
        let style = ControlStyle::tab_pill(&theme);
        // Собираем три состояния одного контрола.
        let hovered = plain_state(InteractionPhase::Hovered, Selection::Normal);
        let pressed = plain_state(InteractionPhase::Pressed, Selection::Normal);
        let selected = plain_state(InteractionPhase::Pressed, Selection::Selected);
        // Утверждаем, что нажатая плашка получает цвет выбора, а не подсветки.
        assert_eq!(style.fill(selected), theme.surface_selected);
        // Утверждаем, что нажатие отличается от простого наведения.
        assert_ne!(style.fill(pressed), style.fill(hovered));
        // Утверждаем, что выбранная подпись светлее обычной.
        assert_eq!(style.text(selected), theme.text_primary);
        assert_eq!(style.text(hovered), theme.text_secondary);
    }

    #[test]
    // Проверяем, что недоступность сильнее выбора и мыши: контрол молчит в любом сочетании.
    fn unavailable_state_outranks_selection_and_pointer() {
        // Берём семейство кнопок инструмента как показательное.
        let theme = AppTheme::default();
        let style = ControlStyle::tool(&theme);
        // Недоступный, но выбранный и нажатый контрол: так выглядит запрещённый инструмент.
        let state = ControlState::from_marks(
            InteractionPhase::Pressed,
            Selection::Selected,
            Availability::disabled("Finish the gesture first"),
            Focus::Unfocused,
        );
        // Утверждаем, что заливка и текст взяты из выключенного состояния.
        assert_eq!(style.fill(state), style.fill_disabled);
        assert_eq!(style.text(state), theme.text_disabled);
    }

    #[test]
    // Проверяем, что кольцо фокуса видно ровно у работающего контрола с клавиатурным фокусом.
    fn focus_ring_marks_keyboard_focus_only() {
        // Берём тему: сравнивать будем три состояния одного контрола.
        let theme = AppTheme::default();
        // Обычный контрол без фокуса.
        let idle = plain_state(InteractionPhase::Idle, Selection::Normal);
        // Тот же контрол с клавиатурным фокусом.
        let focused = ControlState::from_marks(
            InteractionPhase::Idle,
            Selection::Normal,
            Availability::enabled(),
            Focus::Focused,
        );
        // Недоступный контрол с фокусом: кольца быть не должно, фокус туда не доходит.
        let disabled = ControlState::from_marks(
            InteractionPhase::Idle,
            Selection::Normal,
            Availability::disabled("History is empty"),
            Focus::Focused,
        );
        // Утверждаем, что без фокуса кольцо прозрачное.
        assert_eq!(focus_stroke(&theme, idle, 1.0).color, Color32::TRANSPARENT);
        // Утверждаем, что с фокусом кольцо берёт цвет темы.
        assert_eq!(focus_stroke(&theme, focused, 1.0).color, theme.focus_ring);
        // Утверждаем, что недоступный контрол кольца не получает.
        assert_eq!(
            focus_stroke(&theme, disabled, 1.0).color,
            Color32::TRANSPARENT
        );
    }

    #[test]
    // Проверяем, что акцентная кнопка пишет тёмным текстом по своей заливке.
    fn accent_button_keeps_readable_text() {
        // Берём тему и акцентное семейство.
        let theme = AppTheme::default();
        let style = ControlStyle::accent(&theme);
        let idle = plain_state(InteractionPhase::Idle, Selection::Normal);
        // Утверждаем, что в покое заливка равна акценту темы.
        assert_eq!(style.fill(idle), theme.accent);
        // Утверждаем, что текст контрастен заливке.
        assert_eq!(style.text(idle), theme.on_accent);
    }

    #[test]
    // Проверяем, что рамка выделения видна только у выбранной плашки.
    fn selection_border_is_hidden_for_normal_control() {
        // Берём тему и два состояния плашки.
        let theme = AppTheme::default();
        let normal = plain_state(InteractionPhase::Idle, Selection::Normal);
        let selected = plain_state(InteractionPhase::Idle, Selection::Selected);
        // Утверждаем, что невыбранная плашка обводится прозрачным.
        assert_eq!(
            selection_stroke(&theme, normal, 2.0).color,
            Color32::TRANSPARENT
        );
        // Утверждаем, что выбранная плашка обводится бирюзовым темы.
        assert_eq!(
            selection_stroke(&theme, selected, 2.0).color,
            theme.accent_teal
        );
    }
}
