//! Тексты интерфейса о командах монтажа.
//! Домен и контроллер отдают типизированные причины, а видимые надписи живут здесь:
//! так модель не знает про надписи, а интерфейс не разбирает строки причин.

mod drawings;
mod effects;
mod speech;
mod tables;
mod templates;

pub(crate) use drawings::*;
pub(crate) use effects::*;
pub(crate) use speech::*;
pub(crate) use tables::*;
pub(crate) use templates::*;

// Импортируем путь и время: подсказка сохранения называет файл и время записи.
use crate::app::lut_file::LutFileError;
use crate::app::sound_balance::Unbalanced;
use color::LutError;
use media_engine::error::{EngineError, StreamKind};
use std::path::Path;
// Импортируем системное время: подсказка считает, сколько прошло с успешной записи.
use std::time::SystemTime;

// Импортируем события потока работы с файлом: их объясняет служебная полоса.
use crate::app::save_flow::{PendingIntent, SaveEvent, SaveReason};
// Импортируем описание изменения, причину отказа команды и итоги истории правок.
use crate::editor::{
    CommandError, DocumentChange, GestureError, HistoryError, HistoryOutcome, SaveState,
};
// Импортируем причины отказа модели: их называют значения из файла проекта.
use crate::font_shelf::ShelfError;
use crate::model::error::ModelError;
use crate::model::text::TextEditError;
use crate::personal_file::KeepError;
// Импортируем причины отказа команд маркеров.
use crate::model::marker::MarkerOpError;
// Импортируем причины отказа команд источников.
use crate::model::media::MediaOpError;
// Импортируем причины отказа команд клипов и дорожек.
use crate::model::project::ClipOpError;
// Импортируем причину отказа сборки документа из файла.
use crate::model::project::restore::RestoreError;
use crate::model::project::{CompoundOpError, FoldedPicture, LostOnUnfold};
use std::borrow::Cow;
// Импортируем события медиасервиса и причины его отказа.
use crate::media::{CancelReason, MediaEvent, MediaFailure};
// Импортируем причину отказа принять запрос и причины недоступности раздела.
use crate::media::capability::UnavailableReason;
use crate::media::service::SubmitError;
// Импортируем причины отказа при работе с файлом проекта.
use crate::project_file::{LoadError, WriteError};
// Импортируем причины отказа при работе с настройками рабочего пространства.
use crate::workspace::WorkspaceError;

// Переводим причину отказа команды в короткий текст для служебной полосы.
pub fn command_error_text(error: &CommandError) -> String {
    // Разбираем причину по уровню: домен, маркеры или отклонённая группа.
    match error {
        // Команда документа монтажа отказала по доменной причине.
        CommandError::Clip(cause) => clip_error_text(*cause).to_string(),
        // Команда маркеров отказала по доменной причине.
        CommandError::Marker(cause) => marker_error_text(*cause).to_string(),
        // Команда источника отказала по доменной причине.
        CommandError::Compound(cause) => compound_error_text(*cause).to_string(),
        CommandError::Media(cause) => media_error_text(*cause).to_string(),
        // Значение документа собрать не удалось: причина приходит от модели.
        CommandError::Model(cause) => model_error_text(*cause).to_string(),
        // Человек сделал одно действие; что внутри оно из частей, ему знать незачем.
        CommandError::Group { cause, .. } => command_error_text(cause),
    }
}

// Переводим причину отказа команды клипов в короткий текст.
//
// Функция открыта другим панелям: предпросмотр переноса показывает ту же причину, что
// и служебная полоса, поэтому второй словарь не заводится.
pub fn clip_error_text(error: ClipOpError) -> &'static str {
    // Не сливаем разные ошибки в общий ложный успех.
    match error {
        // Идентификатор дорожки устарел после изменения проекта.
        ClipOpError::TrackNotFound => "The track no longer exists.",
        // Идентификатор клипа устарел после изменения проекта.
        ClipOpError::ClipNotFound => "The selected clip no longer exists.",
        // Без скопированного фрагмента вставка не имеет цели.
        ClipOpError::ClipboardEmpty => "Copy one or more clips before pasting.",
        ClipOpError::NoEffectsCopied => "The copied clip has no color corrections or effects.",
        // Точное время не может представить позицию вставки.
        ClipOpError::TimelineOutOfRange => "The pasted clips do not fit on the timeline.",
        // Пользователь пытается менять явно заблокированную дорожку.
        ClipOpError::TrackLocked => "Unlock the track before editing it.",
        // Клип ссылается на источник, которого нет в документе.
        ClipOpError::MediaSourceNotFound => "The media source is missing.",
        // Клип забирает из источника больше, чем в нём есть.
        ClipOpError::SourceRangeExceedsMedia => {
            "There is no more footage on this side of the clip."
        }
        // Точка входа в источник отрицательная.
        ClipOpError::NegativeSourceStart => "There is no more footage on this side of the clip.",
        // Плейхед находится за пределами выбранного клипа.
        ClipOpError::SplitPointOutsideClip => "No clip under this point to cut.",
        // Клип не подходит дорожке по виду содержимого.
        ClipOpError::TrackKindMismatch => "This track cannot hold that kind of clip.",
        // Клип ссылается на поток, которого нет в источнике: файл описывает невозможный монтаж.
        ClipOpError::StreamNotInSource => "This clip asks for a stream its source does not have.",
        // Место главной дорожки занято: пользователю важно понять, почему клип не встал.
        ClipOpError::SpotTaken { .. } => "Another clip already covers this spot on the main track.",
        // Граница обрезки стоит вне клипа.
        ClipOpError::TrimPointOutsideClip => "Trim inside the clip, not outside it.",
        ClipOpError::CompoundNotFound => "This compound clip no longer exists.",
        ClipOpError::FormatNotFound => "This frame format no longer exists.",
        ClipOpError::LookNotFound => "This look no longer exists.",
        ClipOpError::LooksDiffer => {
            "These clips look different in another look. Reset them there first."
        }
        ClipOpError::OutsideKnobNotFound => "This setting can't be shown outside the graphic.",
        ClipOpError::CompoundIntoItself => "A compound clip cannot go inside itself.",
        ClipOpError::CompoundExpected => "Select a compound clip first.",
        ClipOpError::CompoundRetimed => {
            "Set the compound clip to normal speed and direction before breaking it apart."
        }
        ClipOpError::TooShortForSpeed => "The clip is too short to play that fast.",
        // Клип не может начинаться раньше нуля.
        ClipOpError::NegativeTimelineStart => "The clip cannot start before the beginning.",
        // Связь ставят между экземплярами одного материала: одного клипа мало.
        ClipOpError::LinkNeedsTwoClips => "Select two clips on different tracks to link them.",
        // Связь внутри одной дорожки не выражает пару видео и звука.
        ClipOpError::LinkSameTrack => "Linked clips must stay on different tracks.",
        ClipOpError::NoGapHere => "There is no gap here.",
        ClipOpError::NothingCutHere => "These words are no longer cut from this place.",
        ClipOpError::NothingInRange => "There is nothing to delete in this range.",
        ClipOpError::ClipsNotAdjacent => "These clips do not share a cut.",
        ClipOpError::NothingToSlip => "This clip has no footage to slip.",
        ClipOpError::NoRoomToTrim => "There is no more footage or room in this direction.",
        // Обрезка пары с разной скоростью развела бы материал.
        ClipOpError::LinkedTrimUnsupported => {
            "Linked clips with different speeds cannot be trimmed together."
        }
        // Заблокированная дорожка не даёт паре поехать вместе.
        ClipOpError::LinkedTrackLocked => "Unlock the linked track before editing the pair.",
        // Текст можно менять только у текстового клипа, не превращая медиа в другой тип.
        ClipOpError::ShapeExpected => "Only a shape has these settings.",
        ClipOpError::PinRejected => "This clip cannot take another pin.",
        ClipOpError::CopiesRejected => "This clip has no picture to copy.",
        ClipOpError::PhysicsRejected => "This clip can't take part in physics.",
        ClipOpError::TooManyZones => "These copies already have as many zones as they can.",
        ClipOpError::NoParticles => "This clip has no particles.",
        ClipOpError::ParticleClipRejected => "Particles cannot use this clip.",
        ClipOpError::TooManyForces => "These particles already have as many forces as they can.",
        ClipOpError::GuideRejected => "Copies can follow only a shape or a line.",
        ClipOpError::MatteRejected => "That clip cannot be the mask here.",
        ClipOpError::ParentRejected => "This clip cannot belong to that one.",
        ClipOpError::NothingToGroup => "Select clips that are seen in the frame to group them.",
        ClipOpError::GroupExpected => "Only a group can be ungrouped.",
        ClipOpError::ShapeUnrelated => {
            "A line and a shape with an inside cannot turn into each other."
        }
        ClipOpError::TextContentExpected => "Only a text clip has editable text.",
        ClipOpError::Text(TextEditError::WrongRange) => "The text has changed. Select it again.",
        ClipOpError::Text(TextEditError::NotFiniteValue) => "This value is not a number.",
        ClipOpError::NothingBeneathLayer => {
            "An effect layer changes what is beneath it. Add a clip to the timeline first."
        }
        ClipOpError::LayerOnMainTrack => {
            "An effect layer works on the tracks beneath it. Put it on a track above."
        }
        // Audio и другие неподдерживаемые targets не получают ложный статус применения effect.
        ClipOpError::EffectUnsupportedForClip => "This clip cannot use the selected visual effect.",
        ClipOpError::MaskNotFound => "That mask no longer exists.",
        ClipOpError::ObjectNotFound => "That tracked object no longer exists.",
        ClipOpError::ChartHasNoNumbers => {
            "There are no numbers in this table. Choose another column or type some."
        }
        ClipOpError::TableNotFound => "That table no longer exists.",
        ClipOpError::TableFollowsFile => {
            "This table follows its file. Turn off Follow the file to edit it here."
        }
        ClipOpError::TableFull => "The table is full.",
        ClipOpError::FollowRejected => "This cannot follow that object.",
        ClipOpError::MotionNotFound => "That animation no longer exists.",
        ClipOpError::LeadRejected => {
            "This control cannot lead that one: it already follows it, or their values differ."
        }
        ClipOpError::FormulaRejected => {
            "This formula cannot be used here: a control it links to is gone or follows this one."
        }
        ClipOpError::MotionRejected => "This animation does not suit that clip.",
        ClipOpError::MaskTargetMismatch => "Only a clip with a picture can have a mask.",
        ClipOpError::MaskShapeRejected => "A contour needs from 3 to 128 points.",
        ClipOpError::EffectNotFound { .. } => "That effect instance no longer exists.",
        ClipOpError::EffectPlacementNotFound { .. } => "The effect order target no longer exists.",
        ClipOpError::EffectFolderNotFound => "That folder no longer exists.",
        ClipOpError::TransitionNotFound { .. } => "That transition no longer exists.",
        ClipOpError::TransitionKindInvalid => "That effect cannot join two clips.",
        ClipOpError::TransitionBoundaryInvalid => {
            "A transition goes between two touching clips or on the edge of a clip with a picture."
        }
        ClipOpError::TransitionDurationUnavailable => {
            "The clip is too short for a transition of this length."
        }
        ClipOpError::TransitionPlaceTaken => "There is already a transition here.",
        ClipOpError::Keyframe(_) => "The keyframe position is unavailable or already occupied.",
    }
}

// Переводим причину отказа команды источников в короткий текст.
fn media_error_text(error: MediaOpError) -> &'static str {
    // Различаем отсутствующий источник и занятый материал: действия пользователя разные.
    match error {
        // Источник уже убран из документа или никогда не существовал.
        MediaOpError::SourceNotFound => "The media source is no longer in this project.",
        // Материал стоит на таймлайне: сначала убирают его клипы, а не сам источник.
        // Оригинал в этом случае предупреждает, что материал используется; разрушительное
        // поведение по догадке не выбрано, поэтому отказ объясняется прямо.
        MediaOpError::SourceInUse => "This media is used on the timeline. Remove its clips first.",
        // Пустой путь не может быть новой привязкой: источник остался без изменения.
        MediaOpError::EmptyAssetPath => "Choose a non-empty file path before relinking media.",
        MediaOpError::NoPicture => "A sound file has no color profile.",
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
        // Слишком длинное имя перестало бы читаться на линейке.
        MarkerOpError::NameTooLong => "The marker name is too long.",
    }
}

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

pub const fn compound_error_text(error: CompoundOpError) -> &'static str {
    match error {
        CompoundOpError::NotFound => "This compound clip no longer exists.",
        CompoundOpError::InUse => "Remove this compound clip from the timelines first.",
        CompoundOpError::IsOpen => "Leave this compound clip before deleting it.",
        CompoundOpError::EmptyName => "A compound clip needs a name.",
    }
}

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

/// Что пошло не так при показе или звуке. Подробности FFmpeg остаются в журнале.
pub fn engine_error_text(error: &EngineError) -> String {
    let name = |path: &std::path::Path| {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    };
    match error {
        EngineError::SourceMissing(path) => format!("File not found: {}", name(path)),
        EngineError::Open { path, .. } => format!("Cannot open {}", name(path)),
        EngineError::NoStream { path, kind } => match kind {
            StreamKind::Video => format!("No picture in {}", name(path)),
            StreamKind::Audio => format!("No sound in {}", name(path)),
        },
        EngineError::Decode { path, .. } => format!("Cannot decode {}", name(path)),
        EngineError::AudioDevice(_) => "No sound output: check the audio device.".to_owned(),
        EngineError::Microphone(_) => "No microphone: check the sound settings.".to_owned(),
        EngineError::Shader { file, .. } => format!("There is a mistake in the effect {file}."),
        EngineError::Gpu(_) => "The graphics card could not draw this frame.".to_owned(),
        EngineError::Neural(_) => "The graphics card could not clean this voice.".to_owned(),
        EngineError::Filter { .. } => "An effect could not be applied.".to_owned(),
        EngineError::Encode(_) | EngineError::Output { .. } => "Export failed.".to_owned(),
        EngineError::InvalidRequest(_) => "This project cannot be played.".to_owned(),
        EngineError::NothingToTrack => {
            "There is too little detail here to track. Draw a box around a more distinct part."
                .to_owned()
        }
        EngineError::SurfaceChanges => SURFACE_CHANGES.to_owned(),
        EngineError::Cancelled => "Cancelled.".to_owned(),
    }
}

const SURFACE_CHANGES: &str =
    "The surface itself changes here, so what passes in front of it cannot be told apart.";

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

pub(crate) const RECORDING_STILL_SAVED: &str =
    "The disk is slow: the recording is still being saved to the Voice recordings folder.";
pub(crate) const RECORDING_STUTTERED: &str =
    " Playback stuttered while recording: check that the voice is in time.";
pub(crate) const OLDER_TAKE_SOUNDS: &str =
    " An older take still sounds here: it is on a locked track or inside a compound clip.";

/// Почему записи негде появиться.
pub(crate) fn no_place_for_voice(error: &std::io::Error) -> String {
    format!("Cannot create a file for the recording: {error}")
}

/// Дубль стоит на монтаже. `interrupted` — почему он кончился раньше, чем просили.
pub(crate) fn voice_recorded(name: &str, interrupted: Option<&EngineError>) -> String {
    match interrupted {
        None => format!("{name} recorded."),
        Some(EngineError::Output { .. }) => {
            format!("The disk stopped accepting the recording. {name} is kept up to that point.")
        }
        Some(_) => format!("The microphone was disconnected. {name} is kept up to that point."),
    }
}

pub(crate) const BALANCE_STOPPED_BY_UNDO: &str = "Sound balancing stopped after undo.";

pub(crate) fn unbalanced_text(reason: &Unbalanced) -> String {
    match reason {
        Unbalanced::Silent => "There is nothing to hear yet.".to_owned(),
        Unbalanced::Failed(error) => engine_error_text(error),
    }
}

/// Почему файл не годится как таблица цвета.
pub(crate) fn lut_error_text(error: &LutFileError) -> String {
    let (LutFileError::Unreadable { path, .. } | LutFileError::Unusable { path, .. }) = error;
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    match error {
        LutFileError::Unreadable { kind, .. } => match kind {
            std::io::ErrorKind::FileTooLarge => format!("{name} is too big for a LUT."),
            _ => format!("{name} could not be read."),
        },
        LutFileError::Unusable { reason, .. } => match reason {
            LutError::NoTable => format!("{name} is not a color lookup table."),
            LutError::WrongSize(size) => {
                format!("{name}: a table of size {size} is not supported.")
            }
            LutError::BadLine(line) => format!("{name} is damaged: line {line} is not clear."),
            LutError::WrongCount { .. } | LutError::WrongRange | LutError::NotFinite => {
                format!("{name} is damaged: the table is not complete.")
            }
        },
    }
}

/// Почему не сохранился стиль или набор настроек.
pub fn keep_error_text(error: &KeepError) -> String {
    match error {
        KeepError::NoName => "Give it a name.".to_owned(),
        KeepError::Unreadable(path) => format!(
            "{} could not be read, so it was left as it is.",
            path.display()
        ),
        KeepError::NotWritten(reason) => format!("Could not save: {reason}"),
    }
}

pub fn font_error_text(error: &ShelfError, file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    let name = name.to_string_lossy();
    match error {
        ShelfError::Unreadable(reason) => format!("Could not read {name}: {reason}"),
        ShelfError::WrongFile(_) => format!("{name} is not a font."),
    }
}

/// Шрифт добавлен, а копия нет. Экспорт идёт отдельной программой и шрифты берёт из копий.
pub fn font_unsaved_text(reason: &std::io::Error, file: &Path) -> String {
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

// Переводим причину недоступности раздела медиасервиса в короткий текст.
pub fn media_unavailable_text(reason: UnavailableReason) -> &'static str {
    // Разбираем причину: она объясняет, чего именно не хватает.
    match reason {
        // Настоящего медиадвижка пока нет: раздел оживёт вместе с ним.
        UnavailableReason::EngineMissing => "Media analysis needs the media engine (soon).",
        // Исполнитель не реализует этот раздел.
        UnavailableReason::NotImplemented => "This media service does not analyze files.",
    }
}

// Переводим отказ в подаче запроса медиасервису в короткий текст.
pub fn media_submit_text(error: SubmitError) -> &'static str {
    // Разбираем причину отказа: очередь службы и недоступный раздел требуют разных слов.
    match error {
        // Очередь службы заполнена: файл вернётся в неё следующим кадром.
        SubmitError::QueueFull { .. } => "The media service is busy. The file waits in the queue.",
        // Раздел разбора недоступен: причина названа исполнителем.
        SubmitError::Unsupported(reason) => match reason {
            // Настоящего движка ещё нет.
            UnavailableReason::EngineMissing => "Media analysis needs the media engine (soon).",
            // Исполнитель не реализует разбор.
            UnavailableReason::NotImplemented => "This media service cannot analyze files.",
        },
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
        // Вторая запись того же документа не начинается.
        SaveEvent::AlreadySaving => Some("Saving is already in progress.".to_string()),
        // Писать нечего: документ совпадает с файлом.
        SaveEvent::NothingToSave => Some("No changes to save.".to_string()),
        // Записать прямо сейчас нельзя.
        SaveEvent::SaveUnavailable => {
            Some("The project file cannot be written right now.".to_string())
        }
        // Открытый проект называет файл и, если нужно, число недоступных источников.
        SaveEvent::ProjectOpened {
            path, unresolved, ..
        } => Some(open_notice(path, unresolved.len())),
        // Отказ чтения называет путь и причину.
        SaveEvent::OpenFailed { path, error } => Some(format!(
            "Could not open {}: {}",
            // Путь, по которому читали файл.
            path.display(),
            // Причина отказа словами.
            load_error_text(error)
        )),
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

// Переводим причину отказа чтения файла в короткий текст.
fn load_error_text(
    // Причина отказа чтения.
    error: &LoadError,
) -> String {
    // Не сливаем разные причины в одно общее «не получилось».
    match error {
        // Файл прочитать не удалось: называем вид отказа ввода-вывода.
        LoadError::Read { kind, .. } => read_error_text(*kind).to_string(),
        // Текст файла повреждён: называем место.
        LoadError::Malformed { line, column, .. } => {
            format!("the file is damaged at line {line}, column {column}")
        }
        // Файл принадлежит другому приложению.
        LoadError::NotAProjectFile { .. } => "the file is not an Fasticut project".to_string(),
        // Версия формата новее: подсказываем, что делать.
        LoadError::UnsupportedVersion { found, supported } => {
            format!("the file uses format version {found}, this build reads version {supported}")
        }
        // Значение из файла недопустимо: называем причину модели.
        LoadError::Value(error) => model_value_text(*error).to_string(),
        LoadError::BrokenTable => "the file contains a broken table".to_string(),
        LoadError::BrokenSpeechFix => "the file contains a broken speech correction".to_string(),
        LoadError::UnknownColorProfile { key } => {
            format!("the file uses an unknown color profile “{key}”")
        }
        LoadError::BrokenLut { name } => {
            format!("the color lookup table “{name}” in the file is broken")
        }
        LoadError::BrokenKnob { name } => {
            format!("the file contains a broken effect setting “{name}”")
        }
        LoadError::UnknownShape(name) => {
            format!("the file uses the shape \"{name}\", which this version does not know")
        }
        LoadError::BrokenPath => "the file contains a broken pen path".to_string(),
        LoadError::BrokenTextPart => "the file contains a broken title".to_string(),
        LoadError::BrokenEffectFolder => "the file contains a broken effect folder".to_string(),
        LoadError::BrokenTrackedObject { name } => {
            format!("the file contains a broken track of \"{name}\"")
        }
        LoadError::BrokenFollow { .. } => {
            "the file contains a broken link to a tracked object".to_string()
        }
        LoadError::BrokenMask { .. } => "the file contains an invalid mask".to_string(),
        LoadError::Keyframe(_) => "the file contains an invalid keyframe track".to_string(),
        // Документ не собирается: называем причину сборки.
        LoadError::Restore(error) => restore_error_text(error),
    }
}

// Переводим причину отказа сборки документа в короткий текст.
fn restore_error_text(
    // Причина отказа сборки.
    error: &RestoreError,
) -> String {
    // Разбираем причину по видам.
    match error {
        // Повторяющийся номер объекта.
        RestoreError::DuplicateId { value, .. } => {
            format!("two objects share identifier {value}")
        }
        // Нулевой номер не выдаётся документом.
        RestoreError::ZeroId { .. } => "the file uses a zero identifier".to_string(),
        // Источник не прошёл проверки модели.
        RestoreError::EmptyCompound => "a compound clip has no length".to_string(),
        RestoreError::SourceRejected(error) => model_value_text(*error).to_string(),
        // Клип ссылается на отсутствующий источник или нарушает диапазон.
        RestoreError::ClipRejected(error) => clip_error_text(*error).to_string(),
        // Маркер нарушает правила линейки.
        RestoreError::MarkerRejected(error) => marker_error_text(*error).to_string(),
        // Свободных номеров больше нет.
        RestoreError::IdSpaceExhausted => "the document has no free identifiers".to_string(),
    }
}

// Переводим причину отказа модели в текст для служебной полосы.
//
// Тексты отличаются от разбора файла: там речь о содержимом чужого файла, здесь — о том,
// что пользователь только что сделал. Поэтому формулировка обращена к действию.
fn model_error_text(error: ModelError) -> &'static str {
    // Разбираем причины, которые может вернуть команда.
    match error {
        // Источник без имени: в библиотеке нечего показывать.
        ModelError::EmptyMediaName => "The file name is empty, so the media cannot be shown.",
        // Источник без пути: файл не выбран.
        ModelError::EmptyAssetPath => "The media file has no path.",
        // Нулевая длительность: материал пуст.
        ModelError::ZeroMediaDuration => "The media has no duration.",
        // Повторяющийся идентификатор источника: такого не бывает у новых источников.
        ModelError::DuplicateMediaId => "This media source is already in the project.",
        // Остальные причины у команд источников недостижимы, но описаны честно.
        other => model_value_text(other),
    }
}

// Переводим причину отказа модели в короткий текст.
fn model_value_text(
    // Причина отказа модели.
    error: ModelError,
) -> &'static str {
    // Разбираем причины, которые встречаются в файле проекта.
    match error {
        // Время оказалось нечисловым значением.
        ModelError::NotFiniteTime => "a time value is not a number",
        // Значение времени не помещается в документ.
        ModelError::TimeOutOfRange => "a time value is out of range",
        // Дробь с нулевым знаменателем.
        ModelError::ZeroDivisor => "a fraction has a zero denominator",
        // Интервал начинается до нуля.
        ModelError::RangeBeforeZero => "a range starts before zero",
        // Пустой интервал.
        ModelError::RangeEmpty => "a range is empty",
        // Вырожденный размер кадра.
        ModelError::ZeroFrameSize => "the frame size is zero",
        // Геометрия видео не может принадлежать источнику без видеопотока.
        ModelError::FrameSizeWithoutVideo => "a source frame size requires a video stream",
        // Нулевая частота кадров.
        ModelError::ZeroFrameRate => "the frame rate is zero",
        // Вырожденный звуковой формат.
        ModelError::ZeroAudioFormat => "the audio format is zero",
        // Источник без имени.
        ModelError::EmptyMediaName => "a media source has no name",
        // Источник с пустым путём.
        ModelError::EmptyAssetPath => "a media source has an empty path",
        // Нулевая длительность источника.
        ModelError::ZeroMediaDuration => "a media source has no duration",
        // Источник не объявляет ни одного потока.
        ModelError::EmptyStreams => "a media source has no streams",
        // Повторяющийся идентификатор источника.
        ModelError::DuplicateMediaId => "two media sources share an identifier",
        // Недопустимая скорость клипа.
        ModelError::InvalidSpeed => "a clip speed is not positive",
    }
}

// Переводим вид отказа ввода-вывода в короткий текст.
fn read_error_text(
    // Вид отказа ввода-вывода.
    kind: std::io::ErrorKind,
) -> &'static str {
    // Разбираем виды отказа, которые различимы для пользователя.
    match kind {
        // Файла нет по указанному пути.
        std::io::ErrorKind::NotFound => "the file does not exist",
        // Доступа к файлу или каталогу нет.
        std::io::ErrorKind::PermissionDenied => "access is denied",
        // Путь оказался каталогом.
        std::io::ErrorKind::IsADirectory => "the path is a folder",
        // Остальные отказы описываем общим текстом без выдумывания причины.
        _ => "the file could not be read",
    }
}

// Переводим причину отказа записи файла в короткий текст.
pub(crate) fn write_error_text(
    // Причина отказа записи.
    error: &WriteError,
) -> String {
    // Разбираем причину по видам.
    match error {
        // Документ не удалось превратить в текст файла.
        WriteError::NotSerializable { .. } => "the document cannot be written".to_string(),
        // Запись не удалась: называем вид отказа ввода-вывода.
        WriteError::Write { kind, .. } => read_error_text(*kind).to_string(),
    }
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

/// Для частиц выбрали рисунок, а он ввозится графикой.
pub const DRAWING_FOR_PARTICLES: &str =
    "The drawing is in Graphics now. Put it on the timeline, then choose it here.";

/// Над окном держат файлы из файлового менеджера.
pub const DROP_HINT: &str = "Drop files to import them";

// Системный диалог выбора файла открыт поверх окна.
pub const FILE_DIALOG_TITLE: &str = "Choose a file";
pub const FILE_DIALOG_HINT: &str = "The file dialog is open in its own window.";
pub const FILE_DIALOG_CANCEL: &str = "Cancel";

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

// Объясняем причину отказа при работе с настройками рабочего пространства.
// Компоновка окна не относится к проекту, поэтому и сообщение отдельное.
pub fn workspace_complaint(
    // Причина отказа: чтение, разбор, значение или запись.
    error: &WorkspaceError,
) -> String {
    // Разбираем причину отказа словами.
    match error {
        // Системного каталога настроек нет: компоновку некуда сохранить.
        WorkspaceError::NoLocation => {
            String::from("Layout will not be saved: no system config directory is available.")
        }
        // Файл настроек не удалось прочитать.
        WorkspaceError::Read { path, kind } => {
            // Собираем фразу с путём и видом отказа.
            format!(
                "Layout settings were not read ({}): {}.",
                // Путь печатаем так, как его понимает человек.
                path.display(),
                io_error_text(*kind)
            )
        }
        // Текст файла настроек повреждён: указываем место.
        WorkspaceError::Malformed {
            line,
            column,
            message,
        } => {
            // Собираем фразу с местом остановки разбора.
            format!("Layout settings are damaged at {line}:{column}: {message}.")
        }
        // Версия файла настроек новее, чем понимает приложение.
        WorkspaceError::UnsupportedVersion { found, supported } => {
            // Собираем фразу с обеими версиями.
            format!(
                "Layout settings version {found} is not supported (this build reads {supported})."
            )
        }
        // Значение поля недопустимо.
        WorkspaceError::Value { key } => {
            // Собираем фразу с именем поля.
            format!("Layout settings field {key} has an impossible value.")
        }
        // Настройки не удалось превратить в текст файла.
        WorkspaceError::NotSerializable { message } => {
            // Собираем фразу с пояснением сборщика.
            format!("Layout settings cannot be written: {message}.")
        }
        // Запись не удалась.
        WorkspaceError::Write { path, kind } => {
            // Собираем фразу с путём и видом отказа.
            format!(
                "Layout settings were not saved ({}): {}.",
                // Путь печатаем так, как его понимает человек.
                path.display(),
                io_error_text(*kind)
            )
        }
    }
}

// Объясняем вид отказа ввода-вывода словами, понятными без системных сообщений.
pub fn io_error_text(
    // Вид отказа ввода-вывода.
    kind: std::io::ErrorKind,
) -> &'static str {
    // Разбираем виды отказа, которые встречаются при работе с файлами настроек.
    match kind {
        // Файла или каталога нет.
        std::io::ErrorKind::NotFound => "file not found",
        // Доступ запрещён.
        std::io::ErrorKind::PermissionDenied => "permission denied",
        // Путь оказался каталогом или не тем, чем ожидался.
        std::io::ErrorKind::IsADirectory => "path is a directory",
        // Места на диске нет.
        std::io::ErrorKind::StorageFull => "no space left",
        // Прочие отказы называем обобщённо, но не молчим.
        _ => "input/output error",
    }
}

// Empty-state copy не обещает отсутствующий внешний каталог или настоящий decoder.
pub const LIBRARY_IMPORT_HINT: &str = "Choose videos, photos, audio, or tables";
pub const LIBRARY_EMPTY_CAPABILITIES: &str = "Or drop them here from a file manager.";
pub const TIMELINE_EMPTY_HINT: &str = "Drag material here and start to create";
