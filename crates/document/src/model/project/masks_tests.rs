//! Маски вместе с клипом: правка, отказ, копирование, разрез и смена длины.
use super::*;
use crate::model::{
    creative::EffectKind,
    effects::BuiltInEffect,
    fixtures::FixtureId,
    ids::EffectId,
    keyframe::KeyframeParameter,
    mask::{ContourPoint, MaskAnchor, MaskOperation, MaskShape, MaskVector},
    media::MediaKind,
    project::{ClipContent, LinkPolicy},
};
use crate::test_support::fixture_project;
use std::collections::BTreeSet;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Проект с клипом, у которого маска и на нём самом, и на его размытии.
fn masked() -> (Project, ClipId, EffectId) {
    let mut project = fixture_project(FixtureId::Demo);
    let clip = clip_with(&project, MediaKind::Video);
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let effect = project.add_clip_effect(clip, blur).unwrap();
    for (owner, shape) in [
        (MaskOwner::Clip, MaskShape::Rectangle),
        (MaskOwner::Effect(effect), MaskShape::Ellipse),
    ] {
        let template = MaskTemplate::centered(shape, (1920.0, 1080.0));
        let edit = MaskEdit::Add { owner, template };
        assert_eq!(
            project.edit_clip_mask(clip, edit, &Knowledge::default()),
            Ok(EditOutcome::Changed)
        );
    }
    (project, clip, effect)
}

fn clip_with(project: &Project, stream: MediaKind) -> ClipId {
    let mut clips = project.tracks().iter().flat_map(|track| track.clips());
    clips
        .find(|clip| matches!(clip.content(), ClipContent::Media(_)) && clip.stream() == stream)
        .unwrap()
        .id()
}

fn ids(project: &Project) -> Vec<u64> {
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    clips
        .flat_map(|clip| clip.all_masks().map(|(_, mask)| mask.id().value()))
        .collect()
}

fn assert_unique(ids: &[u64], expected: usize) {
    let unique: BTreeSet<_> = ids.iter().collect();
    assert_eq!((unique.len(), ids.len()), (expected, expected));
}

#[test]
fn a_mask_belongs_to_the_clip_or_to_one_effect() {
    let (mut project, id, effect) = masked();
    let clip = project.clip(id).unwrap();
    let of = |owner| clip.masks_of(owner).unwrap().masks()[0].clone();
    let own = of(MaskOwner::Clip);
    assert_eq!(own.shape(), MaskShape::Rectangle);
    assert_eq!(of(MaskOwner::Effect(effect)).shape(), MaskShape::Ellipse);
    let remove = MaskEdit::Remove { mask: own.id() };
    project
        .edit_clip_mask(id, remove.clone(), &Knowledge::default())
        .unwrap();
    assert_eq!(ids(&project).len(), 1);
    assert_eq!(
        project.edit_clip_mask(id, remove, &Knowledge::default()),
        Err(ClipOpError::MaskNotFound)
    );
    // Эффект уходит вместе со своей маской.
    project.remove_clip_effect(id, effect).unwrap();
    assert!(ids(&project).is_empty());
}

#[test]
fn a_refused_edit_changes_nothing() {
    let (mut project, id, effect) = masked();
    let before = project.clip(id).unwrap().clone();
    let empty = MaskTemplate {
        contour: Contour::default(),
        ..MaskTemplate::centered(MaskShape::Contour, (1920.0, 1080.0))
    };
    let add = |owner, template| MaskEdit::Add { owner, template };
    assert_eq!(
        project.edit_clip_mask(id, add(MaskOwner::Clip, empty), &Knowledge::default()),
        Err(ClipOpError::MaskShapeRejected)
    );
    let circle = MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0));
    project.remove_clip_effect(id, effect).unwrap();
    let missing = add(MaskOwner::Effect(effect), circle.clone());
    assert_eq!(
        project.edit_clip_mask(id, missing, &Knowledge::default()),
        Err(ClipOpError::EffectNotFound { effect })
    );
    assert_eq!(project.clip(id).unwrap().masks(), before.masks());
    let sound = clip_with(&project, MediaKind::Audio);
    assert_eq!(
        project.edit_clip_mask(sound, add(MaskOwner::Clip, circle), &Knowledge::default()),
        Err(ClipOpError::MaskTargetMismatch)
    );
    let mask = before.masks().masks()[0].id();
    let same = MaskEdit::Values {
        mask,
        values: vec![(MaskParameter::Feather, 0.0)],
    };
    assert_eq!(
        project.edit_clip_mask(id, same, &Knowledge::default()),
        Ok(EditOutcome::Unchanged)
    );
}

#[test]
fn copies_and_pieces_get_masks_of_their_own() {
    let (mut project, id, _) = masked();
    let clipboard = project.copy_clip_fragment(&[id]).unwrap();
    let end = project.clip(id).unwrap().end();
    project
        .paste_clip_fragment(&clipboard, secs(500.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    assert_unique(&ids(&project), 4);
    let start = project.clip(id).unwrap().start();
    let middle = Time::from_ticks((start.ticks() + end.ticks()) / 2);
    project.split_clip(id, middle).unwrap();
    assert_unique(&ids(&project), 6);
}

#[test]
fn pasted_attributes_carry_the_masks() {
    let (mut project, id, _) = masked();
    let clipboard = project.copy_clip_fragment(&[id]).unwrap();
    let copies = project.paste_clip_fragment(&clipboard, secs(500.0), LinkPolicy::IgnoreLinks);
    let other = copies.unwrap()[0];
    let (effect, own) = {
        let copy = project.clip(other).unwrap();
        let own = copy.masks().masks()[0].id();
        (copy.effects().instances()[0].id(), own)
    };
    project.remove_clip_effect(other, effect).unwrap();
    project
        .edit_clip_mask(other, MaskEdit::Remove { mask: own }, &Knowledge::default())
        .unwrap();
    assert_unique(&ids(&project), 2);
    project.paste_clip_attributes(&clipboard, &[other]).unwrap();
    assert_unique(&ids(&project), 4);
    assert_eq!(project.clip(other).unwrap().all_masks().count(), 2);
}

/// Ключи маски — такие же ключи клипа: видны в списке, правятся по адресу, режутся вместе с ним.
#[test]
fn mask_keys_live_with_the_clip() {
    let (mut project, id, _) = masked();
    let mask = project.clip(id).unwrap().masks().masks()[0].id();
    let parameter = KeyframeParameter::Mask {
        mask,
        parameter: MaskParameter::PositionX,
    };
    assert!(!project.clip(id).unwrap().is_animated());
    let end = project.clip(id).unwrap().duration();
    for (at, value) in [(Time::ZERO, 0.0), (end, 100.0)] {
        project.set_clip_keyframe(id, parameter, at, value).unwrap();
    }
    let clip = project.clip(id).unwrap();
    assert!(clip.is_animated());
    assert_eq!(clip.animated_parameters(), vec![parameter]);
    assert_eq!(
        clip.parameter_label(parameter).unwrap(),
        "Rectangle: Mask X"
    );
    let middle = Time::from_ticks(clip.start().ticks() + end.ticks() / 2);
    let shown = |project: &Project| {
        let clip = project.clip(id).unwrap();
        clip.parameter_at(parameter, middle)
            .unwrap()
            .number()
            .unwrap()
    };
    assert!((shown(&project) - 50.0).abs() < 0.1);
    let right = project.split_clip(id, middle).unwrap();
    let right = project.clip(right).unwrap();
    let moved = right.masks().masks()[0].value_at(MaskParameter::PositionX, Time::ZERO);
    assert!((moved.unwrap() - 50.0).abs() < 0.1);
}

#[test]
fn a_shape_key_must_lie_inside_the_clip() {
    let (mut project, id, _) = masked();
    let corner = |x, y| ContourPoint::corner(MaskVector::new(x, y));
    let contour = Contour::new(vec![corner(0.0, 0.0), corner(9.0, 0.0), corner(0.0, 9.0)]).unwrap();
    let template = MaskTemplate::drawn(&contour);
    let owner = MaskOwner::Clip;
    project
        .edit_clip_mask(id, MaskEdit::Add { owner, template }, &Knowledge::default())
        .unwrap();
    let clip = project.clip(id).unwrap();
    let mask = clip.masks().masks()[1].id();
    let late = clip.duration().checked_add(secs(1.0)).unwrap();
    let shape = |key| MaskEdit::Shape {
        mask,
        key: Some(key),
        contour: contour.clone(),
    };
    assert_eq!(
        project.edit_clip_mask(id, shape(late), &Knowledge::default()),
        Err(ClipOpError::Keyframe(KeyframeError::OutsideClip))
    );
    assert_eq!(
        project.edit_clip_mask(id, shape(secs(1.0)), &Knowledge::default()),
        Ok(EditOutcome::Changed)
    );
}

#[test]
fn the_anchor_change_uses_what_is_on_the_screen() {
    let (mut project, id, _) = masked();
    let clip = project.clip(id).unwrap();
    let (mut style, seen_at) = (clip.style().clone(), clip.start());
    let mask = clip.masks().masks()[0].clone();
    style.pos_x = 120.0;
    project
        .set_clip_style(id, style, &Knowledge::default())
        .unwrap();
    let settings = MaskSettings {
        anchor: MaskAnchor::Frame,
        ..mask.settings()
    };
    let mask = mask.id();
    let edit = MaskEdit::Settings {
        mask,
        settings,
        seen_at,
    };
    project
        .edit_clip_mask(id, edit, &Knowledge::default())
        .unwrap();
    let mask = project.clip(id).unwrap().mask(mask).unwrap();
    assert_eq!(mask.values().get(MaskParameter::PositionX), 120.0);
}

/// Цвет берут у картинки перед эффектом: у самого клипа её нет.
#[test]
fn a_colour_range_belongs_only_to_an_effect() {
    let (mut project, id, effect) = masked();
    let range = MaskTemplate::of_color([(MaskParameter::HueWidth, 40.0)]);
    let add = |owner| MaskEdit::Add {
        owner,
        template: range.clone(),
    };
    assert_eq!(
        project.edit_clip_mask(id, add(MaskOwner::Clip), &Knowledge::default()),
        Err(ClipOpError::MaskShapeRejected)
    );
    let owner = MaskOwner::Effect(effect);
    project
        .edit_clip_mask(id, add(owner), &Knowledge::default())
        .unwrap();
    let stack = project.clip(id).unwrap().masks_of(owner).unwrap().clone();
    let color = stack.masks().last().unwrap();
    assert_eq!(color.shape(), MaskShape::Color);
    let has = |parameter| color.parameters().any(|it| it == parameter);
    assert!(has(MaskParameter::Hue) && has(MaskParameter::Feather));
    assert!(!has(MaskParameter::PositionX) && !has(MaskParameter::Expansion));
    // К фигуре цвет присоединяется пересечением, а к смешанному списку — сложением.
    let shape = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
    assert_eq!(shape.joining(&stack).settings.operation, MaskOperation::Add);
}

/// Правки переезжают вместе со своими масками, а вид и маски самого клипа остаются на месте.
#[test]
fn pasted_effects_replace_only_the_effects() {
    let (mut project, id, _) = masked();
    let copied = project.copy_clip_fragment(&[id]).unwrap();
    let copies = project.paste_clip_fragment(&copied, secs(500.0), LinkPolicy::IgnoreLinks);
    let other = copies.unwrap()[0];
    let gray = EffectKind::from(BuiltInEffect::Monochrome);
    let gray = project.add_clip_effect(other, gray).unwrap();
    let before = project.clip(other).unwrap().clone();
    let pasted = project.paste_clip_effects(&copied, &[other]);
    assert_eq!(pasted, Ok(EditOutcome::Changed));
    let after = project.clip(other).unwrap();
    assert_eq!(after.masks(), before.masks());
    assert_eq!(after.style(), before.style());
    assert!(after.effects().instance(gray).is_none());
    let blur = &after.effects().instances()[0];
    assert_eq!(after.effects().instances().len(), 1);
    assert_eq!(blur.masks().masks()[0].shape(), MaskShape::Ellipse);
    assert_unique(&ids(&project), 4);
}

/// Копировать нечего — прежние правки остаются, а звук правок картинки не получает.
#[test]
fn an_empty_copy_or_a_sound_changes_nothing() {
    let (mut project, id, effect) = masked();
    let full = project.copy_clip_fragment(&[id]).unwrap();
    let sound = clip_with(&project, MediaKind::Audio);
    let pasted = project.paste_clip_effects(&full, &[sound]);
    assert_eq!(pasted, Ok(EditOutcome::Unchanged));
    let sound = project.copy_clip_fragment(&[sound]).unwrap();
    let refused = Err(ClipOpError::NoEffectsCopied);
    assert_eq!(project.paste_clip_effects(&sound, &[id]), refused);
    let clip = project.clip(id).unwrap();
    assert!(clip.effects().instance(effect).is_some());
}
