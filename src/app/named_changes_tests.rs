//! Проверка списка изменений другим путём: каждый объект двух снимков сверяется целиком, а не по полям и указателям.
use crate::editor::EditorCommand;
use crate::model::{
    clip_style::StyleEdit,
    creative::{EffectStack, Transition},
    difference::{DocumentObject, ObjectChange, Property, Touched},
    ids::{ClipId, TrackId},
    keyframe::StyleParameter,
    marker::Marker,
    media::MediaSource,
    project::{Clip, Compound, Project},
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
    Media(&'a MediaSource),
}

/// Что в снимке есть, по номерам.
fn objects(document: &Project) -> BTreeMap<DocumentObject, Whole<'_>> {
    let mut known = BTreeMap::new();
    for (_, montage) in document.sequences() {
        for track in montage.tracks() {
            let switches = [track.visible(), track.locked(), track.muted()];
            let own = Whole::Track(track.name(), switches, track.mix(), track.effects());
            known.insert(DocumentObject::Track(track.id()), own);
            known.extend(track.clips().iter().map(|clip| {
                let placed = Whole::Clip(track.id(), clip);
                (DocumentObject::Clip(clip.id()), placed)
            }));
        }
        let markers = montage.markers().iter();
        known.extend(markers.map(|one| (DocumentObject::Marker(one.id()), Whole::Marker(one))));
        let transitions = montage.transitions().iter();
        known.extend(
            transitions.map(|one| (DocumentObject::Transition(one.id()), Whole::Transition(one))),
        );
    }
    let compounds = document.compounds().iter();
    known.extend(compounds.map(|one| (DocumentObject::Compound(one.id()), Whole::Compound(one))));
    let sources = document.media_sources().iter();
    known.extend(sources.map(|one| (DocumentObject::Media(one.id()), Whole::Media(one))));
    known
}

/// Эффекты и маски клипа: их правка называет их самих, а не клип.
fn parts(clip: &Clip) -> impl Iterator<Item = DocumentObject> {
    let effects = clip.effects().instances().iter();
    let effects = effects.map(|one| DocumentObject::Effect(one.id()));
    let masks = clip.all_masks();
    effects.chain(masks.map(|(_, mask)| DocumentObject::Mask(mask.id())))
}

fn parts_of(document: &Project, object: DocumentObject) -> Vec<DocumentObject> {
    let montages = document.sequences();
    let mut tracks = montages.flat_map(|(_, montage)| montage.tracks());
    match object {
        DocumentObject::Clip(id) => {
            let clip = tracks
                .flat_map(|track| track.clips())
                .find(|clip| clip.id() == id);
            clip.into_iter().flat_map(parts).collect()
        }
        DocumentObject::Track(id) => {
            let track = tracks.find(|track| track.id() == id);
            let effects = track
                .into_iter()
                .flat_map(|track| track.effects().instances());
            effects
                .map(|one| DocumentObject::Effect(one.id()))
                .collect()
        }
        _ => Vec::new(),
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
    let named: BTreeMap<_, _> = touched
        .iter()
        .map(|one| (one.object, &one.change))
        .collect();
    if named.len() != touched.len() {
        return Some(format!("объект назван дважды: {touched:?}"));
    }
    let (was, now) = (objects(before), objects(after));
    let all: BTreeSet<_> = was.keys().chain(now.keys()).copied().collect();
    let wrong = all.iter().find(|object| {
        let change = named.get(*object).copied();
        match (was.get(*object), now.get(*object)) {
            (None, _) => change != Some(&ObjectChange::Created),
            (_, None) => change != Some(&ObjectChange::Removed),
            (Some(was), Some(now)) => {
                let inside = [before, after].map(|document| parts_of(document, **object));
                let inside = inside.iter().flatten().any(|part| named.contains_key(part));
                let is_named = matches!(change, Some(ObjectChange::Changed(_)));
                (was != now) != (is_named || inside)
            }
        }
    });
    let invented = named.keys().find(|object| {
        let is_part = matches!(object, DocumentObject::Effect(_) | DocumentObject::Mask(_));
        let has_own_list = !matches!(
            object,
            DocumentObject::Project | DocumentObject::Table(_) | DocumentObject::Tracked(_)
        );
        has_own_list && !is_part && !all.contains(*object)
    });
    let wrong = wrong.or(invented)?;
    Some(format!("{wrong:?} назван неверно: {:?}", named.get(wrong)))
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
    assert_eq!(done.touched(), [Touched { object, change }]);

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
