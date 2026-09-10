//! Тексты интерфейса о командах монтажа.
//! Домен и контроллер отдают типизированные причины, а видимые надписи живут здесь:
//! так модель не знает про надписи, а интерфейс не разбирает строки причин.

// Импортируем описание изменения, причину отказа команды и итоги истории правок.
use crate::editor::{
    CommandError, DocumentChange, GestureError, HistoryError, HistoryOutcome, SaveState,
};
// Импортируем причины отказа команд маркеров.
use crate::model::marker::MarkerOpError;
// Импортируем причины отказа команд клипов и дорожек.
use crate::model::project::ClipOpError;
// Импортируем события медиасервиса и причину его отказа.
use crate::media::{CancelReason, MediaEvent, MediaFailure};

// Переводим причину отказа команды в короткий текст для служебной полосы.
pub fn command_error_text(error: &CommandError) -> String {
    // Разбираем причину по уровню: домен, маркеры или отклонённая группа.
    match error {
        // Команда документа монтажа отказала по доменной причине.
        CommandError::Clip(cause) => clip_error_text(*cause).to_string(),
        // Команда маркеров отказала по доменной причине.
        CommandError::Marker(cause) => marker_error_text(*cause).to_string(),
        // Группа не применилась вовсе: называем сломанную часть и её причину.
        CommandError::Group { part, cause } => format!(
            // Номер части показываем с единицы: так его читает человек.
            "The group was not applied (part {}): {}",
            part + 1,
            command_error_text(cause)
        ),
    }
}

// Переводим причину отказа команды клипов в короткий текст.
fn clip_error_text(error: ClipOpError) -> &'static str {
    // Не сливаем разные ошибки в общий ложный успех.
    match error {
        // Идентификатор дорожки устарел после изменения проекта.
        ClipOpError::TrackNotFound => "The track no longer exists.",
        // Идентификатор клипа устарел после изменения проекта.
        ClipOpError::ClipNotFound => "The selected clip no longer exists.",
        // Пользователь пытается менять явно заблокированную дорожку.
        ClipOpError::TrackLocked => "Unlock the track before editing it.",
        // Клип ссылается на источник, которого нет в документе.
        ClipOpError::MediaSourceNotFound => "The media source is missing.",
        // Клип забирает из источника больше, чем в нём есть.
        ClipOpError::SourceRangeExceedsMedia => {
            "The clip asks for more material than the source has."
        }
        // Точка входа в источник отрицательная.
        ClipOpError::NegativeSourceStart => "The source start cannot be negative.",
        // Плейхед находится за пределами выбранного клипа.
        ClipOpError::SplitPointOutsideClip => "Move the playhead inside the clip before splitting.",
        // Клип не подходит дорожке по виду содержимого.
        ClipOpError::TrackKindMismatch => "This track cannot hold that kind of clip.",
        // Граница обрезки стоит вне клипа.
        ClipOpError::TrimPointOutsideClip => "Trim inside the clip, not outside it.",
        // Клип не может начинаться раньше нуля.
        ClipOpError::NegativeTimelineStart => "The clip cannot start before the beginning.",
    }
}

// Переводим причину отказа команды маркеров в короткий текст.
fn marker_error_text(error: MarkerOpError) -> &'static str {
    // Различаем отсутствующий маркер, занятый кадр и отрицательное время.
    match error {
        // Маркер уже снят или никогда не существовал.
        MarkerOpError::MarkerNotFound => "The marker no longer exists.",
        // В этом кадре уже стоит маркер.
        MarkerOpError::DuplicateInFrame => "A marker already stands in this frame.",
        // Линейка не знает отрицательного времени.
        MarkerOpError::NegativeTime => "The marker cannot stand before the beginning.",
    }
}

// Готовим подтверждение для изменения, которое нужно объявить словами.
// Правки свойств возвращают `None`: во время жеста подтверждать каждое значение — шум.
pub fn change_notice(change: &DocumentChange) -> Option<&'static str> {
    // Разбираем описание изменения: подтверждение есть только у заметных команд.
    match change {
        // Удаление клипа меняет состав таймлайна.
        DocumentChange::ClipDeleted { .. } => Some("Clip deleted."),
        // Разрез создаёт новый клип и выделяет его.
        DocumentChange::ClipSplit { .. } => Some("Clip split at the playhead."),
        // Состояние дорожки видно в заголовке, но подтверждение полезно.
        DocumentChange::TrackStateChanged { .. } => Some("Track setting updated."),
        // Маркеры линейки объявляем словами: они маленькие на экране.
        DocumentChange::MarkerAdded { .. } => Some("Marker added."),
        // Сдвиг маркера.
        DocumentChange::MarkerMoved { .. } => Some("Marker moved."),
        // Снятие маркера с линейки.
        DocumentChange::MarkerDeleted { .. } => Some("Marker removed."),
        // Правки свойств, скорости, переезд и обрезка видны на экране без подписи.
        _ => None,
    }
}

// Переводим причину отказа начала жеста в короткий текст.
pub fn gesture_error_text(error: GestureError) -> &'static str {
    // Единственная причина: второй жест начался поверх открытого.
    match error {
        // Подсказываем, что делать: сначала завершить текущее редактирование.
        GestureError::AlreadyOpen => "Finish the current edit before starting another one.",
    }
}

// Переводим причину отказа истории правок в короткий текст.
pub fn history_error_text(error: HistoryError) -> &'static str {
    // Единственная причина: история ждёт подтверждения открытого жеста.
    match error {
        // Пока пользователь тянет слайдер, отменять нечего: запись ещё не готова.
        HistoryError::GestureOpen => "Release the pointer before undoing.",
    }
}

// Подпись выполненной отмены для служебной полосы.
pub fn undo_notice(outcome: &HistoryOutcome) -> &'static str {
    // Разбираем итог: отмена могла и не состояться.
    match outcome {
        // Документ вернулся к прежнему состоянию.
        HistoryOutcome::Restored(_) => "Undo.",
        // Отменять было нечего: говорим об этом вместо тишины.
        HistoryOutcome::NothingToDo => "Nothing to undo.",
    }
}

// Подпись выполненного повтора для служебной полосы.
pub fn redo_notice(outcome: &HistoryOutcome) -> &'static str {
    // Разбираем итог: повтор мог и не состояться.
    match outcome {
        // Отменённое изменение вернулось в документ.
        HistoryOutcome::Restored(_) => "Redo.",
        // Повторять было нечего: говорим об этом вместо тишины.
        HistoryOutcome::NothingToDo => "Nothing to redo.",
    }
}

// Переводим событие медиасервиса в короткий текст для служебной полосы.
// Готовые данные подтверждать словами не нужно: объясняются неудачи и отмена.
pub fn media_event_text(event: &MediaEvent) -> Option<&'static str> {
    // Разбираем событие по видам.
    match event {
        // Отказ исполнителя называет свою причину.
        MediaEvent::Failed { error, .. } => Some(media_failure_text(*error)),
        // Отмена заметна ровно тогда, когда её попросил пользователь.
        MediaEvent::Cancelled { reason, .. } => match reason {
            // Пользователь попросил прекратить работу: подтверждаем это словами.
            CancelReason::RequestedByUser => Some("Media request cancelled."),
            // Вытеснение запроса и смена проекта — не новость для пользователя.
            CancelReason::Superseded | CancelReason::SessionReplaced => None,
        },
        // Готовые данные, прогресс и завершение задачи молчат: их покажет рабочая панель.
        _ => None,
    }
}

// Переводим причину отказа медиасервиса в короткий текст.
fn media_failure_text(error: MediaFailure) -> &'static str {
    // Не сливаем разные причины в одно общее «не получилось».
    match error {
        // Источника нет в документе или файла нет на месте.
        MediaFailure::SourceMissing => "The media source is missing.",
        // Данные материала прочитать не удалось.
        MediaFailure::DecodeFailed => "The media data could not be read.",
        // Исполнителя нет: настоящего движка пока не подключили.
        MediaFailure::ProviderUnavailable => "The media service is unavailable.",
    }
}

// Подпись состояния сохранности проекта для шапки окна.
// Время последнего сохранения появится вместе с записью файла проекта на шаге 06.
pub fn save_state_label(state: SaveState) -> &'static str {
    // Разбираем три честных состояния: правки есть, файла ещё нет, файл уже есть.
    match state {
        // Документ отличается от сохранённого или исходного: подпись предупреждает об этом.
        SaveState::Dirty => "Unsaved changes",
        // Проект ещё ни разу не записывали, и менять его не начинали.
        SaveState::NotSaved => "Not saved yet",
        // Документ совпадает с последней удачной записью файла.
        SaveState::Saved => "Saved",
    }
}
