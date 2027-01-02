//! Отказы документа: у каждой причины своё постоянное имя, объект, поле входа и числа.
//!
//! Разборы исчерпывающие: новая причина документа не соберётся, пока у неё не будет имени на проводе.
use crate::{
    blame::{Scene, blamed},
    fault::Fault,
    reasons,
    report::{name_of_sequence, object_name},
    wire::{
        Wire,
        time::{Moment, text_of},
    },
};
use document::{
    editor::{CommandError, EditorCommand, GestureError, HistoryError},
    model::{
        error::ModelError,
        ids::{IdKind, NumbersTaken},
        keyframe::KeyframeError,
        knowledge::Question,
        marker::MarkerOpError,
        media::MediaOpError,
        project::{Breach, ClipOpError, CompoundOpError, PlaceGone, restore::RestoreError},
        text::TextEditError,
    },
    project_file::LoadError,
};
use protocol::{FormatId, LookId, ObjectId, ObjectKind, RefusalCode};
use serde_json::json;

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
        CommandError::Broken(breach) => blamed(fault_of_breach(breach), scene),
        CommandError::NoGesture => forbidden_here(reasons::GESTURE_ABSENT),
        CommandError::Group { part, cause } => {
            let input = scene.input.get(NESTED).and_then(|parts| parts.get(*part));
            let input = input.and_then(|command| command.get(INPUT));
            let command = match scene.command {
                EditorCommand::Group(commands) => commands.get(*part),
                _ => None,
            };
            let fault = match command.zip(input) {
                Some((command, input)) => {
                    let scene = Scene {
                        command,
                        input,
                        ..scene
                    };
                    fault_of_command(cause, scene).inside(INPUT)
                }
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
        E::TimelineOutOfRange => beyond_end(),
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
        E::NegativeTimelineStart => before_start(),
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
        E::TooManyForces => out_of_range(reasons::PARTICLES_TOO_MANY_FORCES),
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
        E::InstrumentNotFound => missing(reasons::INSTRUMENT_NOT_FOUND),
        E::PatternNotFound => missing(reasons::PATTERN_NOT_FOUND),
        E::NoteNotFound => missing(reasons::NOTE_NOT_FOUND),
        E::InstrumentExpected => forbidden_here(reasons::CLIP_NOT_INSTRUMENT),
        E::NotesExpected => forbidden_here(reasons::CLIP_PLAYS_HITS),
        E::NoteRejected => out_of_range(reasons::NOTE_REJECTED),
        E::PatternLengthRejected => out_of_range(reasons::PATTERN_LENGTH_WRONG),
        E::HitsRejected => forbidden_here(reasons::HITS_REJECTED),
        E::KnobValueRejected { knob } => {
            Fault::new(reasons::KNOB_VALUE_WRONG).inside(knob.as_str())
        }
        E::TableFollowsFile => forbidden_here(reasons::TABLE_FOLLOWS_FILE),
        E::TableFull => out_of_range(reasons::TABLE_FULL),
        E::FollowRejected => forbidden_here(reasons::FOLLOW_REJECTED),
        E::MaskTargetMismatch => forbidden_here(reasons::MASK_NEEDS_PICTURE),
        E::MaskShapeRejected => forbidden_here(reasons::MASK_SHAPE_WRONG),
        E::EffectNotFound { effect } => {
            missing(reasons::EFFECT_NOT_FOUND).about(ObjectId::Effect(effect.value()))
        }
        E::EffectKnobNotFound { knob } => {
            Fault::new(reasons::KNOB_UNKNOWN).with("got", knob.as_str())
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

/// Момент раньше начала.
pub(crate) fn before_start() -> Fault {
    out_of_range(reasons::TIME_NEGATIVE).with("least", text_of(0))
}

/// Отрезок без длины.
pub(crate) fn empty_range() -> Fault {
    out_of_range(reasons::RANGE_EMPTY).with("above", text_of(0))
}

/// Момент за концом таймлайна.
fn beyond_end() -> Fault {
    out_of_range(reasons::TIME_OUT_OF_RANGE).with("most", text_of(i64::MAX))
}

pub(crate) fn fault_of_keyframe(error: KeyframeError) -> Fault {
    match error {
        KeyframeError::NegativeTime => before_start(),
        KeyframeError::PositionTaken => forbidden_here(reasons::KEY_PLACE_TAKEN),
        KeyframeError::KeyNotFound => missing(reasons::KEY_NOT_FOUND),
        KeyframeError::OutsideClip => out_of_range(reasons::KEY_OUTSIDE_CLIP),
        KeyframeError::NotFiniteValue => Fault::new(reasons::VALUE_NOT_FINITE),
        KeyframeError::ParameterNotAnimated => forbidden_here(reasons::KNOB_NOT_ANIMATED),
    }
}

pub(crate) fn fault_of_model(error: ModelError) -> Fault {
    match error {
        ModelError::NotFiniteTime | ModelError::ZeroDivisor => {
            Fault::new(reasons::VALUE_NOT_FINITE)
        }
        ModelError::TimeOutOfRange => beyond_end(),
        ModelError::RangeBeforeZero => before_start(),
        ModelError::RangeEmpty => empty_range(),
        ModelError::ZeroFrameSize => out_of_range(reasons::FRAME_SIZE_ZERO).with("least", 1),
        ModelError::ZeroFrameRate => out_of_range(reasons::FRAME_RATE_ZERO).with("above", 0),
        ModelError::ZeroAudioFormat => out_of_range(reasons::AUDIO_FORMAT_ZERO).with("least", 1),
        ModelError::EmptyMediaName => Fault::new(reasons::MEDIA_NAME_EMPTY),
        ModelError::EmptyAssetPath => Fault::new(reasons::MEDIA_PATH_EMPTY),
        ModelError::ZeroMediaDuration => {
            out_of_range(reasons::MEDIA_HAS_NO_LENGTH).with("above", text_of(0))
        }
        ModelError::EmptyStreams => Fault::new(reasons::MEDIA_HAS_NO_STREAMS),
        ModelError::FrameSizeWithoutVideo => Fault::new(reasons::MEDIA_FRAME_WITHOUT_PICTURE),
        ModelError::DuplicateMediaId => forbidden_here(reasons::MEDIA_NUMBER_TAKEN),
        ModelError::InvalidSpeed => out_of_range(reasons::SPEED_WRONG).with("above", 0),
    }
}

fn fault_of_media(error: MediaOpError) -> Fault {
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
        MarkerOpError::NegativeTime => before_start(),
        MarkerOpError::NameTooLong => out_of_range(reasons::MARKER_NAME_TOO_LONG),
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

/// Каждая команда прошла, а документ от них стал неверным. Имя — у самого правила, рядом все, кто не ладит.
pub(crate) fn fault_of_breach(breach: &Breach) -> Fault {
    let objects: Vec<_> = breach.objects.iter().copied().map(object_name).collect();
    let names: Vec<_> = objects.iter().map(ToString::to_string).collect();
    let fault = forbidden_here(breach.rule.code()).with("objects", names);
    match objects.into_iter().next() {
        Some(object) => fault.about(object),
        None => fault,
    }
}

/// Отказ всему пакету, а не одной из его команд: место пропало, ответа ещё нет или итог неверен.
pub(crate) fn fault_of_package(error: &CommandError) -> Fault {
    match error {
        CommandError::PlaceGone(gone) => fault_of_place(*gone),
        CommandError::NotReady(questions) => fault_of_waiting(questions),
        CommandError::Broken(breach) => fault_of_breach(breach),
        CommandError::NoGesture => forbidden_here(reasons::GESTURE_ABSENT),
        CommandError::Clip(error) => fault_of_clip(*error),
        CommandError::Marker(error) => fault_of_marker(*error),
        CommandError::Media(error) => fault_of_media(*error),
        CommandError::Compound(error) => fault_of_compound(*error),
        CommandError::Model(error) => fault_of_model(*error),
        CommandError::Group { cause, .. } => fault_of_package(cause),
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
        LoadError::BrokenMusic => broken("music"),
        LoadError::BrokenVariant { name } => broken("variant").with("got", name.as_str()),
        LoadError::TooManyVariants { found, most } => broken("too_many_variants")
            .with("found", *found)
            .with("most", *most),
        LoadError::VariantNumbersEnded { next } => broken("variant_numbers").with("next", *next),
        LoadError::BrokenTrackedObject { name } => {
            broken("tracked_object").with("got", name.as_str())
        }
        LoadError::BrokenFollow { object } => {
            broken("follow").about(ObjectId::TrackedObject(*object))
        }
        // Они о файле на диске, а запись приходит готовым текстом.
        LoadError::Read { .. }
        | LoadError::NotTheChosen { .. }
        | LoadError::ChosenIsGone { .. } => {
            Fault::with_code(RefusalCode::Failed, reasons::RECORD_BROKEN)
        }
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
        IdKind::Instrument => ObjectKind::Instrument.word(),
        IdKind::Pattern => ObjectKind::Pattern.word(),
        IdKind::Note => ObjectKind::Note.word(),
    }
}
