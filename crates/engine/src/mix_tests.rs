//! Громкость, баланс и соло дорожек на пути от документа до движка.
use super::*;
use crate::model::sound_mix::{Balance as DocumentBalance, Volume};
use crate::model::{creative::EffectKind, effects::BuiltInEffect, project::TrackState};
use crate::test_support::DirectEdits;

/// Две звуковые дорожки с клипом на каждой: верхняя и нижняя.
fn two_tracks() -> (Montage, [TrackId; 2]) {
    let mut montage = montage();
    let upper = montage.audio;
    montage.add(MediaKind::Audio, range(0.0, 4.0), 0.0);
    let lower = montage.project.add_track(TrackKind::Audio, "A2");
    montage.audio = lower;
    montage.add(MediaKind::Audio, range(0.0, 4.0), 10.0);
    (montage, [upper, lower])
}

fn set(montage: &mut Montage, track: TrackId, state: TrackState) {
    montage.project.set_track_state(track, state).unwrap();
}

#[test]
fn track_mix_and_master_reach_the_engine() {
    let (mut montage, [upper, lower]) = two_tracks();
    set(
        &mut montage,
        upper,
        TrackState::Volume(Volume::from_db(-60.0)),
    );
    set(
        &mut montage,
        lower,
        TrackState::Balance(DocumentBalance::from_percent(-50.0)),
    );
    let settings = montage.project.settings();
    let audio = settings.audio().with_master(Volume::from_db(-20.0));
    montage.project.set_settings(settings.with_audio(audio));
    let timeline = montage.build();
    let track = |id: TrackId| {
        let mut tracks = timeline.audio_tracks.iter();
        tracks.find(|track| track.id == id.value()).unwrap().clone()
    };
    assert_eq!(track(upper).gain, 0.0);
    assert_eq!(track(lower).balance.gains(), [1.0, 0.5]);
    assert!((timeline.master.gain - 0.1).abs() < 1e-6);
    // Клип находит свою дорожку по высоте.
    let heights: Vec<_> = timeline
        .audio_clips
        .iter()
        .map(|clip| clip.height)
        .collect();
    assert!(heights.contains(&track(upper).height) && heights.contains(&track(lower).height));
}

#[test]
fn solo_silences_other_clips_but_not_their_layers() {
    let (mut montage, [_, lower]) = two_tracks();
    // Слой над обеими дорожками: он меняет и то, что слушают в соло.
    let project = &mut montage.project;
    let place = project.layer_place(MediaKind::Audio, range(0.0, 4.0), None);
    let effect = EffectKind::from(BuiltInEffect::LowPass);
    project
        .insert_effect_layer(effect, range(0.0, 4.0), place.unwrap())
        .unwrap();
    set(&mut montage, lower, TrackState::Solo(true));
    let heard = |timeline: &Timeline| -> Vec<u64> {
        let tracks = timeline.audio_tracks.iter();
        tracks
            .filter(|track| track.gain > 0.0)
            .filter(|track| {
                let mut clips = timeline.audio_clips.iter();
                clips.any(|clip| clip.height == track.height)
            })
            .map(|track| track.id)
            .collect()
    };
    let timeline = montage.build();
    assert_eq!(heard(&timeline), [lower.value()]);
    assert_eq!(timeline.audio_layers.len(), 1);
    // Выключенная дорожка молчит, даже если на ней соло.
    set(&mut montage, lower, TrackState::Muted(true));
    assert_eq!(heard(&montage.build()), Vec::<u64>::new());
}

/// Соло осталось на дорожке, с которой сняли клип: её держит громкость. Слушать на ней нечего, и остальные звучат. Вернётся клип —
/// отметка подействует снова.
#[test]
fn solo_without_a_sound_of_its_own_silences_nobody() {
    let (mut montage, [upper, lower]) = two_tracks();
    set(&mut montage, lower, TrackState::Solo(true));
    set(
        &mut montage,
        lower,
        TrackState::Volume(Volume::from_db(-6.0)),
    );
    let gain = |montage: &Montage, track: TrackId| {
        let timeline = montage.build();
        let mut tracks = timeline.audio_tracks.iter();
        let track = tracks.find(|known| known.id == track.value());
        track.map(|track| track.gain)
    };
    assert_eq!(gain(&montage, upper), Some(0.0));
    let clip = montage.project.track(lower).unwrap().clips()[0].id();
    let enable = |montage: &mut Montage, enabled| {
        let project = &mut montage.project;
        project
            .set_clips_enabled(&[clip], enabled, LinkPolicy::IgnoreLinks)
            .unwrap();
    };
    // Выключенный клип не звучит и сам, поэтому слушать на дорожке тоже нечего.
    enable(&mut montage, false);
    assert_eq!(gain(&montage, upper), Some(1.0));
    enable(&mut montage, true);
    assert_eq!(gain(&montage, upper), Some(0.0));
    montage.project.delete_clip(clip).unwrap();
    let kept = montage.project.track(lower).unwrap();
    assert!(kept.mix().solo && kept.clips().is_empty());
    assert_eq!(gain(&montage, upper), Some(1.0));
    montage.audio = lower;
    montage.add(MediaKind::Audio, range(1.0, 3.0), 0.0);
    assert_eq!(gain(&montage, upper), Some(0.0));
}

/// Ползунок снаружи не трогает составной клип: иначе движок на каждый шаг начинал бы его заново.
#[test]
fn an_unchanged_compound_is_handed_over_as_the_same_montage() {
    let mut montage = montage();
    montage.add(MediaKind::Audio, range(0.0, 4.0), 0.0);
    let clip = montage
        .project
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .next();
    let clip = clip.unwrap().id();
    let project = &mut montage.project;
    let inner = project
        .fold_into_compound(&[clip], LinkPolicy::PreserveLinks)
        .unwrap();
    let outer = project
        .fold_into_compound(&inner.clips, LinkPolicy::PreserveLinks)
        .unwrap();
    let holder = |project: &Project| {
        let mut tracks = project.tracks().iter();
        tracks
            .find(|track| track.clips().iter().any(|clip| clip.id() == outer.clips[0]))
            .unwrap()
            .id()
    };
    let mut builder = TimelineBuilder::default();
    let mut build = |project: &Project| {
        let plan = Arc::new(PlaybackPlan::snapshot(project).unwrap());
        let timeline = builder.build(
            &plan,
            &HashSet::new(),
            &Arc::default(),
            &shelf(),
            &Default::default(),
        );
        match &timeline.audio_clips[0].segment.material {
            Material::Montage(inside) => (inside.clone(), timeline),
            Material::File(_) | Material::Silence => panic!("ждали составной клип"),
        }
    };
    let (first, _) = build(&montage.project);
    let settings = montage.project.settings();
    let audio = settings.audio().with_master(Volume::from_db(-20.0));
    montage.project.set_settings(settings.with_audio(audio));
    let track = holder(&montage.project);
    set(
        &mut montage,
        track,
        TrackState::Volume(Volume::from_db(-3.0)),
    );
    let (second, timeline) = build(&montage.project);
    assert!(Arc::ptr_eq(&first, &second));
    assert!((timeline.master.gain - 0.1).abs() < 1e-6, "снаружи новое");

    // Правка в самой глубине обновляет всё, что её содержит.
    let project = &mut montage.project;
    project
        .enter_sequence(SequenceId::Compound(inner.compound))
        .unwrap();
    let mut tracks = project.tracks().iter();
    let deepest = tracks.find(|track| track.kind() == TrackKind::Audio);
    let deepest = deepest.unwrap().id();
    let volume = TrackState::Volume(Volume::from_db(-6.0));
    project.set_track_state(deepest, volume).unwrap();
    project.enter_sequence(SequenceId::Root).unwrap();
    let (third, _) = build(&montage.project);
    assert!(!Arc::ptr_eq(&second, &third));
}

#[test]
fn only_audible_changes_of_the_mix_touch_playback() {
    let (mut montage, [upper, _]) = two_tracks();
    let plan = |montage: &Montage| PlaybackPlan::snapshot(&montage.project).unwrap();
    let before = plan(&montage);
    set(
        &mut montage,
        upper,
        TrackState::Volume(Volume::from_db(-3.0)),
    );
    assert!(!plan(&montage).has_same_playback_as(&before));
    set(&mut montage, upper, TrackState::Volume(Volume::UNITY));
    assert!(plan(&montage).has_same_playback_as(&before));
}
