//! Результат правки называет всё, что стало другим: и то, о чём просили, и то, что случилось само.
use super::compounds::fold;
use super::*;
use crate::{
    editor::{CommandOutcome, GestureOutcome, HistoryOutcome},
    model::{
        clip_style::StyleEdit,
        difference::{DocumentObject, ObjectChange, Property, Touched},
        effects::BuiltInEffect,
        keyframe::{KeyframeParameter, StyleParameter},
        mask::{MaskOwner, MaskShape, MaskTemplate},
        media::MediaSourceSpec,
        project::{LinkPolicy, MaskEdit, Material, Place, SourceEdit},
        shape::{Shape, ShapeKind},
    },
    test_support::knob,
};
use effect_catalog::KnobValues;

fn done(test: &mut TestDocument, command: EditorCommand) -> CommandOutcome {
    test.controller.apply(command).expect("правка проходит")
}

const fn at(place: Place, object: DocumentObject, change: ObjectChange) -> Touched {
    Touched {
        object,
        place,
        change,
    }
}

pub(super) fn changed(object: DocumentObject, properties: &[Property]) -> Touched {
    changed_at(Place::MAIN, object, properties)
}

pub(super) fn changed_at(place: Place, object: DocumentObject, properties: &[Property]) -> Touched {
    at(place, object, ObjectChange::Changed(properties.to_vec()))
}

const fn removed(object: DocumentObject) -> Touched {
    at(Place::MAIN, object, ObjectChange::Removed)
}

pub(super) const fn appeared(object: DocumentObject) -> Touched {
    at(Place::MAIN, object, ObjectChange::Created)
}

fn faded(clip: ClipId, opacity: f64) -> EditorCommand {
    EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, opacity)],
    }
}

/// Клип унесли с дорожки, и она ушла сама, а соседняя получила её номер. Команда об этом не говорила, а результат говорит.
#[test]
fn a_track_that_left_by_itself_is_named() {
    let mut test = test_document();
    let title = test.controller.document().track(test.text_track).unwrap();
    let title = title.clips()[0].id();
    let spec = ClipSpec::text("Second", "Second", range(0.0, 2.0));
    let second = done(&mut test, EditorCommand::ConnectClip { spec });
    let second = second.change().placed_clips()[0];
    let document = test.controller.document();
    let mut tracks = document.tracks().iter();
    let home = tracks.find(|track| track.clips().iter().any(|clip| clip.id() == second));
    let home = home.expect("у титра есть дорожка").id();
    let command = EditorCommand::MoveClip {
        clip: title,
        to_track: home,
        start: seconds(10.0),
    };
    let moved = done(&mut test, command);
    let place = [Property::Field("track"), Property::Field("timeline")];
    assert_eq!(
        moved.touched(),
        [
            // Дорожки пронумерованы подряд: оставшаяся стала первой.
            changed(DocumentObject::Track(home), &[Property::Field("name")]),
            removed(DocumentObject::Track(test.text_track)),
            changed(DocumentObject::Clip(title), &place),
        ]
    );
    // Отмена называет обратное: дорожка снова появилась.
    let HistoryOutcome::Restored(undone) = test.controller.undo().unwrap() else {
        panic!("отменять есть что");
    };
    let created: Vec<_> = undone.created().collect();
    assert_eq!(created, [DocumentObject::Track(test.text_track)]);
}

/// Названо именно то свойство, которое меняли.
#[test]
fn an_edit_names_the_very_property_it_changed() {
    let mut test = test_document();
    let clip = test.video_clip;
    let opacity = StyleParameter::Opacity.described().knob().id();
    let only = |object, property| vec![changed(object, &[property])];
    let of_clip = DocumentObject::Clip(clip);

    let faded_once = done(&mut test, faded(clip, 40.0));
    assert_eq!(faded_once.touched(), only(of_clip, Property::Knob(opacity)));
    let same = done(&mut test, faded(clip, 40.0));
    assert!(same.is_unchanged() && same.touched().is_empty());

    let key = EditorCommand::SetClipKeyframe {
        clip,
        parameter: KeyframeParameter::Style(StyleParameter::Opacity),
        at: seconds(1.0),
        value: 10.0.into(),
    };
    let keyed = done(&mut test, key);
    assert_eq!(keyed.touched(), only(of_clip, Property::Keys(opacity)));

    let edits = vec![SettingsEdit::Channels(1)];
    let settings = done(&mut test, EditorCommand::EditProjectSettings { edits });
    let channels = only(DocumentObject::Project, Property::Field("channels"));
    assert_eq!(settings.touched(), channels);

    let add = EditorCommand::AddClipEffect {
        clip,
        kind: BuiltInEffect::Correction.into(),
        placement: crate::model::creative::EffectPlacement::Last,
    };
    let added = done(&mut test, add);
    let created: Vec<_> = added.created().collect();
    let [DocumentObject::Effect(effect)] = created[..] else {
        panic!("появился один эффект: {added:?}");
    };
    assert_eq!(
        added.touched().last(),
        Some(&changed(of_clip, &[Property::Field("effects")]))
    );
    let turned = EditorCommand::SetClipEffectKnobs {
        clip,
        effect,
        values: KnobValues::from([(knob("exposure"), 1.0.into())]),
    };
    let turned = done(&mut test, turned);
    let of_effect = DocumentObject::Effect(effect);
    assert_eq!(
        turned.touched(),
        only(of_effect, Property::Knob(knob("exposure")))
    );

    let mask = MaskEdit::Add {
        owner: MaskOwner::Effect(effect),
        template: MaskTemplate::centered(MaskShape::Ellipse, (200.0, 100.0)),
    };
    let masked = done(&mut test, EditorCommand::EditClipMask { clip, edit: mask });
    let DocumentChange::MaskAdded { mask, .. } = *masked.change() else {
        panic!("маска встала: {masked:?}");
    };
    let expected = [
        appeared(DocumentObject::Mask(mask)),
        changed(of_effect, &[Property::Field("masks")]),
    ];
    assert_eq!(masked.touched(), expected);
}

/// Правка внутри закрытой графики подвинула её копию снаружи: середина осталась серединой.
#[test]
fn a_graphic_that_kept_its_middle_is_named() {
    let mut test = test_document();
    let star = Shape::new(ShapeKind::Star);
    let stars = [0, 1].map(|_| {
        let spec = ClipSpec::shape(star.clone(), range(0.0, 4.0));
        let placed = done(&mut test, EditorCommand::ConnectClip { spec });
        placed.change().placed_clips()[0]
    });
    let (inside, outer) = fold(&mut test.controller, stars.to_vec());
    let aside = EditorCommand::EditClipStyle {
        clip: stars[0],
        edits: vec![StyleEdit::Number(StyleParameter::PositionX, 300.0)],
    };
    let editor = test.controller.editor_mut();
    let moved = editor.apply(Place::of(inside), aside).unwrap().touched();
    let names: Vec<_> = moved.iter().map(|one| one.object).collect();
    let both = [stars[0], outer].map(DocumentObject::Clip);
    assert_eq!(names, both, "{moved:?}");
    let ObjectChange::Changed(properties) = &moved[1].change else {
        panic!("копия осталась на месте: {moved:?}");
    };
    assert!(
        properties.contains(&Property::Field("pivot")),
        "{properties:?}"
    );
}

/// Поставленное по просьбе не путается с половиной клипа, который вставка разрезала по дороге.
#[test]
fn a_clip_cut_in_passing_is_not_a_placed_one() {
    let mut test = test_document();
    let streams = crate::model::media::MediaStreams {
        video: true,
        audio: false,
    };
    let spec = MediaSourceSpec::new("late.mp4", streams, seconds(2.0));
    let added = done(&mut test, EditorCommand::AddMediaSource { spec });
    let DocumentChange::MediaSourceAdded { media } = *added.change() else {
        panic!("источник добавлен: {added:?}");
    };
    let inserted = done(
        &mut test,
        EditorCommand::PlaceSource {
            material: Material::Media(media),
            edit: SourceEdit::Insert,
            at: seconds(1.0),
            links: LinkPolicy::PreserveLinks,
        },
    );
    let placed = inserted.change().placed_clips();
    let [placed] = placed[..] else {
        panic!("просили один клип: {placed:?}");
    };
    let clip = test.controller.document().clip(placed).unwrap();
    assert_eq!(clip.media_source(), Some(media));
    let created = inserted.created();
    let clips = created.filter(|object| matches!(object, DocumentObject::Clip(_)));
    assert!(
        clips.count() > 1,
        "половины названы созданными: {inserted:?}"
    );
}

/// Итог жеста — разница с тем, что было до него, а не последний его шаг.
#[test]
fn a_finished_gesture_names_everything_the_hand_did() {
    let mut test = test_document();
    let (video, audio) = (test.video_clip, test.audio_clip);
    test.controller.begin_gesture().unwrap();
    done(&mut test, faded(video, 20.0));
    let step = done(&mut test, faded(audio, 30.0));
    assert_eq!(step.touched().len(), 1, "шаг говорит только о себе");
    let GestureOutcome::Committed(whole) = test.controller.commit_gesture() else {
        panic!("рука двигалась");
    };
    let names: Vec<_> = whole.touched().iter().map(|one| one.object).collect();
    assert_eq!(names, [video, audio].map(DocumentObject::Clip));
}
