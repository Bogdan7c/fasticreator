//! Профиль цвета файла доходит до движка, в том числе внутрь составного клипа.
use super::*;
use crate::model::source_color::SourceColor;
use crate::test_support::DirectEdits;
use color::Profile;

fn set_profile(montage: &mut Montage, profile: Profile) {
    let color = SourceColor::Profile(profile);
    let sources = [montage.media];
    montage.project.set_source_color(&sources, color).unwrap();
}

fn shown_profile(timeline: &Timeline) -> Option<Profile> {
    match &timeline.visual_tracks[0].clips[0].content {
        VisualContent::Media(segment) => match &segment.material {
            Material::File(_) => segment.profile,
            Material::Montage(inside) => shown_profile(inside),
            Material::Silence => None,
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_clip_is_developed_with_the_profile_of_its_file() {
    let mut montage = montage();
    montage.add(MediaKind::Video, range(0.0, 4.0), 0.0);
    assert_eq!(shown_profile(&montage.build()), None);
    let before = PlaybackPlan::snapshot(&montage.project).unwrap();
    set_profile(&mut montage, Profile::VLog);
    assert_eq!(shown_profile(&montage.build()), Some(Profile::VLog));
    // Стоящий на паузе кадр обязан обновиться.
    let after = PlaybackPlan::snapshot(&montage.project).unwrap();
    assert!(!before.has_same_playback_as(&after));
}

#[test]
fn a_compound_clip_notices_the_new_profile() {
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(0.0, 4.0), 0.0);
    let links = LinkPolicy::PreserveLinks;
    montage.project.fold_into_compound(&[clip], links).unwrap();
    let mut builder = TimelineBuilder::default();
    let mut build = |project: &Project| {
        let plan = Arc::new(PlaybackPlan::snapshot(project).unwrap());
        builder.build(
            &plan,
            &HashSet::new(),
            &Arc::default(),
            &shelf(),
            &Default::default(),
        )
    };
    assert_eq!(shown_profile(&build(&montage.project)), None);
    set_profile(&mut montage, Profile::SLog3);
    let profile = shown_profile(&build(&montage.project));
    assert_eq!(profile, Some(Profile::SLog3));
}
