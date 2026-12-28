//! Слова о том, почему правка монтажа не вышла.
use crate::{
    editor::CommandError,
    model::{
        error::ModelError,
        marker::MarkerOpError,
        media::MediaOpError,
        project::{ClipOpError, CompoundOpError, PlaceGone, Rule},
        text::TextEditError,
    },
};

/// Правке нужно место упавшего предмета, выправленный кадр или звук, а расчёт до них ещё не дошёл.
const NOT_READY: &str = "This is still being calculated. Try again in a moment.";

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
        CommandError::PlaceGone(gone) => place_gone_text(*gone).to_owned(),
        CommandError::NotReady(_) => NOT_READY.to_owned(),
        CommandError::Broken(breach) => rule_text(breach.rule).to_owned(),
        // Окно показывает жест только открытым, поэтому человек этого не увидит.
        CommandError::NoGesture => "There is nothing being dragged.".to_owned(),
        // Значение документа собрать не удалось: причина приходит от модели.
        CommandError::Model(cause) => model_error_text(*cause).to_string(),
        // Человек сделал одно действие; что внутри оно из частей, ему знать незачем.
        CommandError::Group { cause, .. } => command_error_text(cause),
    }
}

/// Команды прошли, а документ от них стал бы неверным. Словами команд сказано то, что они сами так называют.
const fn rule_text(rule: Rule) -> &'static str {
    match rule {
        Rule::SpotTaken => "Two clips would cover the same spot on the main track.",
        Rule::WrongTrack => clip_error_text(ClipOpError::TrackKindMismatch),
        Rule::LayerOnMainTrack => clip_error_text(ClipOpError::LayerOnMainTrack),
        Rule::MaterialMissing => clip_error_text(ClipOpError::MediaSourceNotFound),
        Rule::MaterialEnded => clip_error_text(ClipOpError::SourceRangeExceedsMedia),
        Rule::KeyOutsideClip => "A keyframe would end up outside its clip.",
        Rule::PathAndAxes => "A clip cannot follow a path and move along separate axes at once.",
        Rule::MotionUnsuited => clip_error_text(ClipOpError::MotionRejected),
        Rule::LinkOnOneTrack => clip_error_text(ClipOpError::LinkSameTrack),
        Rule::TieLost => "A clip would hold on to another one that is gone.",
        Rule::TieCircle => "Clips would hold on to each other in a circle.",
        Rule::ObjectLost => clip_error_text(ClipOpError::ObjectNotFound),
        Rule::TransitionMisplaced => clip_error_text(ClipOpError::TransitionBoundaryInvalid),
        Rule::MarkersTogether => marker_error_text(MarkerOpError::DuplicateInFrame),
        Rule::MarkerBeforeStart => marker_error_text(MarkerOpError::NegativeTime),
        Rule::CompoundInItself => clip_error_text(ClipOpError::CompoundIntoItself),
        Rule::CompoundEmpty => clip_error_text(ClipOpError::CompoundNotFound),
        Rule::LookAstray => clip_error_text(ClipOpError::LookNotFound),
        Rule::FolderTorn => "A folder of effects would be torn apart.",
        Rule::TooManyMarks => "A clip would hold more pins, zones or forces than it can.",
        Rule::NotANumber | Rule::ClipsOutOfOrder | Rule::NumberTwice | Rule::NumberNotIssued => {
            "This edit would damage the project, so nothing was changed."
        }
    }
}

// Переводим причину отказа команды клипов в короткий текст.
//
// Предпросмотр переноса показывает ту же причину, что и служебная полоса, поэтому второй словарь не
// заводится.
pub const fn clip_error_text(error: ClipOpError) -> &'static str {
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
        ClipOpError::InstrumentNotFound => "That instrument no longer exists.",
        ClipOpError::PatternNotFound => "That pattern no longer exists.",
        ClipOpError::NoteNotFound => "That note no longer exists.",
        ClipOpError::InstrumentExpected => "Select an instrument clip to do that.",
        ClipOpError::NotesExpected => {
            "This instrument answers hits. Switch it back to notes to do that."
        }
        ClipOpError::NoteRejected => "A note like that cannot be played.",
        ClipOpError::PatternLengthRejected => "A pattern cannot be that short.",
        ClipOpError::HitsRejected => {
            "Nothing hits anything there: choose clips that take part in physics."
        }
        ClipOpError::KnobValueRejected { .. } => "That value does not suit this setting.",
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
        ClipOpError::EffectKnobNotFound { .. } => "This effect has no such control.",
        ClipOpError::LutExpected => "That effect is not a color table.",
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
        MediaOpError::SourceInUse => "This media is used on the timeline. Remove its clips first.",
        // Пустой путь не может быть новой привязкой: источник остался без изменения.
        MediaOpError::EmptyAssetPath => "Choose a non-empty file path before relinking media.",
        MediaOpError::NoPicture => "A sound file has no color profile.",
    }
}

// Переводим причину отказа команды маркеров в короткий текст.
pub(super) const fn marker_error_text(error: MarkerOpError) -> &'static str {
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

/// Правили или открывали то, чего в проекте уже нет.
pub const fn place_gone_text(gone: PlaceGone) -> &'static str {
    match gone {
        PlaceGone::Sequence(_) => compound_error_text(CompoundOpError::NotFound),
        PlaceGone::Look(_) => clip_error_text(ClipOpError::LookNotFound),
        PlaceGone::Format(_) => clip_error_text(ClipOpError::FormatNotFound),
    }
}

pub const fn compound_error_text(error: CompoundOpError) -> &'static str {
    match error {
        CompoundOpError::NotFound => "This compound clip no longer exists.",
        CompoundOpError::InUse => "Remove this compound clip from the timelines first.",
        CompoundOpError::IsOpen => "Leave this compound clip before deleting it.",
        CompoundOpError::EmptyName => "A compound clip needs a name.",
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
pub(super) fn model_value_text(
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
