//! Подтверждение потери: несохранённых правок или незаконченного экспорта.
//!
//! Вопрос задаётся модальным окном: оно затемняет рабочую область и забирает ввод,
//! поэтому под ним нельзя случайно продолжить монтаж. Кнопки нарисованы в стиле окна,
//! а надписи приходят из `notices`: панель не сочиняет текст по месту.

// Импортируем геометрию окна и модальный слой egui.
use crate::widgets::deed::{self, LeadsTo as _, Onward};
use egui::{Id, Ui};

// Импортируем конфиг темы и размеров.
use crate::config::AppConfig;
use crate::session::project::FileChoice;
use crate::theme::fonts;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::control::Availability;
use crate::widgets::dialog::dialog;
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

/// Что человеку показали, когда спрашивали о потере: версия того, что пропадёт. Поменялась она или сам текст вопроса —
/// кнопки становятся другими, и нажатие по прежним не засчитывается: egui сверяет щелчок с тем, что было нарисовано в
/// прошлом кадре.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AskedAbout(u64, u64);

impl AskedAbout {
    /// Вопрос не о том, что меняется само.
    pub const FIXED: Self = Self(0, 0);

    /// Ответ стоит на одной версии: пропадающего.
    pub const fn version(lost: u64) -> Self {
        Self(lost, 0)
    }

    /// Ответ стоит на двух: пропадающего и того, где оно уже есть.
    pub const fn versions(lost: u64, kept: u64) -> Self {
        Self(lost, kept)
    }
}

// Ширина вопроса: длинная фраза переносится по строкам.
const DIALOG_WIDTH: f32 = 380.0;

// Ответ на вопрос о закрытии окна во время экспорта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportCloseAnswer {
    // Окно остаётся открытым, экспорт идёт дальше.
    KeepExporting,
    // Экспорт пропадёт, окно закрывается.
    StopAndClose,
}

// Главная кнопка самая контрастная: это ответ, при котором ничего не теряется.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonRole {
    Main,
    Secondary,
}

impl ButtonRole {
    fn look(self) -> ButtonLook {
        match self {
            Self::Main => ButtonLook::Contrast,
            Self::Secondary => ButtonLook::Raised,
        }
    }
}

// Показываем вопрос о несохранённых изменениях.
// Возвращаем ответ пользователя, если он его дал в этом кадре.
pub fn show(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    question: &str,
    about: AskedAbout,
) -> Option<UnsavedAnswer> {
    ask(
        ui,
        config,
        Id::new("unsaved_changes"),
        (title, question, about),
        // Порядок справа налево.
        &[
            (notices::UNSAVED_SAVE, ButtonRole::Main, UnsavedAnswer::Save),
            (
                notices::UNSAVED_CANCEL,
                ButtonRole::Secondary,
                UnsavedAnswer::Cancel,
            ),
            (
                notices::UNSAVED_DISCARD,
                ButtonRole::Secondary,
                UnsavedAnswer::Discard,
            ),
        ],
        UnsavedAnswer::Cancel,
    )
}

// Показываем вопрос о закрытии окна во время экспорта.
pub fn show_export_close(ui: &mut Ui, config: &AppConfig) -> Option<ExportCloseAnswer> {
    ask(
        ui,
        config,
        Id::new("close_during_export"),
        (
            notices::EXPORT_CLOSE_TITLE,
            notices::EXPORT_CLOSE_QUESTION,
            AskedAbout::FIXED,
        ),
        &[
            (
                notices::EXPORT_CLOSE_KEEP,
                ButtonRole::Main,
                ExportCloseAnswer::KeepExporting,
            ),
            (
                notices::EXPORT_CLOSE_STOP,
                ButtonRole::Secondary,
                ExportCloseAnswer::StopAndClose,
            ),
        ],
        ExportCloseAnswer::KeepExporting,
    )
}

/// Ответ на вопрос о закрытии окна, пока список чужих программ не записан.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightsCloseAnswer {
    Stay,
    CloseAnyway,
}

impl Answers for RightsCloseAnswer {}

pub fn show_rights_close(ui: &mut Ui, config: &AppConfig) -> Option<RightsCloseAnswer> {
    ask(
        ui,
        config,
        Id::new("close_with_unsaved_rights"),
        (
            notices::RIGHTS_CLOSE_TITLE,
            notices::RIGHTS_CLOSE_QUESTION,
            AskedAbout::FIXED,
        ),
        &[
            (
                notices::RIGHTS_CLOSE_STAY,
                ButtonRole::Main,
                RightsCloseAnswer::Stay,
            ),
            (
                notices::RIGHTS_CLOSE_ANYWAY,
                ButtonRole::Secondary,
                RightsCloseAnswer::CloseAnyway,
            ),
        ],
        RightsCloseAnswer::Stay,
    )
}

/// Ответ на вопрос о закрытии окна, пока не кончилось заказанное.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorksCloseAnswer {
    KeepWorking,
    StopAndClose,
}

pub fn show_works_close(
    ui: &mut Ui,
    config: &AppConfig,
    question: &str,
) -> Option<WorksCloseAnswer> {
    let texts = (notices::WORKS_CLOSE_TITLE, question, AskedAbout::FIXED);
    ask(
        ui,
        config,
        Id::new("close_during_works"),
        texts,
        &[
            (
                notices::WORKS_CLOSE_KEEP,
                ButtonRole::Main,
                WorksCloseAnswer::KeepWorking,
            ),
            (
                notices::WORKS_CLOSE_STOP,
                ButtonRole::Secondary,
                WorksCloseAnswer::StopAndClose,
            ),
        ],
        WorksCloseAnswer::KeepWorking,
    )
}

/// Файл изменила другая программа. Главная кнопка — та, при которой не теряется ничья работа.
pub fn show_changed_outside(ui: &mut Ui, config: &AppConfig) -> Option<FileChoice> {
    let texts = (
        notices::CHANGED_OUTSIDE_TITLE,
        notices::CHANGED_OUTSIDE_QUESTION,
        AskedAbout::FIXED,
    );
    ask(
        ui,
        config,
        Id::new("file_changed_outside"),
        texts,
        &[
            (notices::SAVE_AS, ButtonRole::Main, FileChoice::SaveAs),
            (
                notices::UNSAVED_CANCEL,
                ButtonRole::Secondary,
                FileChoice::Later,
            ),
            (
                notices::REPLACE_FILE,
                ButtonRole::Secondary,
                FileChoice::Replace,
            ),
            (
                notices::OPEN_THAT_VERSION,
                ButtonRole::Secondary,
                FileChoice::OpenTheirs,
            ),
        ],
        FileChoice::Later,
    )
}

/// Проект открыт ещё где-то, и писать в его файл не нам.
pub fn show_open_elsewhere(ui: &mut Ui, config: &AppConfig) -> Option<FileChoice> {
    let texts = (
        notices::OPEN_ELSEWHERE_TITLE,
        notices::OPEN_ELSEWHERE_QUESTION,
        AskedAbout::FIXED,
    );
    ask_for_another_name(ui, config, Id::new("file_open_elsewhere"), texts)
}

/// Рядом с проектом лежит чужой замок, и прочесть его нам не дают.
pub fn show_lock_unreadable(ui: &mut Ui, config: &AppConfig) -> Option<FileChoice> {
    let texts = (
        notices::LOCK_UNREADABLE_TITLE,
        notices::LOCK_UNREADABLE_QUESTION,
        AskedAbout::FIXED,
    );
    ask_for_another_name(ui, config, Id::new("file_lock_unreadable"), texts)
}

/// Писать в файл не нам: остаётся другое имя.
fn ask_for_another_name(
    ui: &mut Ui,
    config: &AppConfig,
    id: Id,
    texts: (&str, &str, AskedAbout),
) -> Option<FileChoice> {
    ask(
        ui,
        config,
        id,
        texts,
        &[
            (notices::SAVE_AS, ButtonRole::Main, FileChoice::SaveAs),
            (
                notices::UNSAVED_CANCEL,
                ButtonRole::Secondary,
                FileChoice::Later,
            ),
        ],
        FileChoice::Later,
    )
}

/// Что делать с работой, которой не нашлось надёжного места, когда система просит закончить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomelessAnswer {
    /// Человек знает место, куда она поместится.
    SaveAs,
    /// Окно остаётся, и работа вместе с ним.
    Stay,
    CloseAnyway,
}

pub fn show_homeless(
    ui: &mut Ui,
    config: &AppConfig,
    words: &notices::HomelessWords,
    text: &str,
    about: AskedAbout,
) -> Option<HomelessAnswer> {
    ask(
        ui,
        config,
        Id::new("homeless_work"),
        (words.title, text, about),
        &[
            (notices::SAVE_AS, ButtonRole::Main, HomelessAnswer::SaveAs),
            (
                notices::UNSAVED_CANCEL,
                ButtonRole::Secondary,
                HomelessAnswer::Stay,
            ),
            (
                words.close,
                ButtonRole::Secondary,
                HomelessAnswer::CloseAnyway,
            ),
        ],
        HomelessAnswer::Stay,
    )
}

/// Рассказывает о работе, пропавшей в прошлый раз. `true` — человек прочёл.
pub fn show_lost_work(ui: &mut Ui, config: &AppConfig, text: &str) -> bool {
    ask(
        ui,
        config,
        Id::new("lost_work"),
        (notices::LOST_TITLE, text, AskedAbout::FIXED),
        &[(notices::LOST_SEEN, ButtonRole::Main, ())],
        (),
    )
    .is_some()
}

/// Что делать с копией работы, оставшейся с прошлого раза.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyAnswer {
    /// Открыть самую свежую.
    Open,
    ShowInFolder,
    /// Спросить в следующий раз.
    Later,
}

/// `text` — что это за копии и когда их оставили.
pub fn show_kept_copy(
    ui: &mut Ui,
    config: &AppConfig,
    text: &str,
    open: &str,
) -> Option<CopyAnswer> {
    ask(
        ui,
        config,
        Id::new("kept_copy"),
        (notices::KEPT_COPY_TITLE, text, AskedAbout::FIXED),
        &[
            (open, ButtonRole::Main, CopyAnswer::Open),
            (
                notices::SHOW_IN_FOLDER,
                ButtonRole::Secondary,
                CopyAnswer::ShowInFolder,
            ),
            (
                notices::COPY_LATER,
                ButtonRole::Secondary,
                CopyAnswer::Later,
            ),
        ],
        CopyAnswer::Later,
    )
}

/// Что делать с недописанными записями голоса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnfinishedAnswer {
    Restore,
    /// Спросить в следующий раз.
    Later,
    /// Не нужны. Об этом ещё переспросят.
    Discard,
}

pub fn show_unfinished_voices(
    ui: &mut Ui,
    config: &AppConfig,
    text: &str,
) -> Option<UnfinishedAnswer> {
    ask(
        ui,
        config,
        Id::new("unfinished_voices"),
        (notices::UNFINISHED_VOICES_TITLE, text, AskedAbout::FIXED),
        &[
            (
                notices::RESTORE_VOICES,
                ButtonRole::Main,
                UnfinishedAnswer::Restore,
            ),
            (
                notices::COPY_LATER,
                ButtonRole::Secondary,
                UnfinishedAnswer::Later,
            ),
            (
                notices::DISCARD_VOICES,
                ButtonRole::Secondary,
                UnfinishedAnswer::Discard,
            ),
        ],
        UnfinishedAnswer::Later,
    )
}

/// Точно ли эти записи не нужны.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnwantedAnswer {
    /// Вернуться к прежнему вопросу.
    Keep,
    ToTrash,
}

pub fn show_unwanted_voices(ui: &mut Ui, config: &AppConfig, text: &str) -> Option<UnwantedAnswer> {
    ask(
        ui,
        config,
        Id::new("unwanted_voices"),
        (notices::UNWANTED_VOICES_TITLE, text, AskedAbout::FIXED),
        &[
            ("Keep", ButtonRole::Main, UnwantedAnswer::Keep),
            (
                notices::VOICES_TO_TRASH,
                ButtonRole::Secondary,
                UnwantedAnswer::ToTrash,
            ),
        ],
        UnwantedAnswer::Keep,
    )
}

/// Ждём системный диалог выбора файла. `true` — человек перестал ждать.
pub fn show_file_dialog_wait(ui: &mut Ui, config: &AppConfig) -> bool {
    ask(
        ui,
        config,
        Id::new("system_file_dialog"),
        (
            notices::FILE_DIALOG_TITLE,
            notices::FILE_DIALOG_HINT,
            AskedAbout::FIXED,
        ),
        &[(notices::FILE_DIALOG_CANCEL, ButtonRole::Secondary, ())],
        (),
    )
    .is_some()
}

/// Ждём, пока прочитают открываемый проект. `true` — человек передумал его открывать.
pub fn show_opening(ui: &mut Ui, config: &AppConfig, name: &str) -> bool {
    ask(
        ui,
        config,
        opening_id(),
        (
            &notices::opening_title(name),
            notices::OPENING_HINT,
            AskedAbout::FIXED,
        ),
        &[(notices::OPENING_CANCEL, ButtonRole::Secondary, ())],
        (),
    )
    .is_some()
}

/// Забирает ввод у панелей и ничего при этом не показывает: дело кончится раньше, чем о нём прочли бы.
pub fn hold_input(ui: &Ui) {
    egui::Modal::new(opening_id())
        .backdrop_color(egui::Color32::TRANSPARENT)
        .frame(egui::Frame::NONE)
        .show(ui.ctx(), |_| {});
}

fn opening_id() -> Id {
    Id::new("project_opening")
}

/// Ответ на вопрос о том, чего не вернуть.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalAnswer {
    Keep,
    Remove,
}

/// Точно ли убрать: отмены у этого не будет.
pub fn show_removal(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    question: &str,
    about: AskedAbout,
) -> Option<RemovalAnswer> {
    ask(
        ui,
        config,
        Id::new("removal"),
        (title, question, about),
        &[
            ("Keep", ButtonRole::Main, RemovalAnswer::Keep),
            ("Remove", ButtonRole::Secondary, RemovalAnswer::Remove),
        ],
        RemovalAnswer::Keep,
    )
}

/// Ответ на вопрос. Если он сам доводит до ядра, он и называет, до чего.
trait Answers: Copy {
    fn leads_to(self) -> &'static [&'static str] {
        &[]
    }
}

impl Answers for UnsavedAnswer {
    fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::Save => &["project.save", "project.save_as"],
            // Дальше идёт то, о чём просили до вопроса.
            Self::Discard | Self::Cancel => &[],
        }
    }
}

impl Answers for ExportCloseAnswer {}
impl Answers for FileChoice {}

impl Answers for WorksCloseAnswer {
    fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::KeepWorking => &[],
            Self::StopAndClose => &["job.cancel"],
        }
    }
}

impl Answers for HomelessAnswer {}
impl Answers for CopyAnswer {}

impl Answers for UnfinishedAnswer {
    fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::Restore => &["voice.restore"],
            // Об этом ещё переспросят.
            Self::Discard | Self::Later => &[],
        }
    }
}

impl Answers for UnwantedAnswer {
    fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::ToTrash => &["voice.discard"],
            Self::Keep => &[],
        }
    }
}

impl Answers for RemovalAnswer {
    fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::Remove => &["variant.remove"],
            Self::Keep => &[],
        }
    }
}

/// Такой вопрос закрывают, и больше в нём выбирать нечего.
impl Answers for () {}
impl Answers for bool {}

// Общее окно вопроса: затемняет рабочую область, забирает ввод и отдаёт выбранный ответ.
fn ask<Answer: Answers>(
    ui: &mut Ui,
    config: &AppConfig,
    id: Id,
    // Заголовок, пояснение (что именно произойдёт) и версия того, что пропадёт.
    (title, question, about): (&str, &str, AskedAbout),
    // Кнопки справа налево.
    choices: &[(&str, ButtonRole, Answer)],
    // Ответ на Escape и щелчок мимо окна: обязан быть безопасным.
    dismissed: Answer,
) -> Option<Answer> {
    let mut answer = None;
    let onward = Onward::from_here(ui);
    let modal = dialog(id, config).show(ui.ctx(), |ui| {
        // Ширина вопроса задана явно: перенос строк считается по ней.
        ui.set_min_width(DIALOG_WIDTH);
        ui.label(fonts::strong(title, 14.0, config.theme.text_primary));
        ui.add_space(6.0);
        ui.colored_label(config.theme.text_secondary, question);
        ui.add_space(14.0);
        // Кнопки принадлежат тому, что сейчас написано: см. [`AskedAbout`].
        ui.push_id((question, about), |ui| {
            // Кнопки стоят справа: главное действие ближе к правому краю.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |row| {
                row.spacing_mut().item_spacing.x = 8.0;
                for (label, role, choice) in choices {
                    let enabled = Availability::enabled();
                    let button = labelled_button(row, None, label, role.look(), enabled, config);
                    if button.leads_to(choice.leads_to()).clicked() {
                        answer = Some(*choice);
                    }
                }
            });
        });
    });
    onward.belongs_to(ui, [deed::QUESTION]);
    if modal.should_close() && answer.is_none() {
        answer = Some(dismissed);
    }
    answer
}

// Тесты подтверждения: окно рисует вопрос и кнопки, а без ввода ответа не даёт.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем контекст egui: кадр рисуется без окна.
    use egui::{Context, Pos2, RawInput, Rect, Shape, Vec2};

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
            let about = AskedAbout::FIXED;
            let config = AppConfig::default();
            assert!(show(ui, &config, "Save changes?", "Question?", about).is_none());
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        first.textures_delta.clear();
        // Второй кадр рисует подтверждение уже с известным размером.
        let mut second = context.run_ui(input, |ui| {
            // Ответ без ввода не приходит.
            let about = AskedAbout::FIXED;
            let config = AppConfig::default();
            assert!(show(ui, &config, "Save changes?", "Question?", about).is_none());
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
