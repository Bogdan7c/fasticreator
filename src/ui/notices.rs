//! Тексты интерфейса о командах монтажа.
//! Домен и контроллер отдают типизированные причины, а видимые надписи живут здесь:
//! так модель не знает про надписи, а интерфейс не разбирает строки причин.

mod circles;
mod drawings;
mod effects;
mod kept_work;
mod rewritten;
mod speech;
mod tables;
mod templates;
mod variants;

pub(crate) use crate::shelves::words::lut_error as lut_error_text;
pub(crate) use circles::*;
pub(crate) use drawings::*;
pub(crate) use effects::*;
pub(crate) use kept_work::*;
pub(crate) use rewritten::*;
pub(crate) use speech::*;
pub(crate) use tables::*;
pub(crate) use templates::*;
pub(crate) use variants::*;
// Слова к причинам отказа общие с запуском без окна.
pub(crate) use crate::refusal_words::*;

// Импортируем путь и время: подсказка сохранения называет файл и время записи.
use media_engine::{
    error::EngineError,
    recording::{LostSound, MicrophoneSign},
    time::MediaTime,
};
use std::path::Path;
// Импортируем системное время: подсказка считает, сколько прошло с успешной записи.
use std::time::SystemTime;

// Импортируем события потока работы с файлом: их объясняет служебная полоса.
use crate::{
    saving::SaveReason,
    session::project::{PendingIntent, SaveEvent},
};
// Импортируем описание изменения и итоги истории правок.
use crate::editor::{DocumentChange, HistoryOutcome, SaveState};
use crate::model::project::{FoldedPicture, LostOnUnfold};
use crate::project_file::FileTrouble;
use std::borrow::Cow;
// Импортируем события медиасервиса и причины его отказа.
use crate::media::{CancelReason, MediaEvent, MediaFailure};
// Импортируем причину отказа принять запрос и причины недоступности раздела.
// Импортируем причины отказа при работе с настройками рабочего пространства.

// Готовим подтверждение для изменения, которое нужно объявить словами.
// Правки свойств возвращают `None`: во время жеста подтверждать каждое значение — шум.
pub fn change_notice(change: &DocumentChange) -> Option<Cow<'static, str>> {
    // Разбираем описание изменения: подтверждение есть только у заметных команд.
    let text = match change {
        DocumentChange::CompoundFolded { picture, .. } => match picture {
            FoldedPicture::Same => "Folded into one clip. Double-click it to look inside.",
            FoldedPicture::Changed => {
                "Folded into one clip, but the picture changed: some clips you left out were \
                 layered with the chosen ones."
            }
        },
        DocumentChange::CompoundBrokenApart { lost, .. } => {
            return Some(broken_apart_notice(lost).into());
        }
        DocumentChange::ClipsGrouped { .. } => {
            "Grouped. Move the group and everything inside goes along."
        }
        DocumentChange::TemplatePlaced { .. } => {
            "The template is on the timeline. Its texts and colors are in the inspector."
        }
        DocumentChange::TemplateUpdated => "The graphic is as in its template now.",
        // Об этом уже сказал тот, кто сохранил шаблон.
        DocumentChange::TemplateMarked => return None,
        DocumentChange::CompoundDetached => "This copy now has its own content.",
        DocumentChange::CompoundRemoved { .. } => "Compound clip deleted.",
        // О рисунках рассказывает тот, кто их читал: он знает, что в них не попало.
        DocumentChange::DrawingAdded { .. }
        | DocumentChange::DrawingUpdated { .. }
        | DocumentChange::DrawingFollowed
        | DocumentChange::GraphicEndsChanged
        | DocumentChange::LooksChanged
        | DocumentChange::FormatsChanged
        | DocumentChange::FormatAdded { .. }
        | DocumentChange::LookAdded { .. } => return None,
        // Удаление клипа меняет состав таймлайна.
        DocumentChange::ClipsDeleted { .. } => "Deleted.",
        // Без своего сообщения внизу осталось бы «Copied».
        DocumentChange::ClipsPasted { .. } => "Pasted.",
        DocumentChange::ProjectMatchedToClip => "Project frame size and rate now match this clip.",
        DocumentChange::TransitionAdded { .. } => "Transition added.",
        DocumentChange::TransitionRemoved { .. } => "Transition removed.",
        // Разрез создаёт новый клип и выделяет его.
        DocumentChange::ClipsSplit { .. } => "Clip split.",
        // Состояние дорожки видно в заголовке, но подтверждение полезно.
        DocumentChange::TrackStateChanged { .. } => "Track setting updated.",
        // Маркеры линейки объявляем словами: они маленькие на экране.
        DocumentChange::MarkerAdded { .. } => "Marker added.",
        // Сдвиг маркера.
        DocumentChange::MarkerMoved { .. } => "Marker moved.",
        // Снятие маркера с линейки.
        DocumentChange::MarkerDeleted { .. } => "Marker removed.",
        // Подпись маркера видна только в подсказке, поэтому её изменение объявляем словами.
        DocumentChange::MarkerRenamed { .. } => "Marker renamed.",
        // Связь клипов видна по подсветке: объявляем словами, чтобы пара не осталась незамеченной.
        DocumentChange::ClipsLinked { .. } => "Clips linked.",
        // Снятие связи.
        DocumentChange::ClipsUnlinked { .. } => "Clips unlinked.",
        // Новый путь source важен: offline card станет доступной без пересоздания клипов.
        DocumentChange::MediaSourceRelinked { .. } => "Media relinked.",
        // Один файл виден на экране, а остальные файлы папки — нет.
        DocumentChange::SourceColorSet { sources } if sources.len() > 1 => {
            return Some(format!("Color profile set for {} files.", sources.len()).into());
        }
        // Правки свойств, скорости, переезд и обрезка видны на экране без подписи.
        _ => return None,
    };
    Some(text.into())
}

/// Под клипом нет картинки, которую он мог бы вырезать.
pub const NOTHING_TO_MASK: &str = "There is no clip below to mask.";
// Кнопка очистки строки поиска.
pub const CLEAR_SEARCH_LABEL: &str = "Clear search";
// Подпись кнопки ввоза файлов.
pub const LIBRARY_IMPORT_LABEL: &str = "Import";
// Подпись кнопки вида списка: она же доступное имя.
pub const LIBRARY_VIEW_LABEL: &str = "Grid or list";

/// Что пропало вместе с разобранным составным клипом.
fn broken_apart_notice(lost: &[LostOnUnfold]) -> String {
    if lost.is_empty() {
        return "Broken apart.".to_owned();
    }
    let names: Vec<&str> = lost
        .iter()
        .map(|lost| match lost {
            LostOnUnfold::Effects => "effects",
            LostOnUnfold::Masks => "masks",
            LostOnUnfold::Pins => "pins",
            LostOnUnfold::Copies => "copies",
            LostOnUnfold::Physics => "physics",
            LostOnUnfold::Look => "look and volume",
            LostOnUnfold::Animation => "animation",
            LostOnUnfold::Fades => "fades",
            LostOnUnfold::Loudness => "volume above +12 dB",
        })
        .collect();
    format!(
        "Broken apart. The compound clip's own {} are gone; undo to bring them back.",
        names.join(", ")
    )
}

// Пустая библиотека: в проект ещё ничего не ввезли.
pub const LIBRARY_EMPTY: &str = "No media in this project yet. Use Import to add files.";
/// На вкладке звука файлов нет, хотя в проекте они могут быть.
pub const AUDIO_FILES_EMPTY: &str =
    "No sound files yet. Import some, or let an instrument make the sound.";
// Пустой результат поиска или фильтра: это не то же самое, что пустая библиотека.
pub const LIBRARY_NO_RESULTS: &str = "Nothing matches the search or filter.";

// Подписи состояний карточки.
//
// Они короткие: место на плашке миниатюры ограничено. Слова для причины отказа приходят
// из общего перевода отказа медиасервиса, поэтому дублировать их здесь не нужно.
/// Плашка на карточке составного клипа.
pub const CARD_COMPOUND: &str = "Compound";
pub const CARD_STATE_QUEUED: &str = "Queued";
// Разбор файла идёт: ответа ещё нет.
pub const CARD_STATE_PROBING: &str = "Probing";
// Источник в документе, но файл недоступен.
pub const CARD_STATE_OFFLINE: &str = "Offline";
// Разбор отказал.
pub const CARD_STATE_FAILED: &str = "Failed";
// Материал готов к монтажу.
pub const CARD_STATE_READY: &str = "Ready";

// Media service закончил thumbnail request отказом.
pub const LIBRARY_THUMBNAIL_UNAVAILABLE: &str = "Media preview unavailable";
// Thumbnail request ещё не вернул terminal result.
pub const LIBRARY_THUMBNAIL_LOADING: &str = "Loading media preview…";
// Media service закончил waveform request отказом.
pub const LIBRARY_WAVEFORM_UNAVAILABLE: &str = "Waveform unavailable";
// Waveform request ещё не вернул terminal result.
pub const LIBRARY_WAVEFORM_LOADING: &str = "Loading waveform…";
// Provider вернул waveform без точек: это данные, а не декоративная волна.
pub const LIBRARY_WAVEFORM_EMPTY: &str = "Waveform has no peaks";

// Подписи кнопок карточки.
pub const CARD_RETRY_LABEL: &str = "Retry analysis";
// Отмена разбора файла.
pub const CARD_CANCEL_LABEL: &str = "Cancel analysis";
pub const CARD_DISMISS_LABEL: &str = "Remove this file from the list";
// Удаление источника из библиотеки.
pub const CARD_REMOVE_LABEL: &str = "Remove from project";
pub const CARD_RELINK_LABEL: &str = "Relink missing media";

// Переводим причину отказа разбора в короткий текст для карточки.
pub fn card_failure_text(reason: MediaFailure) -> &'static str {
    // Причины те же, что у служебной полосы: второй словарь завёл бы два разных объяснения.
    media_failure_text(reason)
}

/// Отказ импорта для полосы статуса: в пачке файлов важно, какой именно не прочитан.
pub fn import_failure_notice(file: &str, reason: MediaFailure) -> String {
    format!("{file}: {}", media_failure_text(reason))
}

/// Все файлы пачки прочитаны и стоят в библиотеке.
pub const IMPORT_FINISHED: &str = "Import finished.";

// Подпись о принятых в очередь файлах.
pub fn import_queued_notice(count: usize) -> String {
    // Число принятых файлов показывает, что выбор доехал до очереди.
    match count {
        // Один файл: подпись стоит в единственном числе.
        1 => "1 file queued for analysis.".to_string(),
        // Несколько файлов: подпись называет их число.
        other => format!("{other} files queued for analysis."),
    }
}

// Путь файла пустой и не может быть импортирован.
pub fn import_invalid_path_notice(count: usize) -> String {
    match count {
        1 => "1 dropped or picked file has an empty path and was skipped.".to_string(),
        other => format!("{other} dropped or picked files have empty paths and were skipped."),
    }
}

// Файлы уже в проекте или уже разбираются: очередь не изменилась.
pub const IMPORT_ALREADY_KNOWN: &str = "Those files are already in the project or in the queue.";

// Повтор разбора не нашёл отказавшей строки.
pub const IMPORT_RETRY_UNAVAILABLE: &str = "This import is no longer waiting for a retry.";
// Отмена разбора запрошена: подтверждение придёт от исполнителя.
pub const IMPORT_CANCEL_REQUESTED: &str = "Cancelling the analysis…";

// Подсказка поля имени маркера.
pub const MARKER_NAME_HINT: &str = "Marker name";
// Подпись кнопки удаления маркера.
pub const DELETE_MARKER: &str = "Delete marker";
// Подпись выполненной отмены для служебной полосы.
pub fn undo_notice(outcome: &HistoryOutcome) -> &'static str {
    // Разбираем итог: отмена могла и не состояться.
    match outcome {
        // Документ вернулся к прежнему состоянию.
        HistoryOutcome::Restored(_) => "Undo.",
        HistoryOutcome::Disputed(_) => "Not undone: someone else has changed the same thing since.",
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
        HistoryOutcome::Disputed(_) => "Not redone: someone else has changed the same thing since.",
        // Повторять было нечего: говорим об этом вместо тишины.
        HistoryOutcome::NothingToDo => "Nothing to redo.",
    }
}

/// Почему клип остаётся поверх того, что проходит перед поверхностью.
pub(crate) fn veil_error_text(error: &EngineError) -> String {
    match error {
        EngineError::NothingToTrack => {
            "The surface is seen too briefly to tell what passes in front of it.".to_owned()
        }
        _ => engine_error_text(error),
    }
}

pub(crate) fn cutout_error_text(error: &EngineError) -> String {
    match error {
        EngineError::NothingToTrack => {
            "The object was not found on the frame where it was picked.".to_owned()
        }
        // Общие слова об отказе сети говорят о голосе, а о записи — об экспорте.
        EngineError::Neural(_) => "The graphics card could not cut out this object.".to_owned(),
        EngineError::Output { .. } => {
            "The mask could not be saved. Check the free space on the disk.".to_owned()
        }
        _ => engine_error_text(error),
    }
}

pub(crate) fn steady_error_text(error: &EngineError) -> String {
    match error {
        EngineError::NothingToTrack => "There is nothing to hold on to in this clip.".to_owned(),
        _ => engine_error_text(error),
    }
}

/// Чем кончился баланс звука.
pub(crate) fn balanced_text(loudness: f64) -> String {
    format!("Sound balanced at {loudness:.1} LUFS.")
}

pub(crate) const RECORDING_FIRST: &str = "Stop the recording first.";
pub(crate) const NOTHING_RECORDED: &str = "Nothing was recorded.";
pub(crate) const RECORDING_CANCELLED: &str = "Recording cancelled.";

pub(crate) const RECORDING_RIGHT_TAKEN: &str =
    "The program lost its right to record, so the recording stopped.";
pub(crate) const RECORDING_STILL_SAVED: &str = "The disk is slow: the recording is still being saved. It will take its place when it is ready.";
pub(crate) const MICROPHONE_STILL_CLOSES: &str =
    "The microphone is still closing after the last recording. Try again in a moment.";
pub(crate) const VOICE_PROJECT_CLOSED: &str = "The project of this recording is closed.";
pub(crate) const VOICE_PLACE_GONE: &str = "The place this recording was made for has been removed.";
pub(crate) const VOICE_TOO_SHORT: &str =
    "The recording is shorter than one frame, so it is not on the timeline.";
pub(crate) const RECORDING_STUTTERED: &str =
    " Playback stuttered while recording: check that the voice is in time.";
/// Заголовок окна `name` со знаком микрофона: пока он не закрыт наверняка, это видно и на панели задач.
pub(crate) fn title_with_microphone(name: &str, sign: MicrophoneSign) -> String {
    match sign {
        MicrophoneSign::Off => name.to_owned(),
        MicrophoneSign::On => format!("\u{25cf} Microphone is on \u{2014} {name}"),
        MicrophoneSign::DoesNotAnswer => {
            format!("\u{25cf} Microphone does not answer \u{2014} {name}")
        }
    }
}

/// То же на плашке в плеере, когда записи уже нет.
pub(crate) const MICROPHONE_STILL_ON: &str = "The microphone is still on\u{2026}";
pub(crate) const MICROPHONE_UNANSWERED: &str =
    "The microphone does not answer and may still be on. Restart the editor to turn it off.";

pub(crate) const NEWER_TAKE_SOUNDS: &str =
    " A newer take was recorded over this spot, so this one is silent under it.";
pub(crate) const OLDER_TAKE_SOUNDS: &str =
    " An older take still sounds here: it is on a locked track or inside a compound clip.";

/// Микрофон включила программа: человек узнаёт, какая, и чем её остановить.
pub(crate) fn recording_started_by(name: &str) -> String {
    format!("{name} started a voice recording. Press Escape to stop it.")
}

/// Программа просила записать голос, а на экране этого никто не видел.
pub(crate) fn recording_unseen(name: &str) -> String {
    format!(
        "{name} asked to record your voice, but you could not have seen it. The microphone stayed off."
    )
}

/// Драйвер не говорит, что стало с кадром.
pub(crate) fn recording_unconfirmed(name: &str) -> String {
    format!(
        "{name} asked to record your voice. This video driver does not confirm what is on the screen, so programs cannot turn on the microphone here. You can still record it yourself."
    )
}

/// Имя программы не поместилось на плашке записи.
pub(crate) fn recording_name_hidden(name: &str) -> String {
    format!(
        "{name} asked to record your voice, but its name does not fit in the player. The microphone stayed off. Make the window larger or give the program a shorter name."
    )
}

/// Дубля на монтаже нет, а записанное цело: человек знает, где его искать.
pub(crate) fn voice_kept_aside(names: &str, folder: &Path, why: &str) -> String {
    format!("{why} {names} is kept in {}.", folder.display())
}

/// Дубля не вышло, а сказанное на диске цело. Вопрос, вернуть ли его, задают следом.
pub(crate) fn voice_cut_off(why: &str, folder: &Path) -> String {
    format!(
        "The recording was cut off: {why} What was said is kept in {}.",
        folder.display()
    )
}

/// Сколько сказанного пропало и почему. Пусто — не пропало ничего.
pub(crate) fn voice_lost(lost: LostSound) -> String {
    let seconds = |time: MediaTime| {
        // Меньше сотой не бывает: «пропало 0.00 с» звучало бы как «ничего».
        format!("{:.2} s", time.as_secs_f64().max(0.01))
    };
    let causes = [
        (lost.by_disk, "the disk did not keep up"),
        (lost.by_card, "the sound card skipped"),
    ];
    let causes = causes.iter().filter(|(time, _)| *time > MediaTime::ZERO);
    let causes = causes.map(|(time, why)| format!(" {} of sound is lost: {why}.", seconds(*time)));
    causes.collect()
}

/// Обычная папка записей не приняла дубль или потеряла его.
pub(crate) fn voice_rescued(folder: &Path) -> String {
    format!(
        " The usual folder failed, so it is in {}.",
        folder.display()
    )
}

/// Почему записи негде появиться.
pub(crate) fn no_place_for_voice(why: &str) -> String {
    format!("Cannot create a file for the recording: {why}")
}

/// Общие слова о незаписанном файле говорят об экспорте.
pub(crate) fn voice_error_text(error: &EngineError) -> String {
    match error {
        EngineError::Output { .. } => DISK_REFUSED_VOICE.to_owned(),
        _ => engine_error_text(error),
    }
}

const DISK_REFUSED_VOICE: &str = "The disk stopped accepting the recording.";

/// Дубль стоит на монтаже. `interrupted` — почему он кончился раньше, чем просили.
pub(crate) fn voice_recorded(name: &str, interrupted: Option<&EngineError>) -> String {
    match interrupted {
        None => format!("{name} recorded."),
        Some(EngineError::Output { .. }) => {
            format!("{DISK_REFUSED_VOICE} {name} is kept up to that point.")
        }
        Some(_) => format!("The microphone was disconnected. {name} is kept up to that point."),
    }
}

pub(crate) const BALANCE_STOPPED_BY_UNDO: &str = "Sound balancing stopped after undo.";

/// Шрифт добавлен, а копия нет. Экспорт идёт отдельной программой и шрифты берёт из копий.
pub fn font_unsaved_text(reason: &str, file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    let name = name.to_string_lossy();
    format!(
        "Could not keep a copy of {name} ({reason}). It works until you close the editor, but \
         exported videos will use a substitute."
    )
}

/// `None` — все шрифты на месте.
pub fn missing_fonts_text(missing: &[String]) -> Option<String> {
    match missing {
        [] => None,
        [one] => Some(format!(
            "The font “{one}” is not on this computer. Titles use a substitute until you add it."
        )),
        many => Some(format!(
            "{} fonts are not on this computer: {}. Titles use a substitute until you add them.",
            many.len(),
            many.join(", ")
        )),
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
            // Вытеснение, уход за пределы видимой части и смена проекта — не новость
            // для пользователя: он не просил эту отмену и заметил бы только лишний шум.
            CancelReason::OutOfView | CancelReason::SessionReplaced => None,
        },
        // Готовые данные, прогресс и завершение задачи молчат: их покажет рабочая панель.
        _ => None,
    }
}

/// Читать файлы некому: каждый поток, который это делает, ждёт зависшего диска.
pub const IMPORT_UNAVAILABLE: &str =
    "The editor is still waiting for a disk that does not answer. Check it and try again.";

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

/// Подпись в шапке, когда в файл не записать.
pub const fn file_trouble_label(trouble: FileTrouble) -> &'static str {
    match trouble {
        FileTrouble::ChangedOutside { .. } => CHANGED_OUTSIDE_STATE,
        FileTrouble::OpenElsewhere => OPEN_ELSEWHERE_STATE,
        FileTrouble::LockUnreadable => LOCK_UNREADABLE_STATE,
    }
}

// Подпись состояния сохранности проекта для шапки окна.
// Время последней записи приходит от файла проекта, а не от часов отрисовки.
pub fn save_state_label(state: SaveState) -> &'static str {
    // Разбираем пять честных состояний: правки, запись, файл, отказ и отсутствие файла.
    match state {
        // Проект ещё ни разу не записывали, и менять его не начинали.
        SaveState::NeverSaved => "Not saved yet",
        // Документ отличается от содержимого файла: подпись предупреждает об этом.
        SaveState::Dirty => "Unsaved changes",
        // Запись идёт прямо сейчас: результат придёт от исполнителя.
        SaveState::Saving => "Saving…",
        // Документ совпадает с последней удачной записью файла.
        SaveState::Saved => "Saved",
        // Последняя запись не удалась: файл не содержит текущий документ.
        SaveState::SaveFailed => "Save failed",
    }
}

// Подсказка к подписи сохранения: где лежит файл проекта и когда он записан.
pub fn save_hint(
    // Путь файла проекта, если он известен.
    location: Option<&Path>,
    // Время последней успешной записи, если оно известно.
    saved_at: Option<SystemTime>,
) -> String {
    // Разбираем, что известно о файле.
    match (location, saved_at) {
        // Путь и время известны: показываем и то, и другое.
        (Some(path), Some(written_at)) => format!(
            "{} · saved {}",
            // Путь файла проекта.
            path.display(),
            // Сколько прошло с успешной записи.
            elapsed_text(written_at)
        ),
        // Путь известен, времени нет: показываем только путь.
        (Some(path), None) => path.display().to_string(),
        // Файла ещё нет: говорим об этом прямо.
        (None, _) => "This project has no file yet.".to_string(),
    }
}

// Подпись времени, прошедшего с успешной записи.
pub fn elapsed_text(
    // Время успешной записи.
    written_at: SystemTime,
) -> String {
    // Считаем, сколько прошло с записи.
    let Ok(elapsed) = SystemTime::now().duration_since(written_at) else {
        // Часы могли отстать от времени файла: выдумывать прошедшее время нельзя.
        return "just now".to_string();
    };
    // Секунды проще всего читаются до минуты.
    let seconds = elapsed.as_secs();
    if seconds < 5 {
        // Совсем недавняя запись.
        return "just now".to_string();
    }
    if seconds < 60 {
        // Запись была секунды назад.
        return format!("{seconds} s ago");
    }
    // Дальше считаем минутами.
    let minutes = seconds / 60;
    if minutes < 60 {
        // Запись была минуты назад.
        return format!("{minutes} min ago");
    }
    // Дальше считаем часами.
    format!("{} h ago", minutes / 60)
}

// Переводим событие работы с файлом в текст для служебной полосы.
// Молчание допустимо только там, где пользователю сообщать нечего.
/// Своя версия открыта, а копия её уже лежит: что с ней станет дальше.
const COPY_STAYS: &str =
    "Your version is still open. A copy of it is kept until you save the project.";

pub fn save_event_text(
    // Событие потока работы с файлом.
    event: &SaveEvent,
) -> Option<String> {
    // Разбираем событие по видам.
    match event {
        // Успешная запись: автосохранение подтверждается словами только при отказе.
        SaveEvent::Saved { reason, .. } => match reason {
            // Пользователь сам попросил сохранить: подтверждаем.
            SaveReason::User => Some("Project saved.".to_string()),
            // Автосохранение работает молча: иначе оно забьёт служебную полосу.
            SaveReason::Autosave => None,
        },
        // Отказ записи называет путь и причину.
        SaveEvent::WriteFailed { path, error } => Some(format!(
            "Could not save {}: {}",
            // Путь, по которому пытались записать файл.
            path.display(),
            // Причина отказа словами.
            write_error_text(error)
        )),
        // Писать нечего: документ совпадает с файлом.
        SaveEvent::NothingToSave => Some("No changes to save.".to_string()),
        SaveEvent::SavingStopped => Some(
            "This window can no longer save: the editor itself failed. Your work is still open \
             here."
                .to_string(),
        ),
        SaveEvent::DiskIsSilent { path, kept } => Some(silent_disk_text(path, kept.as_ref())),
        // Об этом спрашивает окно.
        SaveEvent::DiskHoldsTheWindow { .. } => None,
        // Записать прямо сейчас нельзя.
        SaveEvent::SaveUnavailable => {
            Some("The project file cannot be written right now.".to_string())
        }
        // Открытый проект называет файл и, если нужно, число недоступных источников.
        SaveEvent::ProjectOpened { file, .. } => Some(open_notice(&file.path, file.lost.len())),
        SaveEvent::VersionKept { .. } => Some("Your version is kept as a copy.".to_string()),
        SaveEvent::CopyStays { .. } => Some(COPY_STAYS.to_string()),
        SaveEvent::NoSafetyCopy { why } => Some(no_safety_copy_text(why)),
        SaveEvent::VersionNotKept { why } => Some(format!(
            "Your version could not be kept as a copy: {}. Nothing was changed.",
            not_kept_text(why)
        )),
        SaveEvent::VersionIsLost { why } => Some(format!(
            "The copy of your version disappeared, and it could not be written again: {}.",
            not_kept_text(why)
        )),
        // Отказ чтения называет путь и причину.
        SaveEvent::OpenFailed { path, error, kept } => {
            let failure = format!(
                "Could not open {}: {}",
                // Путь, по которому читали файл.
                path.display(),
                // Причина отказа словами.
                load_error_text(error)
            );
            // Своя версия открыта по-прежнему, но её успели отложить: о копии говорят тут же, вторым сообщением первое бы стёрли.
            Some(match kept {
                Some(_) => format!("{}. {COPY_STAYS}", failure.trim_end_matches('.')),
                None => failure,
            })
        }
        // Новый проект готов к работе.
        SaveEvent::ProjectCreated { .. } => Some("New project.".to_string()),
    }
}

// Готовим подпись открытого проекта.
fn open_notice(
    // Путь файла проекта.
    path: &Path,
    // Сколько источников осталось без доступного файла.
    unresolved: usize,
) -> String {
    // Полный путь не влезал бы в строку и прятал число потерянных файлов.
    let name = path.file_name().unwrap_or(path.as_os_str()).display();
    // Источники недоступны: говорим об этом сразу, а не молчим.
    if unresolved > 0 {
        // Число файлов читается словами: «1 source file is…», «3 source files are…».
        let noun = if unresolved == 1 {
            "source file is"
        } else {
            "source files are"
        };
        // Подпись называет файл и число недоступных файлов.
        return format!("Project opened: {name} — {unresolved} {noun} unavailable.");
    }
    // Все источники на месте.
    format!("Project opened: {name}")
}

// Подпись отложенного действия: её показывает вопрос о несохранённых изменениях.
pub fn pending_intent_text(
    // Действие, которое ждёт ответа пользователя.
    intent: PendingIntent,
) -> &'static str {
    // Разбираем отложенные действия.
    match intent {
        // Создание нового проекта.
        PendingIntent::NewProject => "creating a new project",
        // Открытие другого проекта.
        PendingIntent::OpenProject => "opening another project",
        // Закрытие окна.
        PendingIntent::CloseWindow => "closing the window",
    }
}

/// Приписка к вопросу о потере, пока тот висел, а то, что пропадёт, изменилось. Ответить надо заново.
pub const CHANGED_WHILE_ASKED: &str = "It was changed while you were reading.";
/// Имя набирали, а его тем временем сменил кто-то другой: чужое остаётся.
pub const NAME_CHANGED_WHILE_TYPED: &str =
    "The name was changed while you were typing. Yours was not applied.";

// Заголовок вопроса о несохранённых изменениях.
pub const UNSAVED_TITLE: &str = "Save changes?";
// Подпись кнопки сохранения перед действием.
pub const UNSAVED_SAVE: &str = "Save";
// Подпись кнопки выполнения действия без записи.
pub const UNSAVED_DISCARD: &str = "Don't Save";
// Подпись кнопки отказа от действия.
pub const UNSAVED_CANCEL: &str = "Cancel";

// Вопрос о закрытии окна во время экспорта.
pub const EXPORT_CLOSE_TITLE: &str = "Export is still running";
pub const EXPORT_CLOSE_QUESTION: &str =
    "If you close the window now, the video file will not be finished.";
pub const EXPORT_CLOSE_KEEP: &str = "Keep Exporting";
pub const EXPORT_CLOSE_STOP: &str = "Stop and Close";

// Вопрос о закрытии окна, пока перемена в списке чужих программ не записана.
pub const RIGHTS_CLOSE_TITLE: &str = "Connections are not saved";
pub const RIGHTS_CLOSE_QUESTION: &str = "A change to the connections of other programs could not be \
     written. If the editor closes now, the change is lost: what you took away comes back the next \
     time it starts.";
pub const RIGHTS_CLOSE_STAY: &str = "Stay";
pub const RIGHTS_CLOSE_ANYWAY: &str = "Close Anyway";

// Вопрос о закрытии окна, пока не кончилось заказанное.
pub const WORKS_CLOSE_TITLE: &str = "Not finished yet";
pub const WORKS_CLOSE_KEEP: &str = "Keep Working";
pub const WORKS_CLOSE_STOP: &str = "Stop and Close";
/// Просьба к личной полке — не работа службы, и своего слова у неё нет.
pub const WRITING_TO_SHELVES: &str = "Saving to your library";

/// Система закончила программу раньше, чем ответил хоть один диск.
pub fn voice_not_saved(seconds: f64) -> String {
    format!("{seconds:.1} s of the voice recording could not be saved: no disk answered in time")
}

/// Диск не отвечает, и сказанное пока живёт только в памяти: столько секунд. Ноль — всё на диске, но устройство ещё не отпустило, и дубля нет.
pub fn voice_only_in_memory(seconds: f64) -> String {
    if seconds <= 0.0 {
        return "Finishing your voice recording".to_owned();
    }
    format!(
        "Saving your voice recording: {:.0} s of it are not on the disk yet",
        seconds.ceil()
    )
}

/// `doing` — чем заняты работы, которых ждут.
pub fn works_close_question(doing: &[&str]) -> String {
    format!(
        "{}. The window will close by itself when this is done. If you stop it now, its result is lost.",
        doing.join(", ")
    )
}

/// Для частиц выбрали рисунок, а он ввозится графикой.
pub const DRAWING_FOR_PARTICLES: &str =
    "The drawing is in Graphics now. Put it on the timeline, then choose it here.";

/// Над окном держат файлы из файлового менеджера.
pub const DROP_HINT: &str = "Drop files to import them";

// Системный диалог выбора файла открыт поверх окна.
pub const FILE_DIALOG_TITLE: &str = "Choose a file";
pub const FILE_DIALOG_HINT: &str = "The file dialog is open in its own window.";
pub const FILE_DIALOG_CANCEL: &str = "Cancel";
pub const OPENING_HINT: &str = "Reading the file. The project you have open stays as it is.";
pub const OPENING_CANCEL: &str = "Cancel";

/// Заголовок окна, пока читают открываемый проект.
pub fn opening_title(name: &str) -> String {
    format!("Opening {name}")
}

// Причина недоступности кнопки отмены: отменять нечего.
pub const UNDO_EMPTY_REASON: &str = "Nothing to undo.";
// Причина недоступности кнопки повтора: повторять нечего.
pub const REDO_EMPTY_REASON: &str = "Nothing to redo.";
// Причина недоступности кнопок истории во время правки: записи ещё нет.
pub const HISTORY_BUSY_REASON: &str = "Finish the current edit first.";

// Готовим вопрос о несохранённых изменениях.
pub fn unsaved_question(
    // Имя проекта, о котором спрашивают.
    project_name: &str,
    // Действие, которое ждёт ответа.
    intent: PendingIntent,
) -> String {
    // Собираем понятную фразу: что произойдёт с правками.
    format!(
        "Save changes to \u{201c}{}\u{201d} before {}?",
        // Имя проекта.
        project_name,
        // Отложенное действие.
        pending_intent_text(intent)
    )
}

// Empty-state copy не обещает отсутствующий внешний каталог или настоящий decoder.
pub const LIBRARY_IMPORT_HINT: &str = "Choose videos, photos, audio, or tables";
pub const LIBRARY_EMPTY_CAPABILITIES: &str = "Or drop them here from a file manager.";
pub const TIMELINE_EMPTY_HINT: &str = "Drag material here and start to create";
