//! Тонкая служебная полоса статуса внизу окна.
//! Только справочные подписи, никаких действий.

// Импортируем контекст панели для рисования.
use eframe::egui::Ui;
// Импортируем конфиг для приглушённого цвета.
use crate::config::AppConfig;
// Импортируем состояние для времени плейхеда.
use crate::state::ui_state::UiState;
// Импортируем проект для счётчика клипов.
use crate::model::project::Project;

// Рисуем нижний статус-бар.
pub fn show(
    // Контекст нижней служебной панели.
    ui: &mut Ui,
    // Состояние для подписи времени.
    state: &UiState,
    // Конфиг с приглушённым цветом.
    config: &AppConfig,
    // Проект для счётчика клипов и дорожек.
    project: &Project,
) {
    // Раскладываем статус горизонтально.
    ui.horizontal(|row| {
        // Рисуем левую группу: формат и счётчики проекта.
        row.colored_label(
            // Берём приглушённый цвет для служебного текста.
            config.theme.text_secondary,
            // Выводим формат, число дорожек и клипов из модели.
            format!(
                // Шаблон левой подписи статуса.
                "1080p30   Tracks: {}   Clips: {}",
                // Подставляем число дорожек проекта.
                project.tracks.len(),
                // Подставляем общее число клипов.
                project.clip_count(),
            ),
        );
        // Рисуем центральную подпись про автосохранение.
        row.colored_label(
            // Берём приглушённый цвет для центра.
            config.theme.text_secondary,
            // Выводим время плейхеда как метку сохранения.
            format!(
                "Saved - {}",
                UiState::format_timecode(
                    state.playhead_secs
                )
            ),
        );
        // Прижимаем правую группу к краю.
        row.with_layout(
            // Выравниваем остаток вправо.
            eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
            // Рисуем правые служебные подписи.
            |right| {
                // Рисуем версию макета.
                right.colored_label(config.theme.text_secondary, "OpenCut 0.1");
                // Рисуем подсказку про горячие клавиши.
                right.colored_label(config.theme.text_secondary, "? Shortcuts");
                // Рисуем состояние превью.
                right.colored_label(config.theme.text_secondary, "Preview: smooth");
            },
        );
    });
}
