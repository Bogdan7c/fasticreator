use super::*;
use crate::model::effects::BuiltInEffect;
use crate::model::project::Project;
use crate::test_support::tuned;

fn built_in(effect: BuiltInEffect) -> EffectKind {
    EffectKind::from(effect)
}

#[test]
fn a_track_effect_is_added_tuned_switched_and_removed() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Audio, "A1");
    let change = |project: &mut Project, change| project.change_track_effects(track, change);
    let stack = |project: &Project| project.tracks()[0].effects().clone();
    let add = TrackEffectChange::Add(built_in(BuiltInEffect::HighPass));
    assert_eq!(change(&mut project, add), Ok(EditOutcome::Changed));
    let effect = stack(&project).instances()[0].id();

    let tuned = tuned(BuiltInEffect::HighPass, "frequency", 300.0);
    let adjust = TrackEffectChange::Adjust {
        effect,
        kind: tuned,
    };
    let twice = [0, 1].map(|_| change(&mut project, adjust.clone()));
    assert_eq!(
        twice,
        [Ok(EditOutcome::Changed), Ok(EditOutcome::Unchanged)]
    );
    let off = TrackEffectChange::Switch {
        effect,
        enabled: false,
    };
    assert_eq!(change(&mut project, off), Ok(EditOutcome::Changed));
    assert!(!stack(&project).instances()[0].enabled());
    let remove = TrackEffectChange::Remove(effect);
    assert_eq!(
        change(&mut project, remove.clone()),
        Ok(EditOutcome::Changed)
    );
    let missing = Err(ClipOpError::EffectNotFound { effect });
    assert_eq!(change(&mut project, remove), missing);
}

#[test]
fn pictures_take_no_track_effects_and_sound_takes_no_picture_ones() {
    let mut project = Project::new(Default::default());
    let video = project.add_track(TrackKind::Video, "V1");
    let audio = project.add_track(TrackKind::Audio, "A1");
    let add = |effect| TrackEffectChange::Add(built_in(effect));
    assert_eq!(
        project.change_track_effects(video, add(BuiltInEffect::HighPass)),
        Err(ClipOpError::TrackKindMismatch)
    );
    assert_eq!(
        project.change_track_effects(audio, add(BuiltInEffect::Tint)),
        Err(ClipOpError::EffectUnsupportedForClip)
    );
    let tracks = project.tracks().iter();
    assert!(
        tracks
            .into_iter()
            .all(|track| track.effects().instances().is_empty())
    );
}
