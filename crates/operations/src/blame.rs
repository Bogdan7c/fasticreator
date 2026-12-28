//! О чём отказ: команды документа называют причину, а клиенту нужны ещё поле, объект и числа.
//!
//! Поле и объект ищут во входе команды, числа — в документе, каким его застала команда. Правил самих правок здесь нет:
//! причину уже назвал документ.
use crate::{
    fault::Fault,
    reads::object_in,
    reasons,
    wire::{Wire, time::Moment},
};
use document::{
    editor::EditorCommand as Command,
    model::{
        copies::MOST_ZONES,
        creative::Joint,
        ids::{ClipId, InstrumentId, MediaId, PatternId, TrackId},
        lead::{KnobAddress, Lead, LeadSource},
        marker::{MAX_MARKER_NAME_CHARS, Marker},
        project::{Clip, ClipContent, ClipMotion, Project},
        simulation::MOST_FORCES,
        time::Time,
    },
};
use protocol::{ObjectId, ObjectKind};
use serde_json::{Value, json};
use sheets::MOST_CELLS;

/// Команда, её вход и документ, каким она его застала.
#[derive(Clone, Copy)]
pub(crate) struct Scene<'a> {
    pub command: &'a Command,
    pub input: &'a Value,
    pub project: &'a Project,
}

/// Дописывает к причине поле, объект и числа.
pub(crate) fn blamed(fault: Fault, scene: Scene<'_>) -> Fault {
    let reason = fault.reason();
    if is_about_nobody(reason, scene.input) {
        let nobody = Fault::new(reasons::VALUE_WRONG_LENGTH);
        return nobody.with("least", 1).inside("clips");
    }
    let references = references(scene.input);
    let named = |fits: &dyn Fn(&ObjectId) -> bool| {
        let found = references.iter().find(|(_, object)| fits(object));
        found.cloned()
    };
    let kind = reason.strip_suffix(".not_found");
    let guilty = if fault.is_about_something() {
        // Документ сам назвал виноватого: осталось найти, где его назвала команда.
        named(&|object| fault.is_about(object))
    } else {
        let guilty = named(&|object| is_guilty(reason, object, scene));
        // Объект есть, но не там, где его ищет команда: чужой эффект, движение другого клипа.
        guilty.or_else(|| named(&|object| kind == Some(object.kind().word())))
    };
    let Some((path, object)) = guilty else {
        let (fault, inside) = in_usual_field(fault, scene.input);
        let lock = || sole_lock(scene.project).filter(|_| reason == reasons::TRACK_LOCKED);
        let about = lock().or_else(|| subject(scene.input)).or(inside);
        let fault = match about {
            Some(object) if !fault.is_about_something() => fault.about(object),
            _ => fault,
        };
        return with_numbers(fault, scene, clip_in(subject(scene.input), scene.project));
    };
    let clip = clip_in(Some(object.clone()), scene.project);
    let clip = clip.or_else(|| clip_in(subject(scene.input), scene.project));
    let fault = with_numbers(fault, scene, clip);
    let lock = lock_of(&object, scene.project).filter(|_| reason == reasons::TRACK_LOCKED);
    let fault = if fault.is_about_something() {
        fault
    } else {
        fault.about(lock.unwrap_or(object))
    };
    // Виноват клип, а поправить надо момент: поле называют то, которое меняют.
    if is_about_moment(reason) {
        in_usual_field(fault, scene.input).0
    } else {
        fault.at_path(&path)
    }
}

/// Отказ разбора об объекте молчит: вход ещё не дошёл до документа. Чей он, видно по самой команде.
pub(crate) fn about_subject(fault: Fault, input: &Value) -> Fault {
    // Ссылка на несозданное ни о чём, кроме самой себя.
    if fault.reason().starts_with("created.") {
        return fault;
    }
    let about = subject(input).or_else(|| {
        // Единственный названный объект и есть предмет правки, в каком бы поле он ни лежал.
        let mut named = references(input).into_iter().map(|(_, object)| object);
        let first = named.next()?;
        named.all(|other| other == first).then_some(first)
    });
    match about {
        Some(object) if !fault.is_about_something() => fault.about(object),
        _ => fault,
    }
}

/// На пустой список документ отвечает «клипа нет»: из окна такой не прийти.
fn is_about_nobody(reason: &str, input: &Value) -> bool {
    let is_about_clip = matches!(
        reason,
        reasons::CLIP_NOT_FOUND
            | reasons::CLIP_NOT_COMPOUND
            | reasons::CLIP_SPLIT_OUTSIDE
            | reasons::EFFECT_UNSUPPORTED
    );
    is_about_clip
        && input
            .get("clips")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
}

fn is_about_moment(reason: &str) -> bool {
    matches!(reason, reasons::CLIP_SPLIT_OUTSIDE | reasons::TABLE_FULL)
}

/// Он ли не подошёл команде.
fn is_guilty(reason: &str, object: &ObjectId, scene: Scene<'_>) -> bool {
    let project = scene.project;
    let clip = match object {
        ObjectId::Clip(number) => project.clip(ClipId::from_value(*number)),
        _ => None,
    };
    let is_clip = |fits: &dyn Fn(&Clip) -> bool| clip.is_some_and(fits);
    match reason {
        reasons::TRACK_LOCKED | reasons::LINK_TRACK_LOCKED => lock_of(object, project).is_some(),
        reasons::CLIP_NOT_TEXT => {
            is_clip(&|clip| !matches!(clip.content(), ClipContent::Text { .. }))
        }
        reasons::CLIP_NOT_INSTRUMENT => is_clip(&|clip| clip.performance().is_none()),
        reasons::CLIP_PLAYS_HITS => {
            is_clip(&|clip| clip.performance().is_some_and(|own| own.hits().is_some()))
        }
        reasons::CLIP_NOT_SHAPE => is_clip(&|clip| clip.shape().is_none()),
        reasons::CLIP_NOT_GROUP => is_clip(&|clip| !clip.is_group()),
        reasons::CLIP_NOT_COMPOUND => is_clip(&|clip| clip.compound().is_none()),
        reasons::COMPOUND_RETIMED => is_clip(&|clip| {
            let is_usual = clip.average_speed() == 1.0 && clip.motion() == ClipMotion::Forward;
            clip.compound().is_some() && !is_usual
        }),
        reasons::CLIP_SPLIT_OUTSIDE => is_clip(&|clip| {
            let at = moment_of(scene.command);
            at.is_some_and(|at| at <= clip.start() || at >= clip.end())
        }),
        reasons::CUT_NOT_HERE => is_clip(&|clip| project.cut_after(clip.id()).is_none()),
        reasons::LINK_SAME_TRACK => is_clip(&|clip| {
            let track = project.track_of_clip(clip.id());
            let is_crowded = |clips: &[ClipId]| {
                let same = clips.iter().filter(|other| {
                    let other = project.track_of_clip(**other);
                    other.map(|own| own.id()) == track.map(|own| own.id())
                });
                same.count() > 1
            };
            matches!(scene.command, Command::LinkClips { clips } if is_crowded(clips))
        }),
        reasons::TRACK_WRONG_KIND | reasons::SPOT_TAKEN => object.kind() == ObjectKind::Track,
        reasons::MEDIA_IN_USE | reasons::MEDIA_HAS_NO_STREAM | reasons::MEDIA_TOO_SHORT => {
            object.kind() == ObjectKind::Media
        }
        reasons::MEDIA_HAS_NO_PICTURE => match object {
            ObjectId::Media(number) => {
                let media = project.media_source(MediaId::from_value(*number));
                media.is_some_and(|media| !media.streams().video)
            }
            _ => false,
        },
        reasons::COMPOUND_IN_USE | reasons::COMPOUND_IS_OPEN | reasons::CHART_NO_NUMBERS => {
            object.kind() == ObjectKind::Compound
        }
        reasons::TABLE_FOLLOWS_FILE | reasons::TABLE_FULL => object.kind() == ObjectKind::Table,
        _ => {
            // «clip.not_found»: виноват тот, кого в проекте нет.
            let kind = reason.strip_suffix(".not_found");
            kind == Some(object.kind().word()) && object_in(project, object).is_none()
        }
    }
}

/// Момент, который назвала команда разреза.
const fn moment_of(command: &Command) -> Option<Time> {
    match command {
        Command::SplitClips { at, .. }
        | Command::TrimClipsTo { at, .. }
        | Command::FreezeFrame { at, .. } => Some(*at),
        _ => None,
    }
}

/// Поля, в которых обычно лежит причина с таким именем. Путь к вложенному записан через точку.
fn usual_fields(reason: &str) -> &'static [&'static str] {
    match reason {
        reasons::KEY_NOT_FOUND => &["at", "keys", "knob"],
        reasons::KEY_PLACE_TAKEN
        | reasons::KEY_OUTSIDE_CLIP
        | reasons::TIME_NEGATIVE
        | reasons::MARKER_FRAME_TAKEN
        | reasons::CLIP_SPLIT_OUTSIDE
        | reasons::CLIP_TRIM_OUTSIDE => &[
            "at",
            "by",
            "start",
            "key",
            "keys",
            "new.timeline",
            "place.timeline",
            "clips",
            "delivery",
            "takes",
            "knob",
        ],
        reasons::GAP_NOT_HERE => &["at"],
        reasons::TIME_OUT_OF_RANGE => &["duration", "length", "at", "new.timeline"],
        reasons::KNOB_NOT_ANIMATED => &["knob", "keys", "takes", "values", "key", "clip"],
        reasons::OUTSIDE_KNOB_NOT_FOUND => &["knob", "socket", "values", "rows"],
        reasons::TABLE_FULL => &["cells"],
        reasons::MARKER_NAME_TOO_LONG | reasons::COMPOUND_NAME_EMPTY => &["name"],
        reasons::MEDIA_NAME_EMPTY => &["file.name"],
        reasons::MEDIA_PATH_EMPTY => &["path", "file.path"],
        reasons::MEDIA_HAS_NO_LENGTH => &["file.duration"],
        reasons::MEDIA_HAS_NO_STREAMS => &["file"],
        reasons::MEDIA_FRAME_WITHOUT_PICTURE => &["file.frame_size"],
        reasons::MEDIA_HAS_NO_STREAM => &["new.content.media.stream", "file"],
        reasons::CLIP_SOURCE_BEFORE_START => {
            &["new.source_start", "place.source_start", "at", "by"]
        }
        reasons::SPOT_TAKEN => &["start", "new.timeline", "to", "at", "paces"],
        reasons::MEDIA_TOO_SHORT => &[
            "new.timeline",
            "place.timeline",
            "source_start",
            "at",
            "speed",
        ],
        reasons::TEXT_RANGE_WRONG => &["range"],
        reasons::FORMULA_REJECTED | reasons::LEAD_REJECTED => &["lead", "knob"],
        reasons::TRANSITION_JOINT_WRONG | reasons::TRANSITION_PLACE_TAKEN => {
            &["joint", "motion", "kind"]
        }
        reasons::TRANSITION_KIND_WRONG => &["kind"],
        reasons::EFFECT_UNSUPPORTED => &["kind", "code", "joint", "order", "content", "clip"],
        reasons::EFFECT_PLACE_NOT_FOUND => &["place"],
        reasons::LUT_EXPECTED => &["effect"],
        reasons::TRANSITION_NO_MATERIAL => &["duration"],
        reasons::MOTION_REJECTED => &[
            "motion",
            "kind",
            "motions",
            "length",
            "fades",
            "template.motions",
            "edits",
        ],
        reasons::RANGE_NOTHING_TO_CUT => &["ranges"],
        reasons::CUT_NOT_HERE => &["places"],
        reasons::CLIP_NO_ROOM_TO_TRIM => &["by", "at"],
        reasons::CLIPS_NOT_ADJACENT | reasons::CLIP_NOTHING_TO_SLIP => &["trim.what"],
        reasons::CLIP_NOT_COMPOUND => &["clip", "clips", "delivery"],
        reasons::CLIP_TOO_SHORT => &["paces"],
        reasons::CLIPBOARD_EMPTY => &["fragment.copy_of", "fragment"],
        reasons::CLIPBOARD_NO_EFFECTS => &["fragment"],
        reasons::LINK_NEEDS_TWO
        | reasons::LINK_SAME_TRACK
        | reasons::GROUP_NOTHING_VISIBLE
        | reasons::LAYER_NOTHING_BENEATH
        | reasons::LOOKS_DIFFER => &["clips"],
        reasons::LAYER_ON_MAIN_TRACK => &["place"],
        reasons::COMPOUND_INTO_ITSELF => &["material", "clip", "new.content"],
        reasons::SHAPE_UNRELATED => &["kind"],
        reasons::PARENT_REJECTED => &["parent", "beside", "titles", "clips"],
        reasons::MATTE_REJECTED => &["matte"],
        reasons::PIN_REJECTED => &["place", "clip"],
        reasons::COPIES_GUIDE_REJECTED => &["guide"],
        reasons::COPIES_REJECTED | reasons::COPIES_TOO_MANY_ZONES => &["clip"],
        reasons::PHYSICS_REJECTED => &["physics", "kind", "object", "other", "held", "clip"],
        reasons::PARTICLES_CLIP_REJECTED => &["source", "object", "picture", "media"],
        reasons::PARTICLES_ABSENT | reasons::PARTICLES_TOO_MANY_FORCES => &["clip"],
        reasons::MASK_NEEDS_PICTURE => &["clip"],
        reasons::MASK_SHAPE_WRONG => &["contour", "edit", "object", "follow", "mask"],
        reasons::FOLLOW_REJECTED => &["follow", "attach", "lay", "clip", "object"],
        reasons::CHART_NO_NUMBERS => &["chart.values"],
        reasons::FRAME_SIZE_ZERO => &["size", "settings.frame_size", "file.frame_size"],
        reasons::FRAME_RATE_ZERO => &["settings.frame_rate", "file.frame_rate"],
        reasons::AUDIO_FORMAT_ZERO => &["settings.sample_rate", "settings.channels"],
        reasons::TRACK_WRONG_KIND => &["to", "track", "place", "attach.frame", "clips", "clip"],
        reasons::NOTE_REJECTED | reasons::NOTE_NOT_FOUND => &["notes", "new.plays"],
        reasons::HITS_REJECTED => &["hits.of", "new.plays.hits.of"],
        // Запертая дорожка, которую команда сама не назвала, или клип, с которым связан названный.
        _ => &[
            "clips",
            "clip",
            "track",
            "graphic",
            "table",
            "object",
            "transition",
            "captions",
            "fragment",
            "material",
            "edits",
            "delivery",
            "trim.what",
            "instrument",
            "pattern",
            "new.place",
        ],
    }
}

/// Значение по пути «new.timeline».
fn at_field<'a>(input: &'a Value, field: &str) -> Option<&'a Value> {
    let own = field
        .split('.')
        .try_fold(input, |inside, name| inside.get(name));
    own.filter(|own| !own.is_null())
}

/// Новый клип лежит в поле `new`, а частицы от ударов — в `particles`: поля внутри те же.
const NEW_CLIP: [&str; 2] = ["new.", "particles."];

/// Подписывает отказ полем, в котором обычно лежит его причина. Отдаёт и первый объект, названный в этом поле.
pub(crate) fn in_usual_field(fault: Fault, input: &Value) -> (Fault, Option<ObjectId>) {
    let fields = usual_fields(fault.reason()).iter();
    let mut fields = fields.flat_map(|field| {
        let released = field.strip_prefix(NEW_CLIP[0]);
        let released = released.map(|inside| format!("{}{inside}", NEW_CLIP[1]));
        std::iter::once((*field).to_owned()).chain(released)
    });
    let found = fields.find_map(|field| at_field(input, &field).map(|own| (field, own)));
    let Some((field, own)) = found else {
        return (fault, None);
    };
    let path: Vec<_> = field.split('.').map(str::to_owned).collect();
    let mut named = references(own).into_iter();
    (fault.at_path(&path), named.next().map(|(_, object)| object))
}

/// Что правит команда. Из нескольких виноватого не угадать.
fn subject(input: &Value) -> Option<ObjectId> {
    const NAMES: &[&str] = &[
        "clip",
        "group",
        "plate",
        "graphic",
        "table",
        "transition",
        "marker",
        "track",
        "media",
        "object",
        "look",
        "format",
        "instrument",
        "pattern",
    ];
    let several = input.get("clips").and_then(Value::as_array);
    let only = several.and_then(|clips| match clips.as_slice() {
        [only] => Some(only),
        _ => None,
    });
    let named = NAMES.iter().filter_map(|name| input.get(name)?.as_str());
    let mut named = named.chain(only.and_then(Value::as_str));
    named.find_map(|name| name.parse().ok())
}

fn clip_in(object: Option<ObjectId>, project: &Project) -> Option<&Clip> {
    match object? {
        ObjectId::Clip(number) => project.clip(ClipId::from_value(number)),
        _ => None,
    }
}

/// Число вне допустимого без самого допустимого бесполезно: клиент должен видеть, куда надо попасть. `clip` — тот, о
/// котором отказ.
fn with_numbers(fault: Fault, scene: Scene<'_>, clip: Option<&Clip>) -> Fault {
    let moment = |time: Time| Moment::write(&time).0;
    match fault.reason() {
        reasons::KEY_OUTSIDE_CLIP
        | reasons::CLIP_SPLIT_OUTSIDE
        | reasons::CLIP_TRIM_OUTSIDE
        | reasons::CLIP_TOO_SHORT
        | reasons::MEDIA_TOO_SHORT => {
            // Который из нескольких не выдержал, документ не говорит: пределы называют у первого.
            let first = || match scene.command {
                Command::SetClipSpeeds { paces, .. } => scene.project.clip(paces.first()?.clip),
                Command::SplitClips { clips, .. } | Command::TrimClipsTo { clips, .. } => {
                    scene.project.clip(*clips.first()?)
                }
                _ => None,
            };
            let fault = match clip.or_else(first) {
                Some(clip) => fault
                    .with("clip_start", moment(clip.start()))
                    .with("clip_end", moment(clip.end()))
                    .with("clip_length", moment(clip.duration())),
                None => fault,
            };
            match media_length(scene, clip) {
                Some(length) => fault.with("media_length", moment(length)),
                None => fault,
            }
        }
        reasons::CLIP_SOURCE_BEFORE_START => fault.with("least", moment(Time::ZERO)),
        reasons::TRANSITION_NO_MATERIAL => match longest_transition(scene) {
            Some(longest) => fault.with("most", moment(longest)),
            None => fault,
        },
        reasons::CLIP_NO_ROOM_TO_TRIM => match trim_room(scene) {
            Some((back, forward)) => fault
                .with("least", moment(back))
                .with("most", moment(forward)),
            None => fault,
        },
        reasons::COPIES_TOO_MANY_ZONES => fault.with("most", MOST_ZONES),
        reasons::PARTICLES_TOO_MANY_FORCES => fault.with("most", MOST_FORCES),
        reasons::MARKER_NAME_TOO_LONG => fault.with("most", MAX_MARKER_NAME_CHARS),
        reasons::TABLE_FULL => fault.with("most", MOST_CELLS),
        reasons::LINK_NEEDS_TWO => fault.with("least", 2),
        reasons::MARKER_FRAME_TAKEN => match marker_beside(scene) {
            Some(marker) => fault.with("by", marker.to_string()),
            None => fault,
        },
        reasons::TEXT_RANGE_WRONG => match clip.map(Clip::content) {
            Some(ClipContent::Text { text }) => fault.with("length", text.len()),
            _ => fault,
        },
        reasons::FORMULA_REJECTED => with_mistake(fault, scene),
        _ => fault,
    }
}

/// Маркер, который уже стоит на этом кадре: ближайший.
fn marker_beside(scene: Scene<'_>) -> Option<ObjectId> {
    let (own, at) = match scene.command {
        Command::AddMarker { at } => (None, *at),
        Command::MoveMarker { marker, at } => (Some(*marker), *at),
        _ => return None,
    };
    let markers = scene.project.markers().iter();
    let others = markers.filter(|marker| Some(marker.id()) != own);
    let distance = |marker: &&Marker| (marker.at().ticks() - at.ticks()).abs();
    let nearest = others.min_by_key(distance)?;
    Some(ObjectId::Marker(nearest.id().value()))
}

/// Сколько длится материал, которого не хватило.
fn media_length(scene: Scene<'_>, clip: Option<&Clip>) -> Option<Time> {
    let named = references(scene.input).into_iter();
    let named = named.filter_map(|(_, object)| match object {
        ObjectId::Media(number) => Some(MediaId::from_value(number)),
        _ => None,
    });
    if let Command::AddVoiceTake { source, .. } = scene.command {
        return Some(source.duration());
    }
    let own = clip.and_then(Clip::media_source);
    let media = own.into_iter().chain(named).next()?;
    Some(scene.project.media_source(media)?.duration())
}

fn longest_transition(scene: Scene<'_>) -> Option<Time> {
    let joint: Joint = match scene.command {
        Command::AddTransition { joint, .. } => *joint,
        Command::SetTransitionDuration { transition, .. } => {
            let mut transitions = scene.project.transitions().iter();
            transitions.find(|own| own.id() == *transition)?.joint()
        }
        _ => return None,
    };
    scene.project.longest_transition(joint)
}

/// На сколько ещё можно сдвинуть назад и вперёд.
fn trim_room(scene: Scene<'_>) -> Option<(Time, Time)> {
    let Command::FineTrim { trim, .. } = scene.command else {
        return None;
    };
    let room = scene.project.fine_trim_room(trim).ok()?;
    Some((room.back, room.forward))
}

/// Что не так с формулой: ошибка в тексте с её местом либо ссылка, по которой прочитать нечего.
fn with_mistake(fault: Fault, scene: Scene<'_>) -> Fault {
    let (reader, lead): (KnobAddress, &Lead) = match scene.command {
        Command::LeadClipKnob {
            clip,
            parameter,
            lead: Some(lead),
        } => (
            KnobAddress {
                clip: *clip,
                knob: *parameter,
            },
            lead,
        ),
        // Запекают формулу, у которой ответ у каждой копии свой: ключи у копий общие.
        _ => return fault.with("why", "differs_per_copy"),
    };
    let LeadSource::Formula(formula) = &lead.source else {
        return fault;
    };
    if let Some(mistake) = formula.mistake() {
        return fault
            .with("why", mistake.text.as_str())
            .with("at", json!([mistake.at.start, mistake.at.end]));
    }
    match scene.project.unusable_link(reader, formula) {
        Some(link) if link.pieces.is_empty() => fault
            .with("why", "link_is_gone")
            .with("link", link.name.as_str()),
        Some(link) => fault.with("why", "circle").with("link", link.name.as_str()),
        None => fault.with("why", "wrong_kind"),
    }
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

/// Запертая дорожка, когда она одна: команда её не назвала, но другой виноватой нет.
fn sole_lock(project: &Project) -> Option<ObjectId> {
    let mut locked = project.tracks().iter().filter(|track| track.locked());
    let first = locked.next().filter(|_| locked.next().is_none())?;
    Some(ObjectId::Track(first.id().value()))
}

/// Запертая дорожка, на которую ссылается объект: его собственная или та, где лежит связанный с ним клип.
fn lock_of(object: &ObjectId, project: &Project) -> Option<ObjectId> {
    let tracks_of = |clips: Vec<ClipId>| {
        let clips = clips.into_iter();
        clips.map(|clip| project.track_of_clip(clip)).collect()
    };
    let tracks: Vec<_> = match object {
        ObjectId::Track(number) => vec![project.track(TrackId::from_value(*number))],
        // Булавка, зона и сила живут на клипе.
        ObjectId::Clip(number)
        | ObjectId::Pin { clip: number, .. }
        | ObjectId::Zone { clip: number, .. }
        | ObjectId::Force { clip: number, .. } => {
            let clip = ClipId::from_value(*number);
            let linked = project.linked_partners(clip).into_iter();
            let clips = std::iter::once(clip).chain(linked);
            tracks_of(clips.collect())
        }
        // Общее правят всем клипам сразу, поэтому держит и тот, что лежит на запертой дорожке.
        ObjectId::Instrument(number) => {
            let clips = project.clips_playing(InstrumentId::from_value(*number));
            tracks_of(clips)
        }
        ObjectId::Pattern(number) => {
            let clips = project.clips_with_pattern(PatternId::from_value(*number));
            tracks_of(clips)
        }
        _ => Vec::new(),
    };
    let mut tracks = tracks.into_iter().flatten();
    let locked = tracks.find(|track| track.locked())?;
    Some(ObjectId::Track(locked.id().value()))
}
