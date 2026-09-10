//! Типизированные состояния контролов: фаза взаимодействия и цвета из темы.
//!
//! Здесь только слой представления: фаза нигде не хранится, её каждый кадр даёт egui из ввода,
//! а модуль превращает её в конкретные цвета. Значения контролов (ползунки, активный инструмент,
//! выделение клипа) принадлежат своим владельцам в `state` и `model` — этот модуль их не касается.
//!
//! Семейства контролов описаны конструкторами [`ControlStyle`]: панель выбирает семейство,
//! а цвет конкретного состояния подставляет [`ControlStyle::fill`] и [`ControlStyle::text`].

use eframe::egui::{Color32, Response, Stroke};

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

/// Доступность контрола: может ли пользователь воспользоваться им прямо сейчас.
///
/// Это признак состояния, а не оформление: панель рисует недоступный контрол приглушённым
/// и не выполняет его действие. Полный набор признаков контрола (видимый клавиатурный фокус,
/// доступность с клавиатуры и объяснение причины недоступности) появится на шаге 07.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// Контрол работает: ввод доходит до него.
    Enabled,
    /// Контрол выключен: он виден, но действие по нему не выполняется.
    Disabled,
}

impl Availability {
    /// Перевести флаг владельца состояния в доступность контрола.
    pub fn of(available: bool) -> Self {
        // Один и тот же вопрос «можно ли сейчас» встречается у кнопок истории и будущих полей.
        if available {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }

    /// Может ли контрол выполнять действие.
    pub fn is_enabled(self) -> bool {
        // Панель спрашивает это, чтобы отличить работающий контрол от погашенного.
        self == Self::Enabled
    }
}

/// Состояние контрола: что делает мышь плюс что говорит модель.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlState {
    // Фаза берётся из отклика egui, а не хранится между кадрами.
    phase: InteractionPhase,
    // Отметка модели: выбранная вкладка, активный инструмент, включённый тумблер.
    selection: Selection,
}

impl ControlState {
    /// Состояние по отклику egui для контрола, которого нет в модели.
    pub fn from_response(response: &Response) -> Self {
        // Обычный контрол без отметки модели.
        Self::new(InteractionPhase::from_response(response), Selection::Normal)
    }

    /// Состояние из явных фазы и отметки: нужно виджетам и тестам без отклика egui.
    pub fn new(phase: InteractionPhase, selection: Selection) -> Self {
        // Собираем оба измерения состояния в одну структуру.
        Self { phase, selection }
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
    // Цвет текста и значка в покое.
    text_rest: Color32,
    // Цвет текста и значка под курсором и при нажатии.
    text_hovered: Color32,
    // Цвет текста и значка выбранного контрола.
    text_selected: Color32,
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
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.text_primary,
        }
    }

    /// Вторичная кнопка с заливкой и рамкой (Share, Shortcuts).
    pub fn raised(theme: &AppTheme) -> Self {
        Self {
            fill_rest: theme.surface_raised,
            fill_hovered: theme.surface_hover,
            fill_pressed: theme.surface_pressed,
            fill_selected: theme.surface_selected,
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.text_primary,
        }
    }

    /// Акцентная кнопка (Export, Import): заливка акцентом, текст на нём тёмный.
    pub fn accent(theme: &AppTheme) -> Self {
        Self {
            fill_rest: theme.accent,
            fill_hovered: theme.accent_hover,
            fill_pressed: theme.accent_pressed,
            fill_selected: theme.accent_pressed,
            text_rest: theme.on_accent,
            text_hovered: theme.on_accent,
            text_selected: theme.on_accent,
        }
    }

    /// Вкладка одной подписью: заливки нет, меняется только цвет текста.
    pub fn tab_text(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: Color32::TRANSPARENT,
            fill_pressed: Color32::TRANSPARENT,
            fill_selected: Color32::TRANSPARENT,
            text_rest: theme.text_secondary,
            // Под курсором подпись читается ярче.
            text_hovered: theme.text_primary,
            text_selected: theme.accent_teal,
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
            text_rest: theme.text_secondary,
            text_hovered: theme.text_secondary,
            text_selected: theme.text_primary,
        }
    }

    /// Кнопка инструмента таймлайна: активный инструмент подсвечен тёмно-бирюзовым.
    pub fn tool(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: theme.card_bg,
            fill_pressed: theme.tool_active_bg,
            fill_selected: theme.tool_active_bg,
            text_rest: theme.text_secondary,
            text_hovered: theme.text_secondary,
            text_selected: theme.accent_teal,
        }
    }

    /// Строка списка: выбранная залита карточкой, под курсором мягко подсвечена.
    pub fn row(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: theme.window_bg,
            fill_pressed: theme.surface_selected,
            fill_selected: theme.card_bg,
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.accent_teal,
        }
    }

    /// Ромб ключевого кадра: серый в покое, бирюзовый под курсором и при выборе.
    pub fn accent_hint(theme: &AppTheme) -> Self {
        Self {
            fill_rest: Color32::TRANSPARENT,
            fill_hovered: Color32::TRANSPARENT,
            fill_pressed: Color32::TRANSPARENT,
            fill_selected: Color32::TRANSPARENT,
            text_rest: theme.text_secondary,
            text_hovered: theme.accent_teal,
            text_selected: theme.accent_teal,
        }
    }

    /// Тумблер: включённый залит акцентом, выключенный серой дорожкой.
    pub fn switch(theme: &AppTheme) -> Self {
        Self {
            fill_rest: theme.switch_off,
            fill_hovered: theme.switch_off,
            fill_pressed: theme.switch_off,
            fill_selected: theme.accent,
            text_rest: theme.text_primary,
            text_hovered: theme.text_primary,
            text_selected: theme.text_primary,
        }
    }

    /// Заливка под текущее состояние: отметка модели старше мыши, нажатие старше курсора.
    pub fn fill(self, state: ControlState) -> Color32 {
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
        if state.is_selected() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Sense, Vec2};

    // Прогоняем два кадра с одним и тем же вводом и снимаем фазу реального отклика egui.
    fn phase_with_events(events: Vec<Event>) -> InteractionPhase {
        let context = Context::default();
        let mut observed = InteractionPhase::Idle;
        for _ in 0..2 {
            // Ввод повторяем каждый кадр: состояние указателя при этом не меняется.
            let input = RawInput {
                events: events.clone(),
                ..RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                // Контрол лежит в левом верхнем углу экрана под курсором из событий.
                let (_, response) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                observed = InteractionPhase::from_response(&response);
            });
            // Текстуры в тесте не рисуются, но egui требует их подтверждения до выхода из кадра.
            output.textures_delta.clear();
        }
        observed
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
        let phase = phase_with_events(vec![
            Event::PointerMoved(Pos2::new(20.0, 20.0)),
            Event::PointerButton {
                pos: Pos2::new(20.0, 20.0),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::default(),
            },
        ]);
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
    // Проверяем приоритеты: выбор модели старше нажатия, нажатие старше наведения.
    fn selection_and_press_outrank_hover() {
        // Берём семейство вкладок-плашек как показательное.
        let theme = AppTheme::default();
        let style = ControlStyle::tab_pill(&theme);
        // Собираем три состояния одного контрола.
        let hovered = ControlState::new(InteractionPhase::Hovered, Selection::Normal);
        let pressed = ControlState::new(InteractionPhase::Pressed, Selection::Normal);
        let selected = ControlState::new(InteractionPhase::Pressed, Selection::Selected);
        // Утверждаем, что нажатая плашка получает цвет выбора, а не подсветки.
        assert_eq!(style.fill(selected), theme.surface_selected);
        // Утверждаем, что нажатие отличается от простого наведения.
        assert_ne!(style.fill(pressed), style.fill(hovered));
        // Утверждаем, что выбранная подпись светлее обычной.
        assert_eq!(style.text(selected), theme.text_primary);
        assert_eq!(style.text(hovered), theme.text_secondary);
    }

    #[test]
    // Проверяем, что акцентная кнопка пишет тёмным текстом по своей заливке.
    fn accent_button_keeps_readable_text() {
        // Берём тему и акцентное семейство.
        let theme = AppTheme::default();
        let style = ControlStyle::accent(&theme);
        let idle = ControlState::new(InteractionPhase::Idle, Selection::Normal);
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
        let normal = ControlState::new(InteractionPhase::Idle, Selection::Normal);
        let selected = ControlState::new(InteractionPhase::Idle, Selection::Selected);
        // Утверждаем, что невыбранная плашка обводится прозрачным.
        assert_eq!(selection_stroke(&theme, normal, 2.0).color, Color32::TRANSPARENT);
        // Утверждаем, что выбранная плашка обводится бирюзовым темы.
        assert_eq!(selection_stroke(&theme, selected, 2.0).color, theme.accent_teal);
    }
}
