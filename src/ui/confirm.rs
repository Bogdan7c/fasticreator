//! Подтверждение потери несохранённых правок.
//!
//! Вопрос задаётся модальным окном: оно затемняет рабочую область и забирает ввод,
//! поэтому под ним нельзя случайно продолжить монтаж. Кнопки нарисованы в стиле окна,
//! а надписи приходят из `notices`: панель не сочиняет текст по месту.

// Импортируем геометрию окна и модальный слой egui.
use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Modal, Response, Sense, Stroke, Ui,
    Vec2, pos2,
};

// Импортируем конфиг темы и размеров.
use crate::config::AppConfig;
// Импортируем надписи, которые видит пользователь.
use crate::ui::notices;

// Ответ пользователя на вопрос о несохранённых изменениях.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedAnswer {
    // Записать документ, затем выполнить действие.
    Save,
    // Выполнить действие, потеряв правки.
    Discard,
    // Отказаться от действия.
    Cancel,
}

// Ширина вопроса: длинная фраза переносится по строкам.
const DIALOG_WIDTH: f32 = 380.0;
// Высота кнопки подтверждения.
const BUTTON_HEIGHT: f32 = 28.0;
// Минимальная ширина кнопки: короткие подписи не выглядят обрезанными.
const BUTTON_MIN_WIDTH: f32 = 84.0;
// Отступ текста внутри кнопки по горизонтали.
const BUTTON_TEXT_INSET: f32 = 14.0;
// Скругление кнопок подтверждения.
const BUTTON_CORNER_RADIUS: u8 = 4;

// Показываем вопрос о несохранённых изменениях.
// Возвращаем ответ пользователя, если он его дал в этом кадре.
pub fn show(
    // Место отрисовки: панели кадра уже нарисованы под модальным окном.
    ui: &mut Ui,
    // Конфиг темы.
    config: &AppConfig,
    // Заголовок вопроса.
    title: &str,
    // Пояснение: что именно произойдёт.
    question: &str,
) -> Option<UnsavedAnswer> {
    // Ответ пользователя забирает вызывающий код.
    let mut answer: Option<UnsavedAnswer> = None;
    // Модальное окно затемняет рабочую область и забирает ввод.
    let modal = Modal::new(Id::new("unsaved_changes"))
        // Затемнение под окном: видно, что работа приостановлена.
        .backdrop_color(Color32::from_black_alpha(140))
        // Оформление окна берём из темы проекта.
        .frame(dialog_frame(config))
        .show(ui.ctx(), |ui| {
            // Ширина вопроса задана явно: перенос строк считается по ней.
            ui.set_min_width(DIALOG_WIDTH);
            // Заголовок вопроса.
            ui.colored_label(config.theme.text_primary, egui_title_text(title));
            // Небольшой отступ перед пояснением.
            ui.add_space(6.0);
            // Пояснение по действию пользователя.
            ui.colored_label(config.theme.text_secondary, question);
            // Отступ перед кнопками.
            ui.add_space(14.0);
            // Кнопки стоят справа: главное действие ближе к правому краю.
            ui.with_layout(
                eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                |row| {
                    // Расстояние между кнопками.
                    row.spacing_mut().item_spacing.x = 8.0;
                    // Сохранение: главное действие подтверждения.
                    if dialog_button(row, notices::UNSAVED_SAVE, true, config).clicked() {
                        // Запоминаем ответ.
                        answer = Some(UnsavedAnswer::Save);
                    }
                    // Отказ от действия.
                    if dialog_button(row, notices::UNSAVED_CANCEL, false, config).clicked() {
                        // Запоминаем ответ.
                        answer = Some(UnsavedAnswer::Cancel);
                    }
                    // Потеря правок: действие выполняется без записи.
                    if dialog_button(row, notices::UNSAVED_DISCARD, false, config).clicked() {
                        // Запоминаем ответ.
                        answer = Some(UnsavedAnswer::Discard);
                    }
                },
            );
        });
    // Верхний modal сам потребляет Escape; он означает тот же безопасный отказ, что Cancel.
    if modal.should_close() && answer.is_none() {
        answer = Some(UnsavedAnswer::Cancel);
    }
    // Отдаём ответ наружу: решение принимает приложение, а не окно.
    answer
}

// Собираем заголовок вопроса в виде текста нужного размера.
fn egui_title_text(title: &str) -> eframe::egui::RichText {
    // Заголовок чуть крупнее обычной подписи.
    eframe::egui::RichText::new(title).size(14.0)
}

// Собираем рамку модального окна.
fn dialog_frame(config: &AppConfig) -> Frame {
    // Фон, рамка, скругление и внутренние отступы окна.
    Frame::new()
        // Фон окна светлее рабочей области.
        .fill(config.theme.panel_bg)
        // Рамка отделяет окно от затемнённой рабочей области.
        .stroke(Stroke::new(1.0, config.theme.border_control))
        // Скругление окна.
        .corner_radius(CornerRadius::same(8))
        // Внутренние отступы содержимого.
        .inner_margin(Margin::same(16))
}

// Рисуем кнопку подтверждения и сообщаем о нажатии.
fn dialog_button(
    // Место отрисовки кнопки.
    ui: &mut Ui,
    // Подпись кнопки.
    label: &str,
    // Главное ли это действие: главное действие рисуется акцентом.
    primary: bool,
    // Конфиг темы.
    config: &AppConfig,
) -> Response {
    // Измеряем ширину подписи, чтобы кнопка её вмещала.
    let text_width = ui
        .painter()
        .layout_no_wrap(
            // Подпись кнопки.
            label.to_string(),
            // Размер текста кнопки.
            FontId::proportional(12.5),
            // Цвет здесь не важен: измеряется только ширина.
            config.theme.text_primary,
        )
        .size()
        .x;
    // Ширина кнопки зависит от подписи, но не меньше минимальной.
    let width = (text_width + BUTTON_TEXT_INSET * 2.0).max(BUTTON_MIN_WIDTH);
    // Отводим место под кнопку.
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, BUTTON_HEIGHT), Sense::click());
    // Цвет заливки зависит от нажатия и от роли кнопки.
    let fill = if primary {
        // Главное действие: акцент светлеет под курсором и темнеет при нажатии.
        if response.is_pointer_button_down_on() {
            // Нажатая акцентная кнопка темнее.
            config.theme.accent_pressed
        } else if response.hovered() {
            // Акцент под курсором светлее.
            config.theme.accent_hover
        } else {
            // Спокойный акцент в покое.
            config.theme.accent
        }
    } else if response.is_pointer_button_down_on() {
        // Нажатая вторичная кнопка темнее покоя.
        config.theme.surface_pressed
    } else if response.hovered() {
        // Вторичная кнопка под курсором.
        config.theme.surface_hover
    } else {
        // Вторичная кнопка в покое.
        config.theme.surface_raised
    };
    // Заливаем кнопку.
    ui.painter().rect_filled(rect, BUTTON_CORNER_RADIUS, fill);
    // Цвет подписи: по акценту пишем тёмным, по серой заливке — светлым.
    let text_color = if primary {
        // Текст поверх акцента.
        config.theme.on_accent
    } else {
        // Текст поверх серой заливки.
        config.theme.text_primary
    };
    // Подпись по центру кнопки.
    ui.painter().text(
        // Центр кнопки.
        pos2(rect.center().x, rect.center().y),
        // Текст центрируется по обеим осям.
        Align2::CENTER_CENTER,
        // Подпись кнопки.
        label,
        // Размер текста кнопки.
        FontId::proportional(12.5),
        // Цвет подписи.
        text_color,
    );
    // Отдаём отклик кнопки.
    response
}

// Тесты подтверждения: окно рисует вопрос и кнопки, а без ввода ответа не даёт.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем контекст egui: кадр рисуется без окна.
    use eframe::egui::{Context, Pos2, RawInput, Rect, Shape};

    // Собираем все подписи кадра: тест проверяет, что вопрос и кнопки нарисованы.
    fn collect_texts(
        // Фигура кадра.
        shape: &Shape,
        // Найденные подписи.
        out: &mut Vec<String>,
    ) {
        // Разбираем фигуру по видам, которые могут нести текст.
        match shape {
            // Подпись кладём в список.
            Shape::Text(text) => out.push(text.galley.text().to_string()),
            // Вложенные фигуры разбираются рекурсивно.
            Shape::Vec(shapes) => {
                // Обходим вложенные фигуры в порядке отрисовки.
                for nested in shapes {
                    collect_texts(nested, out);
                }
            }
            // Остальные фигуры текст не несут.
            _ => {}
        }
    }

    // Рисуем один кадр подтверждения и возвращаем нарисованные подписи.
    // Области egui первый кадр только измеряют, поэтому подписи появляются со второго кадра.
    fn draw_dialog(context: &Context) -> Vec<String> {
        // Готовим ввод кадра: экран как у настоящего окна.
        let input = RawInput {
            // Экран начинается в нуле и совпадает по размеру со стартовым окном.
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360.0, 780.0))),
            // Остальной ввод пуст: подтверждение рисуется без взаимодействия.
            ..RawInput::default()
        };
        // Рисуем кадр: первый кадр только измеряет размер окна вопроса.
        let mut first = context.run_ui(input.clone(), |ui| {
            // Ответ без ввода не приходит.
            assert!(show(ui, &AppConfig::default(), "Save changes?", "Question?").is_none());
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        first.textures_delta.clear();
        // Второй кадр рисует подтверждение уже с известным размером.
        let mut second = context.run_ui(input, |ui| {
            // Ответ без ввода не приходит.
            assert!(show(ui, &AppConfig::default(), "Save changes?", "Question?").is_none());
        });
        // Освобождаем то, что собрал кадр.
        second.textures_delta.clear();
        // Собираем подписи второго кадра.
        let mut texts = Vec::new();
        // Обходим фигуры кадра.
        for clipped in &second.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        // Отдаём подписи кадра.
        texts
    }

    // Проверяем, что подтверждение рисует вопрос и три кнопки.
    #[test]
    fn dialog_draws_question_and_buttons() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Рисуем подтверждение и забираем подписи.
        let texts = draw_dialog(&context);
        // Заголовок вопроса нарисован.
        assert!(
            texts.contains(&"Save changes?".to_string()),
            "тексты: {texts:?}"
        );
        // Пояснение нарисовано.
        assert!(
            texts.contains(&"Question?".to_string()),
            "тексты: {texts:?}"
        );
        // Кнопка сохранения нарисована.
        assert!(texts.contains(&"Save".to_string()), "тексты: {texts:?}");
        // Кнопка отказа от правок нарисована.
        assert!(
            texts.contains(&"Don't Save".to_string()),
            "тексты: {texts:?}"
        );
        // Кнопка отмены нарисована.
        assert!(texts.contains(&"Cancel".to_string()), "тексты: {texts:?}");
    }
}
