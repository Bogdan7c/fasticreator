//! Проверка списка изменений другим путём: каждый объект двух снимков сверяется целиком, а не по полям и указателям.
//! Клип сверяется в каждом месте, где у него своё: в основе, в виде графики и в формате кадра.
use crate::editor::EditorCommand;
use crate::model::{
    clip_style::StyleEdit,
    creative::{EffectStack, Transition},
    difference::{DocumentObject, ObjectChange, Property, Touched},
    frame_place::OwnPlace,
    ids::{ClipId, CompoundId, TrackId},
    keyframe::StyleParameter,
    marker::Marker,
    media::MediaSource,
    project::{Clip, Compound, FrameFormat, Look, Place, Project, SequenceId},
    sound_mix::TrackMix,
};
use property::Id;
use std::collections::{BTreeMap, BTreeSet};

/// Объект целиком, как его сравнивает сама модель.
#[derive(PartialEq)]
enum Whole<'a> {
    /// Дорожка без своих клипов: они объекты сами по себе.
    Track(&'a str, [bool; 3], TrackMix, &'a EffectStack),
    /// Клип вместе с дорожкой, на которой стоит.
    Clip(TrackId, &'a Clip),
    Marker(&'a Marker),
    Transition(&'a Transition),
    Compound(&'a Compound),
    Look(&'a str),
    Format(&'a FrameFormat),
    Media(&'a MediaSource),
}

/// Объект и место, к которому относятся его настройки.
type Address = (DocumentObject, Place);

/// Все виды всех график.
fn looks(document: &Project) -> impl Iterator<Item = (CompoundId, &Look)> {
    let compounds = document.compounds().iter();
    compounds.flat_map(|one| one.looks().iter().map(|look| (one.id(), look)))
}

fn place_of(compound: CompoundId, look: &Look) -> Place {
    Place {
        look: Some(look.id()),
        ..Place::of(SequenceId::Compound(compound))
    }
}

/// Что в снимке есть, по номерам, и где оно стоит.
fn objects(document: &Project) -> BTreeMap<DocumentObject, (Place, Whole<'_>)> {
    let mut known = BTreeMap::new();
    for (sequence, montage) in document.sequences() {
        let place = Place::of(sequence);
        for track in montage.tracks() {
            let switches = [track.visible(), track.locked(), track.muted()];
            let own = Whole::Track(track.name(), switches, track.mix(), track.effects());
            known.insert(DocumentObject::Track(track.id()), (place, own));
            known.extend(track.clips().iter().map(|clip| {
                let placed = Whole::Clip(track.id(), clip);
                (DocumentObject::Clip(clip.id()), (place, placed))
            }));
        }
        known.extend(montage.markers().iter().map(|one| {
            let marker = DocumentObject::Marker(one.id());
            (marker, (place, Whole::Marker(one)))
        }));
        known.extend(montage.transitions().iter().map(|one| {
            let transition = DocumentObject::Transition(one.id());
            (transition, (place, Whole::Transition(one)))
        }));
    }
    known.extend(looks(document).map(|(compound, look)| {
        let place = place_of(compound, look);
        let look_id = look.id();
        let object = DocumentObject::Look {
            compound,
            look: look_id,
        };
        (object, (place, Whole::Look(look.name())))
    }));
    let compounds = document.compounds().iter();
    let compounds = compounds.map(|one| (DocumentObject::Compound(one.id()), Whole::Compound(one)));
    let sources = document.media_sources().iter();
    let sources = sources.map(|one| (DocumentObject::Media(one.id()), Whole::Media(one)));
    let formats = document.formats().iter();
    let formats = formats.map(|one| (DocumentObject::Format(one.id()), Whole::Format(one)));
    let everywhere = compounds.chain(sources).chain(formats);
    known.extend(everywhere.map(|(object, whole)| (object, (Place::MAIN, whole))));
    known
}

/// Клипы, у которых в виде графики есть своё, и все их форматы, а ещё своё в форматах у клипов основы. По этим адресам
/// сверяют оба снимка: своё могло и появиться, и уйти.
fn own_places(both: [&Project; 2]) -> BTreeSet<(ClipId, Place)> {
    let formats = both.map(|document| document.formats().iter().map(FrameFormat::id));
    let formats: BTreeSet<Id> = formats.into_iter().flatten().collect();
    let within = |place: Place, format: Id| Place {
        format: Some(format),
        ..place
    };
    let mut own = BTreeSet::new();
    for document in both {
        for (sequence, montage) in document.sequences() {
            for clip in montage.clips() {
                let places = clip.frames().iter();
                let places = places.map(|(format, _)| within(Place::of(sequence), format));
                own.extend(places.map(|place| (clip.id(), place)));
            }
        }
        for (compound, look) in looks(document) {
            let place = place_of(compound, look);
            for clip in look.clips() {
                own.insert((clip.id(), place));
                own.extend(formats.iter().map(|one| (clip.id(), within(place, *one))));
            }
        }
    }
    own
}

/// Клип, каким его видно в виде из места `place`. Без своего он такой же, как в основе.
fn clip_in(document: &Project, clip: ClipId, place: Place) -> Option<&Clip> {
    let mut known = looks(document);
    let look = known.find(|(compound, look)| {
        place.sequence == SequenceId::Compound(*compound) && place.look == Some(look.id())
    });
    let own = look.and_then(|(_, look)| look.clips().find(|one| one.id() == clip));
    let mut base = document.montage(place.sequence)?.clips();
    own.or_else(|| base.find(|one| one.id() == clip))
}

/// То, что лежит на клипе и названо само по себе, а не как его свойство.
fn parts(clip: &Clip) -> Vec<DocumentObject> {
    let id = clip.id();
    let effects = clip.effects().instances().iter();
    let effects = effects.map(|one| DocumentObject::Effect(one.id()));
    let masks = clip.all_masks();
    let masks = masks.map(|(_, mask)| DocumentObject::Mask(mask.id()));
    let pins = clip.pins().into_iter().flat_map(|pins| pins.numbers());
    let pins = pins.map(|pin| DocumentObject::Pin { clip: id, pin });
    let zones = clip.copies().into_iter().flat_map(|copies| copies.zones());
    let zones = zones.map(|zone| DocumentObject::Zone { clip: id, zone });
    let forces = clip.simulation().into_iter();
    let forces = forces.flat_map(|particles| particles.forces());
    let forces = forces.map(|force| DocumentObject::Force { clip: id, force });
    let marks = pins.chain(zones).chain(forces);
    effects.chain(masks).chain(marks).collect()
}

/// Названо ли что-нибудь из того, что лежит внутри объекта: само свойство объекта тогда могло и не поменяться.
fn is_named_inside(
    named: &BTreeMap<Address, &ObjectChange>,
    (object, place): Address,
    versions: [Option<&Whole<'_>>; 2],
) -> bool {
    versions.into_iter().flatten().any(|whole| match whole {
        Whole::Clip(_, clip) => {
            let mut inside = parts(clip).into_iter();
            let is_framed = |(one, at): &Address| {
                let base = Place {
                    format: None,
                    ..*at
                };
                *one == object && base == place && at.format.is_some()
            };
            inside.any(|part| named.contains_key(&(part, place))) || named.keys().any(is_framed)
        }
        Whole::Track(_, _, _, effects) => effects.instances().iter().any(|effect| {
            let effect = DocumentObject::Effect(effect.id());
            named.contains_key(&(effect, place))
        }),
        Whole::Compound(compound) => named
            .keys()
            .any(|(_, at)| at.look.is_some() && at.sequence == SequenceId::Compound(compound.id())),
        _ => false,
    })
}

/// Верно ли назван объект, который был `was`, а стал `now`.
fn is_told_right(
    named: &BTreeMap<Address, &ObjectChange>,
    address: Address,
    [was, now]: [Option<&Whole<'_>>; 2],
) -> bool {
    let change = named.get(&address).copied();
    match (was, now) {
        (None, _) => change == Some(&ObjectChange::Created),
        (_, None) => change == Some(&ObjectChange::Removed),
        (Some(before), Some(after)) => {
            let is_named = matches!(change, Some(ObjectChange::Changed(_)));
            let is_told = is_named || is_named_inside(named, address, [was, now]);
            (before != after) == is_told
        }
    }
}

/// То же о своём у клипа в виде или формате `place`.
fn is_own_told_right(
    named: &BTreeMap<Address, &ObjectChange>,
    (clip, place): (ClipId, Place),
    both: [&Project; 2],
) -> bool {
    let address = (DocumentObject::Clip(clip), place);
    let clips = both.map(|document| clip_in(document, clip, place));
    let Some(format) = place.format else {
        // Дорожка у всех видов одна, и называет её основа.
        let same = TrackId::from_value(0);
        let wholes = clips.map(|clip| clip.map(|clip| Whole::Clip(same, clip)));
        return is_told_right(named, address, wholes.each_ref().map(Option::as_ref));
    };
    let change = named.get(&address).copied();
    match clips {
        [Some(was), Some(now)] => {
            let [was, now] =
                [was, now].map(|clip| -> Option<&OwnPlace> { clip.frames().own(format) });
            (was != now) == matches!(change, Some(ObjectChange::Changed(_)))
        }
        // Новый клип и ушедший названы целиком.
        _ => change.is_none(),
    }
}

/// Чем названное расходится с настоящим. `None` — названо ровно то, что поменялось.
pub(super) fn misnamed(before: &Project, after: &Project) -> Option<String> {
    let touched = after.touched_since(before);
    if touched.is_empty() != (before == after) {
        return Some(format!(
            "названо {touched:?}, а документы равны: {}",
            before == after
        ));
    }
    let named: BTreeMap<Address, _> = touched
        .iter()
        .map(|one| ((one.object, one.place), &one.change))
        .collect();
    if named.len() != touched.len() {
        return Some(format!("объект назван дважды: {touched:?}"));
    }
    let (was, now) = (objects(before), objects(after));
    let all: BTreeSet<_> = was.keys().chain(now.keys()).copied().collect();
    let mut known = BTreeSet::new();
    let mut wrong = Vec::new();
    for object in all {
        let versions = [was.get(&object), now.get(&object)];
        let [_, latest] = versions;
        // Объект, перешедший в другой монтаж, назван там, где он теперь.
        let Some((place, _)) = latest.or(versions[0]) else {
            continue;
        };
        let address = (object, *place);
        known.insert(address);
        let versions = versions.map(|one| one.map(|(_, whole)| whole));
        if !is_told_right(&named, address, versions) {
            wrong.push(address);
        }
    }
    let both = [before, after];
    for own in own_places(both) {
        let address = (DocumentObject::Clip(own.0), own.1);
        known.insert(address);
        if !is_own_told_right(&named, own, both) {
            wrong.push(address);
        }
    }
    let invented = named.keys().filter(|(object, _)| {
        !matches!(
            object,
            DocumentObject::Project
                | DocumentObject::Table(_)
                | DocumentObject::Tracked(_)
                | DocumentObject::Effect(_)
                | DocumentObject::Mask(_)
                | DocumentObject::Pin { .. }
                | DocumentObject::Zone { .. }
                | DocumentObject::Force { .. }
        )
    });
    wrong.extend(invented.filter(|address| !known.contains(*address)));
    let first = wrong.first()?;
    Some(format!("{first:?} назван неверно: {:?}", named.get(first)))
}

/// Столы окна отличают три ответа: правка, «и так уже было» и отказ. Причину отказа человек видит всегда.
#[test]
fn an_edit_a_repeat_and_a_refusal_are_told_apart() {
    let mut window = super::editing_tests::Window::new();
    let clip = window.video(0);
    let app = window.app();
    let faded = |clip, percent| EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, percent)],
    };
    let done = app.changed_by(faded(clip, 40.0)).unwrap();
    let object = DocumentObject::Clip(clip);
    let opacity = Property::Knob(Id::new("opacity").unwrap());
    let change = ObjectChange::Changed(vec![opacity]);
    let place = Place::MAIN;
    let expected = Touched {
        object,
        place,
        change,
    };
    assert_eq!(done.touched(), [expected]);

    let revision = app.controller.revision();
    assert!(app.changed_by(faded(clip, 40.0)).is_none());
    let repeated = app.carry_out(faded(clip, 40.0)).unwrap();
    assert!(repeated.is_unchanged() && repeated.touched().is_empty());
    assert_eq!(app.state.last_notice, None);

    let gone = ClipId::from_value(u64::MAX);
    assert!(app.carry_out(faded(gone, 40.0)).is_none());
    assert!(app.state.last_notice.is_some(), "отказ без причины");
    assert_eq!(app.controller.revision(), revision);
}
