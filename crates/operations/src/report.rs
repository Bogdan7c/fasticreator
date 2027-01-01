//! Что стало другим: отчёт о правке словами языка.
use crate::{fault::Fault, reasons};
use document::{
    editor::DocumentChange,
    model::{
        difference::{DocumentObject, ObjectChange, Property, Touched as ModelTouched},
        ids::{ClipId, CompoundId, MediaId},
        project::{Clip, FoldedPicture, LostOnUnfold, Place as ModelPlace, Project, SequenceId},
    },
};
use property::Id;
use protocol::{
    Change, Consequence, FormatId, LookId, ObjectId, ObjectKind, Place, RefusalCode, Sequence,
    Touched, VariantId,
};
use std::collections::BTreeSet;

/// Сам монтаж как объект: у главного своего номера нет, он и есть проект.
pub(crate) const fn name_of_sequence(sequence: SequenceId) -> ObjectId {
    match sequence {
        SequenceId::Root => ObjectId::Project,
        SequenceId::Compound(compound) => ObjectId::Compound(compound.value()),
    }
}

/// Адрес на проводе — адрес документа. Есть ли такое место, скажет чтение или правка.
pub fn place_of(place: &Place) -> Result<ModelPlace, Fault> {
    let known = |name: &str, field: &str| {
        let broken = || Fault::unreadable("key").inside(field);
        Id::new(name).ok_or_else(broken)
    };
    let look = place.look.as_ref().map(|look| known(look.as_str(), "look"));
    let format = place.format.as_ref();
    let format = format.map(|format| known(format.as_str(), "format"));
    Ok(ModelPlace {
        sequence: match place.sequence {
            Sequence::Root => SequenceId::Root,
            Sequence::Compound(compound) => SequenceId::Compound(CompoundId::from_value(compound)),
            Sequence::New(_) => {
                return Err(Fault::with_code(
                    RefusalCode::NotFound,
                    reasons::SEQUENCE_GONE,
                ));
            }
        },
        look: look.transpose()?,
        format: format.transpose()?,
    })
}

/// Адрес документа на проводе.
pub fn place_name(place: ModelPlace, variant: VariantId) -> Place {
    // Постоянные имена документа короче предела протокола и непечатного в них нет.
    let look = place.look.and_then(|look| LookId::new(look.as_str()).ok());
    let format = place
        .format
        .and_then(|format| FormatId::new(format.as_str()).ok());
    Place {
        variant,
        sequence: match place.sequence {
            SequenceId::Root => Sequence::Root,
            SequenceId::Compound(compound) => Sequence::Compound(compound.value()),
        },
        look,
        format,
    }
}

/// Имя объекта документа. Видам и форматам имя даёт сам документ, поэтому оно всегда годится.
pub fn object_name(object: DocumentObject) -> ObjectId {
    match object {
        DocumentObject::Project => ObjectId::Project,
        DocumentObject::Media(id) => ObjectId::Media(id.value()),
        DocumentObject::Tracked(id) => ObjectId::TrackedObject(id.value()),
        DocumentObject::Table(id) => ObjectId::Table(id.value()),
        DocumentObject::Compound(id) => ObjectId::Compound(id.value()),
        DocumentObject::Look { compound, look } => match LookId::new(look.as_str()) {
            Ok(look) => ObjectId::Look {
                compound: compound.value(),
                look,
            },
            Err(_) => ObjectId::Compound(compound.value()),
        },
        DocumentObject::Format(format) => match FormatId::new(format.as_str()) {
            Ok(format) => ObjectId::Format(format),
            Err(_) => ObjectId::Project,
        },
        DocumentObject::Track(id) => ObjectId::Track(id.value()),
        DocumentObject::Clip(id) => ObjectId::Clip(id.value()),
        DocumentObject::Effect(id) => ObjectId::Effect(id.value()),
        DocumentObject::Mask(id) => ObjectId::Mask(id.value()),
        DocumentObject::Pin { clip, pin } => ObjectId::Pin {
            clip: clip.value(),
            pin: pin.value(),
        },
        DocumentObject::Zone { clip, zone } => ObjectId::Zone {
            clip: clip.value(),
            zone: zone.value(),
        },
        DocumentObject::Force { clip, force } => ObjectId::Force {
            clip: clip.value(),
            force: force.value(),
        },
        DocumentObject::Transition(id) => ObjectId::Transition(id.value()),
        DocumentObject::Marker(id) => ObjectId::Marker(id.value()),
        DocumentObject::Instrument(id) => ObjectId::Instrument(id.value()),
        DocumentObject::Pattern(id) => ObjectId::Pattern(id.value()),
        DocumentObject::Note(id) => ObjectId::Note(id.value()),
    }
}

/// Где в чтении лежат постоянные значения ручек и где — ключи вместе с ведущими.
const VALUES: &str = "values";
const ANIMATION: &str = "animation";
/// Вид клипа: его ручки зовутся так же, как поля команды `clip.set_look`.
const LOOK: &str = "look";

/// Часть клипа в его чтении.
fn part_path(part: &str) -> &str {
    match part {
        "shape" => "content.shape",
        "particles" => "content.particles",
        "instrument" => "content.instrument",
        own => own,
    }
}

/// Свойство — путь внутри чтения объекта: по нему клиент находит, что перечитать.
pub fn property_path(object: DocumentObject, property: Property) -> String {
    let is_clip = matches!(object, DocumentObject::Clip(_));
    match property {
        Property::Field(field) => field_path(object, field),
        Property::Knob(knob) if is_clip => format!("{LOOK}.{}", knob.as_str()),
        Property::Knob(knob) => format!("{VALUES}.{}", knob.as_str()),
        Property::Keys(knob) => format!("{ANIMATION}.{}", knob.as_str()),
        Property::PartKnob(part, knob) => {
            format!("{}.{VALUES}.{}", part_path(part), knob.as_str())
        }
        Property::PartKeys(part, knob) => {
            format!("{}.{ANIMATION}.{}", part_path(part), knob.as_str())
        }
        // Отдельного ключа в чтении нет: перечитывают кривую, в которой он лежит.
        Property::Key("", knob, _) => property_path(object, Property::Keys(knob)),
        Property::Key(part, knob, _) => property_path(object, Property::PartKeys(part, knob)),
    }
}

/// Поле модели в чтении. Чаще всего имя одно и то же.
pub fn field_path(object: DocumentObject, field: &str) -> String {
    let inside = |part: &str| format!("{part}.{field}");
    match (object, field) {
        (DocumentObject::Clip(_), "text_presentation") => "content.text.design".to_owned(),
        (DocumentObject::Clip(_), "guide" | "zones") => inside("copies"),
        (DocumentObject::Clip(_), "pins") => inside("pins"),
        (
            DocumentObject::Clip(_),
            "preset" | "past" | "source" | "picture" | "lands_on" | "behind" | "forces",
        ) => inside("content.particles"),
        (DocumentObject::Clip(_), "instrument" | "plays") => inside("content.instrument"),
        (DocumentObject::Project, "tempo" | "meter" | "key") => inside("music"),
        (DocumentObject::Instrument(_), "kind") => "sound".to_owned(),
        (DocumentObject::Clip(_), "kind" | "outlines" | "origin" | "ties" | "wraps") => {
            inside("content.shape")
        }
        (
            DocumentObject::Clip(_),
            "pivot" | "separate_axes" | "uniform_scale" | "blend" | "stabilize" | "denoise"
            | "detail" | "auto_reframe",
        ) => inside(LOOK),
        (DocumentObject::Clip(_), "fit" | "is_shown" | "room") => inside("format"),
        (
            DocumentObject::Project,
            "frame_size" | "frame_rate" | "sample_rate" | "channels" | "master" | "ceiling"
            | "keep_ends" | "blurs_motion" | "shutter_angle" | "blur_samples",
        ) => inside("settings"),
        // Издание содержимого меняется вместе с файлом, на который указывает путь.
        (DocumentObject::Media(_), "asset_path" | "revision") => "path".to_owned(),
        (DocumentObject::Media(_), "still") => "is_still".to_owned(),
        (DocumentObject::Mask(_), "keyframes") => ANIMATION.to_owned(),
        (_, same) => same.to_owned(),
    }
}

pub(crate) fn touched_name(touched: ModelTouched, variant: VariantId) -> Touched {
    let ModelTouched {
        object,
        place,
        change,
    } = touched;
    let (change, properties) = match change {
        ObjectChange::Created => (Change::Created, Vec::new()),
        ObjectChange::Removed => (Change::Removed, Vec::new()),
        ObjectChange::Changed(properties) => (Change::Changed, properties),
    };
    let path = |property| property_path(object, property);
    Touched {
        object: object_name(object),
        place: place_name(place, variant),
        change,
        properties: properties.into_iter().map(path).collect(),
    }
}

/// Чем один снимок отличается от другого.
pub fn touched_between(before: &Project, after: &Project, variant: VariantId) -> Vec<Touched> {
    let touched = after.touched_since(before).into_iter();
    let mut touched: Vec<_> = touched
        .map(|touched| touched_name(touched, variant))
        .collect();
    // Файл под прежним путём другой, а проект с виду прежний: посчитанное по файлу устарело.
    for media in after.files_rewritten_since(before) {
        note_of_file(&mut touched, (media, "revision"), variant);
    }
    note_contents(&mut touched, (before, after), variant);
    touched
}

/// Дописывает источники, о содержимом которых узнали новое: чтение о них говорит уже другое, и отчёт о правке обязан это назвать.
pub(crate) fn note_contents(
    touched: &mut Vec<Touched>,
    (before, after): (&Project, &Project),
    variant: VariantId,
) {
    for media in after.contents_seen_since(before) {
        note_of_file(touched, (media, "content"), variant);
    }
}

/// Дописывает перемену, которой в отличиях документа нет: она о файле, а не о проекте.
fn note_of_file(
    touched: &mut Vec<Touched>,
    (media, field): (MediaId, &'static str),
    variant: VariantId,
) {
    let object = DocumentObject::Media(media);
    let path = property_path(object, Property::Field(field));
    let object = object_name(object);
    match touched.iter_mut().find(|own| own.object == object) {
        Some(own) if own.change == Change::Changed && !own.properties.contains(&path) => {
            own.properties.push(path);
        }
        Some(_) => {}
        None => touched.push(Touched {
            object,
            place: place_name(ModelPlace::MAIN, variant),
            change: Change::Changed,
            properties: vec![path],
        }),
    }
}

/// Всё, что появилось в проекте после одной команды, главное — первым.
///
/// Папки правок, движения, связи и общие правки сами по себе в отличиях документа не числятся: они части клипов.
pub(crate) fn created_by(
    difference: &[ModelTouched],
    before: &Project,
    after: &Project,
    change: &DocumentChange,
) -> Vec<ObjectId> {
    let mut created = Vec::new();
    let mut known = BTreeSet::new();
    let mut clips = BTreeSet::new();
    for touched in difference {
        let object = object_name(touched.object);
        if touched.change == ObjectChange::Created && known.insert(object.clone()) {
            created.push(object);
        }
        if let DocumentObject::Clip(clip) = touched.object {
            clips.insert(clip);
        }
    }
    created.extend(new_parts(&clips, before, after));
    let main = main_of(change);
    let is_main = |object: &ObjectId| Some(object) == main.as_ref() || is_look_of(object, change);
    if let Some(at) = created.iter().position(is_main) {
        created[..=at].rotate_right(1);
    }
    created
}

/// Части изменённых клипов, которых прежде не было.
fn new_parts(clips: &BTreeSet<ClipId>, before: &Project, after: &Project) -> BTreeSet<ObjectId> {
    let of = |document: &Project| -> BTreeSet<ObjectId> {
        let own = document.clips_everywhere();
        let own = own.filter(|clip| clips.contains(&clip.id()));
        own.flat_map(numbered_parts).collect()
    };
    let mut parts = of(after);
    for known in of(before) {
        parts.remove(&known);
    }
    if !parts.is_empty() {
        // Связь и общая правка бывают у многих сразу: клип мог войти в давно знакомую.
        for known in before.clips_everywhere().flat_map(numbered_parts) {
            parts.remove(&known);
        }
    }
    parts
}

/// Что из созданного выделило бы окно: на проводе по имени находят его первым.
fn main_of(change: &DocumentChange) -> Option<ObjectId> {
    let placed = change.placed_clips();
    // Главный клип документ называет последним.
    placed.last().map(|clip| ObjectId::Clip(clip.value()))
}

/// Первый вид графики появляется вместе со вторым: просили при этом о втором.
fn is_look_of(object: &ObjectId, change: &DocumentChange) -> bool {
    match (object, change) {
        (ObjectId::Look { look, .. }, DocumentChange::LookAdded { look: added }) => {
            look.as_str() == added.as_str()
        }
        _ => false,
    }
}

/// Части клипа, у которых есть свои номера.
fn numbered_parts(clip: &Clip) -> impl Iterator<Item = ObjectId> {
    let motions = clip.motions().as_slice().iter();
    let motions = motions.map(|motion| ObjectId::Motion(motion.id().value()));
    let folders = clip.effects().folders().iter();
    let folders = folders.map(|folder| ObjectId::EffectFolder(folder.id.value()));
    let shared = clip.effects().instances().iter();
    let shared = shared.filter_map(|effect| effect.shared());
    let shared = shared.map(|shared| ObjectId::SharedEffect(shared.id.value()));
    let link = clip.link().into_iter();
    let link = link.map(|link| ObjectId::LinkGroup(link.value()));
    motions.chain(folders).chain(shared).chain(link)
}

/// Постоянные имена последствий и что они значат.
pub const CONSEQUENCES: &[reasons::Reason] = &[
    reasons::Reason {
        name: TRACK_REMOVED,
        meaning: "Дорожка опустела и ушла сама.",
    },
    reasons::Reason {
        name: CLIP_REMOVED,
        meaning: "Вместе с названными ушёл и этот клип: его вытеснили или он принадлежал ушедшему.",
    },
    reasons::Reason {
        name: TRANSITION_REMOVED,
        meaning: "Переход ушёл: его склейки больше нет или на него не хватает материала.",
    },
    reasons::Reason {
        name: PROJECT_MATCHED,
        meaning: "Проект взял размер и частоту кадров у первого видео.",
    },
    reasons::Reason {
        name: PICTURE_CHANGED,
        meaning: "Порядок слоёв в новой графике сохранить не вышло: картинка могла измениться.",
    },
    reasons::Reason {
        name: LOST_ON_UNFOLD,
        meaning: "Назначенное самой графике на её содержимое не переходит. Что именно — дописано к имени после точки.",
    },
];

const TRACK_REMOVED: &str = "track.removed_when_empty";
const CLIP_REMOVED: &str = "clip.removed_along";
const TRANSITION_REMOVED: &str = "transition.removed_along";
const PROJECT_MATCHED: &str = "project.matched_to_clip";
const PICTURE_CHANGED: &str = "graphic.picture_changed";
const LOST_ON_UNFOLD: &str = "graphic.lost_on_unfold";

/// То, чего команда прямо не просила. `named` — объекты, которые она назвала сама.
pub(crate) fn consequences_of(
    difference: &[ModelTouched],
    change: &DocumentChange,
    named: &BTreeSet<ObjectId>,
) -> Vec<Consequence> {
    let removed = difference.iter();
    let removed = removed.filter(|touched| touched.change == ObjectChange::Removed);
    let removed = removed.map(|touched| object_name(touched.object));
    let removed = removed.filter(|object| !named.contains(object));
    let mut consequences: Vec<_> = removed
        .filter_map(|object| {
            let kind = match object.kind() {
                ObjectKind::Track => TRACK_REMOVED,
                ObjectKind::Clip => CLIP_REMOVED,
                ObjectKind::Transition => TRANSITION_REMOVED,
                _ => return None,
            };
            Some(Consequence {
                kind: kind.to_owned(),
                object: Some(object),
            })
        })
        .collect();
    told_by(change, &mut consequences);
    consequences
}

/// Последствия, о которых знает только сама правка.
fn told_by(change: &DocumentChange, consequences: &mut Vec<Consequence>) {
    let mut tell = |kind: String| {
        consequences.push(Consequence { kind, object: None });
    };
    match change {
        DocumentChange::ProjectMatchedToClip => tell(PROJECT_MATCHED.to_owned()),
        DocumentChange::CompoundFolded {
            picture: FoldedPicture::Changed,
            ..
        } => tell(PICTURE_CHANGED.to_owned()),
        DocumentChange::CompoundBrokenApart { lost, .. } => {
            for lost in lost {
                tell(format!("{LOST_ON_UNFOLD}.{}", word_of(*lost)));
            }
        }
        DocumentChange::Group(parts) => {
            for part in parts {
                told_by(part, consequences);
            }
        }
        _ => {}
    }
}

const fn word_of(lost: LostOnUnfold) -> &'static str {
    match lost {
        LostOnUnfold::Effects => "effects",
        LostOnUnfold::Masks => "masks",
        LostOnUnfold::Pins => "pins",
        LostOnUnfold::Copies => "copies",
        LostOnUnfold::Physics => "physics",
        LostOnUnfold::Look => "look",
        LostOnUnfold::Animation => "animation",
        LostOnUnfold::Fades => "fades",
        LostOnUnfold::Loudness => "loudness",
    }
}
