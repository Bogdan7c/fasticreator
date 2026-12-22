//! Тонкая служебная полоса статуса внизу окна.
//! Справочные подписи и последний отклик команд, никаких действий.

// Импортируем контекст панели для рисования.
use egui::Ui;
// Импортируем конфиг для приглушённого цвета.
use crate::config::AppConfig;
// Импортируем корневое состояние и формат таймкодов.
use crate::state::{UiState, format_timecode};
// Импортируем проект для счётчика клипов.
use crate::model::project::Project;

// Рисуем нижний статус-бар.
pub fn show(ui: &mut Ui, state: &UiState, config: &AppConfig, project: &Project) {
    // Раскладываем статус горизонтально.
    ui.horizontal(|row| {
        // Рисуем левую группу: формат и счётчики проекта.
        row.colored_label(
            // Берём приглушённый цвет для служебного текста.
            config.theme.text_secondary,
            // Выводим формат, число дорожек и клипов из модели.
            format!(
                // Шаблон левой подписи статуса.
                "{}   Tracks: {}   Clips: {}",
                // Подпись формата берём из настроек документа, например «1920×1080 30fps».
                project.settings().label(),
                // Подставляем число дорожек проекта.
                project.tracks().len(),
                // Подставляем общее число клипов.
                project.clip_count(),
            ),
        );
        // Показываем последний отклик команды, иначе положение плейхеда.
        // Подпись «Saved» убрана вместе с фиктивным автосохранением:
        // честный статус записи файла придёт вместе с самим файлом проекта на шаге 06.
        let color = match state.last_notice {
            // Сообщение живёт несколько секунд и должно быть заметно, пока оно есть.
            Some(_) => config.theme.text_primary,
            None => config.theme.text_secondary,
        };
        let center = state.last_notice.clone().unwrap_or_else(|| {
            // Запасной текст, когда команд ещё не было: текущая позиция плейхеда.
            format_timecode(state.player.playhead(), project.settings().frame_rate())
        });
        row.colored_label(color, center);
        // Прижимаем правую группу к краю.
        row.with_layout(
            // Выравниваем остаток вправо.
            egui::Layout::right_to_left(egui::Align::Center),
            // Рисуем правые служебные подписи.
            |right| {
                // Рисуем версию макета.
                right.colored_label(config.theme.text_secondary, "Fasticut 0.1");
            },
        );
    });
}
