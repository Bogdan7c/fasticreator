//! Отказы документа: у каждой причины своё постоянное имя, объект, поле входа и числа.
//!
//! Разборы исчерпывающие: новая причина документа не соберётся, пока у неё не будет имени на проводе.
use crate::{
    fault::Fault,
    reads::{gone, object_in},
    reasons,
    report::name_of_sequence,
    wire::{Wire, time::Moment},
};
use document::{
    editor::{CommandError, GestureError, HistoryError},
    model::{
        error::ModelError,
        ids::{ClipId, IdKind, NumbersTaken, TrackId},
        keyframe::KeyframeError,
        knowledge::Question,
        marker::{MAX_MARKER_NAME_CHARS, MarkerOpError},
        media::MediaOpError,
        project::{ClipOpError, CompoundOpError, PlaceGone, Project, restore::RestoreError},
        text::TextEditError,
    },
    project_file::LoadError,
};
use protocol::{FormatId, LookId, ObjectId, ObjectKind, RefusalCode};
use serde_json::{Value, json};

/// Вход команды, в котором ищут виноватое поле, и документ, каким его застала команда.
#[derive(Clone, Copy)]
pub(crate) struct Scene<'a> {
    pub input: &'a Value,
    pub project: &'a Project,
}

/// Отказ команды документа.
pub(crate) fn fault_of_command(error: &CommandError, scene: Scene<'_>) -> Fault {
    match error {
        CommandError::Clip(error) => blamed(fault_of_clip(*error), scene),
        CommandError::Marker(error) => blamed(fault_of_marker(*error), scene),
        CommandError::Media(error) => blamed(fault_of_media(*error), scene),
        CommandError::Compound(error) => blamed(fault_of_compound(*error), scene),
        CommandError::Model(error) => blamed(fault_of_model(*error), scene),
        CommandError::PlaceGone(gone) => fault_of_place(*gone),
        CommandError::NotReady(questions) => fault_of_waiting(questions),
        CommandError::Group { part, cause } => {
            let inner = scene.input.get(NESTED).and_then(|parts| parts.get(*part));
            let inner = inner.and_then(|command| command.get(INPUT));
            let fault = match inner {
                Some(input) => fault_of_command(cause, Scene { input, ..scene }).inside(INPUT),
                None => fault_of_command(cause, scene),
            };
            fault.at_item(*part).inside(NESTED)
        }
    }
}

/// Поле группы, в котором лежат её команды.
const NESTED: &str = "commands";
const INPUT: &str = "input";

const fn missing(reason: &'static str) -> Fault {
    Fault::with_code(RefusalCode::NotFound, reason)
}

const fn forbidden_here(reason: &'static str) -> Fault {
    Fault::with_code(RefusalCode::NotAllowedHere, reason)
}

const fn out_of_range(reason: &'static str) -> Fault {
    Fault::with_code(RefusalCode::OutOfRange, reason)
}

pub(crate) fn fault_of_clip(error: ClipOpError) -> Fault {
    use ClipOpError as E;
    match error {
        E::TrackNotFound => missing(reasons::TRACK_NOT_FOUND),
        E::ClipNotFound => missing(reasons::CLIP_NOT_FOUND),
        E::ClipboardEmpty => forbidden_here(reasons::CLIPBOARD_EMPTY),
        E::NoEffectsCopied => forbidden_here(reasons::CLIPBOARD_NO_EFFECTS),
        E::TimelineOutOfRange => out_of_range(reasons::TIME_OUT_OF_RANGE),
        E::TrackLocked => forbidden_here(reasons::TRACK_LOCKED),
        E::MediaSourceNotFound => missing(reasons::MEDIA_NOT_FOUND),
        E::SourceRangeExceedsMedia => out_of_range(reasons::MEDIA_TOO_SHORT),
        E::NegativeSourceStart => out_of_range(reasons::CLIP_SOURCE_BEFORE_START),
        E::SplitPointOutsideClip => out_of_range(reasons::CLIP_SPLIT_OUTSIDE),
        E::TrackKindMismatch => forbidden_here(reasons::TRACK_WRONG_KIND),
        E::StreamNotInSource => missing(reasons::MEDIA_HAS_NO_STREAM),
        E::SpotTaken { by } => {
            let by = ObjectId::Clip(by.value());
            forbidden_here(reasons::SPOT_TAKEN).with("by", by.to_string())
        }
        E::TrimPointOutsideClip => out_of_range(reasons::CLIP_TRIM_OUTSIDE),
        E::CompoundNotFound => missing(reasons::COMPOUND_NOT_FOUND),
        E::LookNotFound => missing(reasons::LOOK_NOT_FOUND),
        E::FormatNotFound => missing(reasons::FORMAT_NOT_FOUND),
        E::LooksDiffer => forbidden_here(reasons::LOOKS_DIFFER),
        E::OutsideKnobNotFound => missing(reasons::OUTSIDE_KNOB_NOT_FOUND),
        E::CompoundIntoItself => forbidden_here(reasons::COMPOUND_INTO_ITSELF),
        E::CompoundExpected => forbidden_here(reasons::CLIP_NOT_COMPOUND),
        E::CompoundRetimed => forbidden_here(reasons::COMPOUND_RETIMED),
        E::TooShortForSpeed => out_of_range(reasons::CLIP_TOO_SHORT),
        E::NegativeTimelineStart => out_of_range(reasons::TIME_NEGATIVE),
        E::LinkNeedsTwoClips => forbidden_here(reasons::LINK_NEEDS_TWO),
        E::LinkSameTrack => forbidden_here(reasons::LINK_SAME_TRACK),
        E::NoGapHere => missing(reasons::GAP_NOT_HERE),
        E::NothingCutHere => missing(reasons::CUT_NOT_HERE),
        E::NothingInRange => missing(reasons::RANGE_NOTHING_TO_CUT),
        E::ClipsNotAdjacent => forbidden_here(reasons::CLIPS_NOT_ADJACENT),
        E::NothingToSlip => forbidden_here(reasons::CLIP_NOTHING_TO_SLIP),
        E::NoRoomToTrim => out_of_range(reasons::CLIP_NO_ROOM_TO_TRIM),
        E::LinkedTrimUnsupported => forbidden_here(reasons::LINK_TRIM_UNSUPPORTED),
        E::LinkedTrackLocked => forbidden_here(reasons::LINK_TRACK_LOCKED),
        E::TextContentExpected => forbidden_here(reasons::CLIP_NOT_TEXT),
        E::ShapeExpected => forbidden_here(reasons::CLIP_NOT_SHAPE),
        E::ShapeUnrelated => forbidden_here(reasons::SHAPE_UNRELATED),
        E::ParentRejected => forbidden_here(reasons::PARENT_REJECTED),
        E::MatteRejected => forbidden_here(reasons::MATTE_REJECTED),
        E::PinRejected => forbidden_here(reasons::PIN_REJECTED),
        E::CopiesRejected => forbidden_here(reasons::COPIES_REJECTED),
        E::PhysicsRejected => forbidden_here(reasons::PHYSICS_REJECTED),
        E::GuideRejected => forbidden_here(reasons::COPIES_GUIDE_REJECTED),
        E::TooManyZones => out_of_range(reasons::COPIES_TOO_MANY_ZONES),
        E::NoParticles => missing(reasons::PARTICLES_ABSENT),
        E::ParticleClipRejected => forbidden_here(reasons::PARTICLES_CLIP_REJECTED),
        E::TooManyForces => {
            let most = document::model::simulation::MOST_FORCES;
            out_of_range(reasons::PARTICLES_TOO_MANY_FORCES).with("most", most)
        }
        E::NothingToGroup => forbidden_here(reasons::GROUP_NOTHING_VISIBLE),
        E::GroupExpected => forbidden_here(reasons::CLIP_NOT_GROUP),
        E::Text(TextEditError::WrongRange) => out_of_range(reasons::TEXT_RANGE_WRONG),
        E::Text(TextEditError::NotFiniteValue) => Fault::new(reasons::VALUE_NOT_FINITE),
        E::NothingBeneathLayer => forbidden_here(reasons::LAYER_NOTHING_BENEATH),
        E::LayerOnMainTrack => forbidden_here(reasons::LAYER_ON_MAIN_TRACK),
        E::EffectUnsupportedForClip => forbidden_here(reasons::EFFECT_UNSUPPORTED),
        E::MaskNotFound => missing(reasons::MASK_NOT_FOUND),
        E::MotionNotFound => missing(reasons::MOTION_NOT_FOUND),
        E::MotionRejected => forbidden_here(reasons::MOTION_REJECTED),
        E::LeadRejected => forbidden_here(reasons::LEAD_REJECTED),
        E::FormulaRejected => forbidden_here(reasons::FORMULA_REJECTED),
        E::ObjectNotFound => missing(reasons::TRACKED_OBJECT_NOT_FOUND),
        E::ChartHasNoNumbers => forbidden_here(reasons::CHART_NO_NUMBERS),
        E::TableNotFound => missing(reasons::TABLE_NOT_FOUND),
        E::TableFollowsFile => forbidden_here(reasons::TABLE_FOLLOWS_FILE),
        E::TableFull => out_of_range(reasons::TABLE_FULL),
        E::FollowRejected => forbidden_here(reasons::FOLLOW_REJECTED),
        E::MaskTargetMismatch => forbidden_here(reasons::MASK_NEEDS_PICTURE),
        E::MaskShapeRejected => forbidden_here(reasons::MASK_SHAPE_WRONG),
        E::EffectNotFound { effect } => {
            missing(reasons::EFFECT_NOT_FOUND).about(ObjectId::Effect(effect.value()))
        }
        E::EffectKnobNotFound { knob } => {
            missing(reasons::EFFECT_KNOB_NOT_FOUND).with("knob", knob.as_str())
        }
        E::LutExpected => forbidden_here(reasons::LUT_EXPECTED),
        E::EffectPlacementNotFound { effect } => {
            missing(reasons::EFFECT_PLACE_NOT_FOUND).about(ObjectId::Effect(effect.value()))
        }
        E::EffectFolderNotFound => missing(reasons::EFFECT_FOLDER_NOT_FOUND),
        E::TransitionNotFound { transition } => {
            missing(reasons::TRANSITION_NOT_FOUND).about(ObjectId::Transition(transition.value()))
        }
        E::TransitionBoundaryInvalid => forbidden_here(reasons::TRANSITION_JOINT_WRONG),
        E::TransitionPlaceTaken => forbidden_here(reasons::TRANSITION_PLACE_TAKEN),
        E::TransitionKindInvalid => forbidden_here(reasons::TRANSITION_KIND_WRONG),
        E::TransitionDurationUnavailable => out_of_range(reasons::TRANSITION_NO_MATERIAL),
        E::Keyframe(error) => fault_of_keyframe(error),
    }
}

pub(crate) const fn fault_of_keyframe(error: KeyframeError) -> Fault {
    match error {
        KeyframeError::NegativeTime => out_of_range(reasons::TIME_NEGATIVE),
        KeyframeError::PositionTaken => forbidden_here(reasons::KEY_PLACE_TAKEN),
        KeyframeError::KeyNotFound => missing(reasons::KEY_NOT_FOUND),
        KeyframeError::OutsideClip => out_of_range(reasons::KEY_OUTSIDE_CLIP),
        KeyframeError::NotFiniteValue => Fault::new(reasons::VALUE_NOT_FINITE),
        KeyframeError::ParameterNotAnimated => forbidden_here(reasons::KNOB_NOT_ANIMATED),
    }
}

pub(crate) const fn fault_of_model(error: ModelError) -> Fault {
    match error {
        ModelError::NotFiniteTime | ModelError::ZeroDivisor => {
            Fault::new(reasons::VALUE_NOT_FINITE)
        }
        ModelError::TimeOutOfRange => out_of_range(reasons::TIME_OUT_OF_RANGE),
        ModelError::RangeBeforeZero => out_of_range(reasons::TIME_NEGATIVE),
        ModelError::RangeEmpty => out_of_range(reasons::RANGE_EMPTY),
        ModelError::ZeroFrameSize => out_of_range(reasons::FRAME_SIZE_ZERO),
        ModelError::ZeroFrameRate => out_of_range(reasons::FRAME_RATE_ZERO),
        ModelError::ZeroAudioFormat => out_of_range(reasons::AUDIO_FORMAT_ZERO),
        ModelError::EmptyMediaName => Fault::new(reasons::MEDIA_NAME_EMPTY),
        ModelError::EmptyAssetPath => Fault::new(reasons::MEDIA_PATH_EMPTY),
        ModelError::ZeroMediaDuration => out_of_range(reasons::MEDIA_HAS_NO_LENGTH),
        ModelError::EmptyStreams => Fault::new(reasons::MEDIA_HAS_NO_STREAMS),
        ModelError::FrameSizeWithoutVideo => Fault::new(reasons::MEDIA_FRAME_WITHOUT_PICTURE),
        ModelError::DuplicateMediaId => forbidden_here(reasons::MEDIA_NUMBER_TAKEN),
        ModelError::InvalidSpeed => out_of_range(reasons::SPEED_WRONG),
    }
}

const fn fault_of_media(error: MediaOpError) -> Fault {
    match error {
        MediaOpError::SourceNotFound => missing(reasons::MEDIA_NOT_FOUND),
        MediaOpError::SourceInUse => forbidden_here(reasons::MEDIA_IN_USE),
        MediaOpError::EmptyAssetPath => Fault::new(reasons::MEDIA_PATH_EMPTY),
        MediaOpError::NoPicture => forbidden_here(reasons::MEDIA_HAS_NO_PICTURE),
    }
}

fn fault_of_marker(error: MarkerOpError) -> Fault {
    match error {
        MarkerOpError::MarkerNotFound => missing(reasons::MARKER_NOT_FOUND),
        MarkerOpError::DuplicateInFrame => forbidden_here(reasons::MARKER_FRAME_TAKEN),
        MarkerOpError::NegativeTime => out_of_range(reasons::TIME_NEGATIVE),
        MarkerOpError::NameTooLong => {
            out_of_range(reasons::MARKER_NAME_TOO_LONG).with("most", MAX_MARKER_NAME_CHARS)
        }
    }
}

const fn fault_of_compound(error: CompoundOpError) -> Fault {
    match error {
        CompoundOpError::NotFound => missing(reasons::COMPOUND_NOT_FOUND),
        CompoundOpError::InUse => forbidden_here(reasons::COMPOUND_IN_USE),
        CompoundOpError::IsOpen => forbidden_here(reasons::COMPOUND_IS_OPEN),
        CompoundOpError::EmptyName => Fault::new(reasons::COMPOUND_NAME_EMPTY),
    }
}

/// Места правки больше нет.
pub fn fault_of_place(gone: PlaceGone) -> Fault {
    let named = |name: &property::Id| name.as_str().to_owned();
    match gone {
        PlaceGone::Sequence(sequence) => {
            missing(reasons::SEQUENCE_GONE).about(name_of_sequence(sequence))
        }
        PlaceGone::Look(look) => match LookId::new(named(&look)) {
            Ok(look) => missing(reasons::LOOK_GONE).with("look", look.as_str()),
            Err(_) => missing(reasons::LOOK_GONE),
        },
        PlaceGone::Format(format) => match FormatId::new(named(&format)) {
            Ok(format) => missing(reasons::FORMAT_GONE).about(ObjectId::Format(format)),
            Err(_) => missing(reasons::FORMAT_GONE),
        },
    }
}

/// Правке не хватило ответа службы.
pub fn fault_of_waiting(questions: &[Question]) -> Fault {
    let questions = questions.iter().map(|question| match question {
        Question::Fall { clip, at } => json!({
            "about": "physics",
            "clip": ObjectId::Clip(clip.value()).to_string(),
            "at": Moment::write(at),
        }),
        Question::Camera { source, .. } => json!({
            "about": "camera",
            "media": ObjectId::Media(source.value()).to_string(),
        }),
        Question::Sound(_) => json!({ "about": "sound" }),
    });
    let fault = Fault::with_code(RefusalCode::NotReady, reasons::ANSWER_NOT_READY);
    fault.with("waiting_for", questions.collect::<Vec<_>>())
}

/// Отмена и повтор не идут, пока идёт жест.
pub const fn fault_of_history(error: HistoryError) -> Fault {
    match error {
        HistoryError::GestureOpen => forbidden_here(reasons::GESTURE_OPEN),
    }
}

pub const fn fault_of_gesture(error: GestureError) -> Fault {
    match error {
        GestureError::AlreadyOpen => Fault::with_code(RefusalCode::Busy, reasons::GESTURE_OPEN),
    }
}

pub const fn fault_of_numbers(_: NumbersTaken) -> Fault {
    Fault::with_code(RefusalCode::Conflict, reasons::NUMBERS_TAKEN)
}

/// Запись в формате проекта не прочиталась. Слова загрузчика едут подробностью: у файла своих причин много, а клиенту
/// важны две — «испорчено» и «новее программы».
pub(crate) fn fault_of_load(error: &LoadError) -> Fault {
    let broken = |what: &'static str| Fault::new(reasons::RECORD_BROKEN).with("what", what);
    match error {
        LoadError::UnsupportedVersion { found, supported } if found > supported => {
            Fault::with_code(RefusalCode::Incompatible, reasons::RECORD_TOO_NEW)
                .with("found", *found)
                .with("supported", *supported)
        }
        LoadError::UnsupportedVersion { .. } | LoadError::NotAProjectFile { .. } => {
            broken("format")
        }
        LoadError::Malformed { message, .. } => broken("text").with("why", message.as_str()),
        LoadError::BrokenMask { mask } => broken("mask").about(ObjectId::Mask(*mask)),
        LoadError::BrokenEffectFolder => broken("effect_folder"),
        LoadError::UnknownColorProfile { key } => broken("color_profile").with("got", key.as_str()),
        LoadError::BrokenLut { name } => broken("lut").with("got", name.as_str()),
        LoadError::BrokenKnob { name } => broken("knob").with("got", name.as_str()),
        LoadError::UnknownShape(name) => broken("shape").with("got", name.as_str()),
        LoadError::BrokenPath => broken("path"),
        LoadError::BrokenTextPart => broken("text_part"),
        LoadError::BrokenSpeechFix => broken("speech_fix"),
        LoadError::BrokenTable => broken("table"),
        LoadError::BrokenTrackedObject { name } => {
            broken("tracked_object").with("got", name.as_str())
        }
        LoadError::BrokenFollow { object } => {
            broken("follow").about(ObjectId::TrackedObject(*object))
        }
        LoadError::Read { .. } => Fault::with_code(RefusalCode::Failed, reasons::RECORD_BROKEN),
        LoadError::Value(error) => because(broken("value"), &fault_of_model(*error)),
        LoadError::Keyframe(error) => because(broken("keys"), &fault_of_keyframe(*error)),
        LoadError::Restore(error) => fault_of_restore(*error),
    }
}

fn because(fault: Fault, inner: &Fault) -> Fault {
    fault.with("why", inner.reason())
}

fn fault_of_restore(error: RestoreError) -> Fault {
    let broken = |what: &'static str| Fault::new(reasons::RECORD_BROKEN).with("what", what);
    match error {
        RestoreError::ZeroId { kind } => broken("zero_number").with("kind", word_of(kind)),
        RestoreError::DuplicateId { kind, value } => broken("repeated_number")
            .with("kind", word_of(kind))
            .with("number", value),
        RestoreError::EmptyCompound => broken("empty_compound"),
        RestoreError::SourceRejected(error) => because(broken("media"), &fault_of_model(error)),
        RestoreError::ClipRejected(error) => because(broken("clip"), &fault_of_clip(error)),
        RestoreError::MarkerRejected(error) => because(broken("marker"), &fault_of_marker(error)),
        RestoreError::IdSpaceExhausted => broken("numbers_exhausted"),
    }
}

const fn word_of(kind: IdKind) -> &'static str {
    match kind {
        IdKind::MediaSource => ObjectKind::Media.word(),
        IdKind::Track => ObjectKind::Track.word(),
        IdKind::Clip => ObjectKind::Clip.word(),
        IdKind::Marker => ObjectKind::Marker.word(),
        IdKind::LinkGroup => ObjectKind::LinkGroup.word(),
        IdKind::Effect => ObjectKind::Effect.word(),
        IdKind::EffectFolder => ObjectKind::EffectFolder.word(),
        IdKind::SharedEffect => ObjectKind::SharedEffect.word(),
        IdKind::Mask => ObjectKind::Mask.word(),
        IdKind::Transition => ObjectKind::Transition.word(),
        IdKind::Motion => ObjectKind::Motion.word(),
        IdKind::Compound => ObjectKind::Compound.word(),
        IdKind::TrackedObject => ObjectKind::TrackedObject.word(),
        IdKind::Table => ObjectKind::Table.word(),
    }
}

/// Находит во входе команды то, о чём отказ: команды документа называют причину, но не поле.
fn blamed(fault: Fault, scene: Scene<'_>) -> Fault {
    let references = references(scene.input);
    let guilty = |fits: &dyn Fn(&ObjectId) -> bool| {
        let mut references = references.iter();
        references.find(|(_, object)| fits(object)).cloned()
    };
    let is_gone = |object: &ObjectId| !exists(object, scene.project);
    let reason = fault.reason();
    let kind = reason.split_once('.').map(|(kind, _)| kind);
    let own_kind = |object: &ObjectId| Some(object.kind().word()) == kind;
    let found = if fault.is_about_something() {
        // Документ сам назвал виноватого: осталось найти, где его назвала команда.
        guilty(&|object| fault.is_about(object))
    } else if reason.ends_with(".not_found") {
        guilty(&|object| own_kind(object) && is_gone(object)).or_else(|| guilty(&own_kind))
    } else if reason == reasons::TRACK_LOCKED || reason == reasons::LINK_TRACK_LOCKED {
        guilty(&|object| lock_of(object, scene.project).is_some())
    } else {
        None
    };
    match found {
        Some((path, object)) => {
            let about = lock_of(&object, scene.project).filter(|_| reason == reasons::TRACK_LOCKED);
            let fault = if fault.is_about_something() {
                fault
            } else {
                fault.about(about.unwrap_or(object))
            };
            fault.at_path(&path)
        }
        None => in_usual_field(fault, scene),
    }
}

/// Поле, в котором обычно лежит причина с таким именем.
fn in_usual_field(fault: Fault, scene: Scene<'_>) -> Fault {
    let fields: &[&str] = match fault.reason() {
        reasons::KEY_NOT_FOUND
        | reasons::KEY_PLACE_TAKEN
        | reasons::KEY_OUTSIDE_CLIP
        | reasons::TIME_NEGATIVE
        | reasons::TIME_OUT_OF_RANGE
        | reasons::GAP_NOT_HERE
        | reasons::MARKER_FRAME_TAKEN
        | reasons::CLIP_SPLIT_OUTSIDE
        | reasons::CLIP_TRIM_OUTSIDE => &["at", "start", "by", "timeline"],
        reasons::KNOB_NOT_ANIMATED | reasons::EFFECT_KNOB_NOT_FOUND => &["knob", "values"],
        reasons::OUTSIDE_KNOB_NOT_FOUND => &["knob", "socket", "values"],
        reasons::TABLE_FULL => &["cells"],
        reasons::MARKER_NAME_TOO_LONG | reasons::COMPOUND_NAME_EMPTY => &["name"],
        reasons::MEDIA_PATH_EMPTY => &["path"],
        reasons::SPOT_TAKEN => &["start", "timeline", "to", "at"],
        reasons::MEDIA_TOO_SHORT => &["timeline", "source_start", "at", "speed"],
        reasons::TEXT_RANGE_WRONG => &["range"],
        reasons::FORMULA_REJECTED | reasons::LEAD_REJECTED => &["lead"],
        reasons::TRANSITION_JOINT_WRONG | reasons::TRANSITION_PLACE_TAKEN => &["joint"],
        reasons::TRANSITION_KIND_WRONG | reasons::EFFECT_UNSUPPORTED => &["effect", "kind"],
        reasons::TRANSITION_NO_MATERIAL => &["duration"],
        reasons::MOTION_REJECTED => &["motion", "kind"],
        reasons::RANGE_NOTHING_TO_CUT => &["ranges"],
        reasons::CLIP_NO_ROOM_TO_TRIM => &["by", "at"],
        _ => &[],
    };
    let mut fields = fields.iter();
    let field = fields.find(|field| scene.input.get(field).is_some());
    let fault = match field {
        Some(field) => fault.inside(field),
        None => fault,
    };
    // Отказ о том, чего команда сама не назвала, всё равно относится к её клипу.
    match only_clip(scene.input) {
        Some(clip) if !fault.is_about_something() => with_numbers(fault.about(clip), scene),
        _ => fault,
    }
}

/// Клип, который правит команда. Из нескольких виноватого не угадать.
fn only_clip(input: &Value) -> Option<ObjectId> {
    let several = input.get("clips").and_then(Value::as_array);
    let only = several.and_then(|clips| match clips.as_slice() {
        [only] => Some(only),
        _ => None,
    });
    let name = input.get("clip").or(only)?.as_str()?;
    name.parse().ok()
}

/// Моменты без чисел бесполезны: клиент должен видеть, в какой отрезок надо попасть.
fn with_numbers(fault: Fault, scene: Scene<'_>) -> Fault {
    let is_about_time = matches!(
        fault.reason(),
        reasons::KEY_OUTSIDE_CLIP
            | reasons::CLIP_SPLIT_OUTSIDE
            | reasons::CLIP_TRIM_OUTSIDE
            | reasons::MEDIA_TOO_SHORT
    );
    let clip = only_clip(scene.input).filter(|_| is_about_time);
    let Some(ObjectId::Clip(number)) = clip else {
        return fault;
    };
    let Some(clip) = scene.project.clip(ClipId::from_value(number)) else {
        return fault;
    };
    let moment = |time| Moment::write(&time);
    fault
        .with("clip_start", moment(clip.start()).0)
        .with("clip_end", moment(clip.end()).0)
}

/// Все имена объектов входа и поля, в которых они лежат, по порядку.
pub(crate) fn references(input: &Value) -> Vec<(Vec<String>, ObjectId)> {
    fn walk(value: &Value, path: &mut Vec<String>, found: &mut Vec<(Vec<String>, ObjectId)>) {
        match value {
            Value::String(text) => {
                if let Ok(object) = text.parse::<ObjectId>() {
                    found.push((path.clone(), object));
                }
            }
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    path.push(format!("[{index}]"));
                    walk(item, path, found);
                    path.pop();
                }
            }
            Value::Object(fields) => {
                for (name, field) in fields {
                    path.push(name.clone());
                    walk(field, path, found);
                    path.pop();
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    let mut found = Vec::new();
    walk(input, &mut Vec::new(), &mut found);
    found
}

/// Объект, которого просили, но нет нигде в проекте. Часть правок такое молча пропускает: из окна чужой номер прийти не
/// может, а клиенту со стороны молчание — ложное «готово».
pub(crate) fn absent_in(input: &Value, project: &Project) -> Option<Fault> {
    let mut references = references(input).into_iter();
    let (path, object) = references.find(|(_, object)| !exists_anywhere(object, project))?;
    Some(gone(&object).at_path(&path))
}

/// Есть ли объект в открытом монтаже или на полках проекта.
fn exists(object: &ObjectId, project: &Project) -> bool {
    object_in(project, object).is_some()
}

/// Клипы и дорожки называют и внутри графики: какой вид их забыл, какой клип внутри держит ручку.
pub(crate) fn exists_anywhere(object: &ObjectId, project: &Project) -> bool {
    let inside = match object {
        ObjectId::Clip(number) => {
            let mut clips = project.clips_everywhere();
            clips.any(|clip| clip.id().value() == *number)
        }
        ObjectId::Track(number) => {
            let mut montages = project.sequences();
            montages.any(|(_, montage)| {
                let mut tracks = montage.tracks().iter();
                tracks.any(|track| track.id().value() == *number)
            })
        }
        _ => false,
    };
    inside || exists(object, project)
}

/// Запертая дорожка, на которую ссылается объект: его собственная или та, где лежит связанный с ним клип.
fn lock_of(object: &ObjectId, project: &Project) -> Option<ObjectId> {
    let tracks: Vec<_> = match object {
        ObjectId::Track(number) => vec![project.track(TrackId::from_value(*number))],
        ObjectId::Clip(number) => {
            let clip = ClipId::from_value(*number);
            let linked = project.linked_partners(clip).into_iter();
            let clips = std::iter::once(clip).chain(linked);
            clips.map(|clip| project.track_of_clip(clip)).collect()
        }
        _ => Vec::new(),
    };
    let mut tracks = tracks.into_iter().flatten();
    let locked = tracks.find(|track| track.locked())?;
    Some(ObjectId::Track(locked.id().value()))
}
