//! Составные клипы глазами монтажа: свернул, правил внутри, развернул, отделил.

use super::*;
use crate::model::creative::EffectKind;
use crate::model::effects::BuiltInEffect;
use crate::model::ids::ClipId;
use crate::model::ids::MediaId;
use crate::model::knowledge::Knowledge;
use crate::model::media::MediaSourceSpec;
use crate::model::project::{
    ClipEdge, ClipSpec, EditOutcome, GapPolicy, LinkPolicy, Material, MediaPlace, MotionEdit,
    NewTrackPlace, SourceEdit, Speed, TrackEffectChange, TrackKind, TrackState,
};
use crate::model::settings::ProjectSettings;
use crate::model::sound_care::{RoleChoice, SoundRole};
use crate::model::sound_mix::{TrackMix, Volume};
use crate::model::time::TimeRange;

const LINKED: LinkPolicy = LinkPolicy::PreserveLinks;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

fn footage(project: &mut Project, length: f64) -> MediaId {
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    project
        .add_source(MediaSourceSpec::new("clip.mp4", streams, seconds(length)))
        .unwrap()
}

/// Главная дорожка с видео по четыре секунды встык; у каждого свой звук.
fn row_of_clips(count: usize) -> (Project, Vec<ClipId>) {
    let mut project = Project::new(ProjectSettings::default());
    project.add_track(TrackKind::Video, "V1");
    let media = footage(&mut project, 4.0);
    let clips = (0..count)
        .map(|_| {
            project
                .place_material(
                    Material::Media(media),
                    SourceEdit::Append,
                    Time::ZERO,
                    LINKED,
                    &Knowledge::default(),
                )
                .unwrap()
                .main
                .clip
        })
        .collect();
    (project, clips)
}

fn title(project: &mut Project, start: f64, end: f64) -> ClipId {
    project
        .connect_clip(ClipSpec::text("Title", "Hello", range(start, end)))
        .unwrap()
        .main
        .clip
}

fn span(project: &Project, clip: ClipId) -> (f64, f64) {
    let clip = project.clip(clip).unwrap();
    (clip.start().as_secs_f64(), clip.end().as_secs_f64())
}

fn fold(project: &mut Project, clips: &[ClipId]) -> (SequenceId, Vec<ClipId>) {
    let folded = project
        .fold_into_compound(clips, LINKED, &Knowledge::default())
        .unwrap();
    (SequenceId::Compound(folded.compound), folded.clips)
}

/// Все номера документа, включая содержимое составных клипов.
fn assert_ids_are_unique(project: &Project) {
    let mut seen = std::collections::HashSet::new();
    for (_, montage) in project.sequences() {
        for track in montage.tracks() {
            assert!(seen.insert(track.id().value()), "дорожка повторяет номер");
            for clip in track.clips() {
                assert!(seen.insert(clip.id().value()), "клип повторяет номер");
            }
        }
        for transition in montage.transitions() {
            assert!(seen.insert(transition.id().value()));
        }
    }
}

#[test]
fn folding_replaces_clips_with_one_linked_pair_in_the_same_place() {
    let (mut project, clips) = row_of_clips(3);
    let titled = title(&mut project, 5.0, 7.0);
    let (inside, folded) = fold(&mut project, &[clips[1], titled]);

    let [picture, sound] = folded[..] else {
        panic!("ожидали картинку и звук")
    };
    assert_eq!(span(&project, picture), (4.0, 8.0));
    assert_eq!(project.linked_partners(picture), [sound]);
    assert!(project.is_main_track(project.track_of_clip(picture).unwrap().id()));
    assert_eq!(project.clip(clips[1]), None);
    assert_eq!(span(&project, clips[2]), (8.0, 12.0));

    let montage = project.montage(inside).unwrap();
    let kinds: Vec<_> = montage.tracks().iter().map(Track::kind).collect();
    assert_eq!(kinds, [TrackKind::Text, TrackKind::Video, TrackKind::Audio]);
    let inner: Vec<_> = montage
        .clips()
        .map(|clip| (clip.id(), clip.start()))
        .collect();
    assert!(inner.contains(&(clips[1], Time::ZERO)));
    assert!(inner.contains(&(titled, seconds(1.0))));
    assert_ids_are_unique(&project);
}

#[test]
fn looking_inside_does_not_change_the_project() {
    let (mut project, clips) = row_of_clips(2);
    let (inside, folded) = fold(&mut project, &clips);
    let saved = project.clone();
    project.enter_sequence(inside).unwrap();
    assert_eq!(project, saved);
    assert_eq!(project.clip(folded[0]), None);
    assert!(project.clip(clips[0]).is_some());
    project
        .set_track_state(project.tracks()[0].id(), TrackState::Lock(true))
        .unwrap();
    assert_ne!(project, saved);
    project.enter_sequence(SequenceId::Root).unwrap();
    assert!(project.clip(folded[0]).is_some());
    assert_ne!(project, saved);
}

#[test]
fn folding_never_moves_or_covers_what_was_not_chosen() {
    let (mut project, clips) = row_of_clips(3);
    let (_, folded) = fold(&mut project, &[clips[0], clips[2]]);
    // Между выбранными остался чужой клип: составной лёг над главной дорожкой, и он виден
    // сквозь пустоту.
    assert_eq!(span(&project, clips[1]), (4.0, 8.0));
    assert_eq!(span(&project, folded[0]), (0.0, 12.0));
    let track = project.track_of_clip(folded[0]).unwrap();
    assert!(!project.is_main_track(track.id()));
}

#[test]
fn whole_copies_follow_the_length_and_push_their_neighbours() {
    let (mut project, clips) = row_of_clips(3);
    let (inside, folded) = fold(&mut project, &clips[..2]);
    project.enter_sequence(inside).unwrap();
    project
        .delete_clips(
            &clips[..1],
            GapPolicy::CloseOnMainTrack,
            LINKED,
            &Knowledge::default(),
        )
        .unwrap();
    project.follow_compounds();
    project.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(span(&project, folded[0]), (0.0, 4.0));
    assert_eq!(span(&project, folded[1]), (0.0, 4.0));
    assert_eq!(span(&project, clips[2]), (4.0, 8.0));
    let sound = project.linked_partners(clips[2])[0];
    assert_eq!(span(&project, sound), (4.0, 8.0));
}

#[test]
fn trimmed_copy_keeps_its_length() {
    let (mut project, clips) = row_of_clips(2);
    let (inside, folded) = fold(&mut project, &clips);
    for clip in &folded {
        project
            .trim_clip(*clip, ClipEdge::End, seconds(6.0))
            .unwrap();
    }
    project.enter_sequence(inside).unwrap();
    project
        .delete_clips(
            &clips[..1],
            GapPolicy::CloseOnMainTrack,
            LINKED,
            &Knowledge::default(),
        )
        .unwrap();
    project.follow_compounds();
    project.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(span(&project, folded[0]), (0.0, 6.0));
}

#[test]
fn length_climbs_through_nested_compounds_even_when_a_track_is_locked() {
    let (mut project, clips) = row_of_clips(2);
    let (inner, inner_clips) = fold(&mut project, &clips[..1]);
    let (outer, outer_clips) = fold(&mut project, &[inner_clips[0], clips[1]]);
    let main = project.main_track().unwrap();
    project
        .set_track_state(main, TrackState::Lock(true))
        .unwrap();
    project.enter_sequence(inner).unwrap();
    let media = project.media_sources()[0].id();
    project
        .place_material(
            Material::Media(media),
            SourceEdit::Append,
            Time::ZERO,
            LINKED,
            &Knowledge::default(),
        )
        .unwrap();
    project.follow_compounds();
    assert_eq!(project.open_sequence(), inner);
    project.enter_sequence(outer).unwrap();
    assert_eq!(span(&project, inner_clips[0]), (0.0, 8.0));
    assert_eq!(span(&project, clips[1]), (8.0, 12.0));
    project.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(span(&project, outer_clips[0]), (0.0, 12.0));
    assert!(project.track(main).unwrap().locked());
}

#[test]
fn emptied_compound_remembers_its_length() {
    let (mut project, clips) = row_of_clips(1);
    let (inside, folded) = fold(&mut project, &clips);
    project.enter_sequence(inside).unwrap();
    project
        .delete_clips(
            &clips,
            GapPolicy::CloseOnMainTrack,
            LINKED,
            &Knowledge::default(),
        )
        .unwrap();
    project.follow_compounds();
    project.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(span(&project, folded[0]), (0.0, 4.0));
}

#[test]
fn sound_added_inside_is_heard_outside() {
    let mut project = Project::new(ProjectSettings::default());
    project.add_track(TrackKind::Video, "V1");
    let only_title = title(&mut project, 2.0, 6.0);
    let (inside, folded) = fold(&mut project, &[only_title]);
    assert_eq!(folded.len(), 1, "внутри звука нет, и пустой звук не нужен");
    project.enter_sequence(inside).unwrap();
    let media = project
        .add_source(MediaSourceSpec::new(
            "song.mp3",
            MediaStreams::only(MediaKind::Audio),
            seconds(3.0),
        ))
        .unwrap();
    project
        .place_material(
            Material::Media(media),
            SourceEdit::Append,
            Time::ZERO,
            LINKED,
            &Knowledge::default(),
        )
        .unwrap();
    project.follow_compounds();
    project.enter_sequence(SequenceId::Root).unwrap();
    let sound = project.linked_partners(folded[0]);
    assert_eq!(sound.len(), 1);
    let sound = project.clip(sound[0]).unwrap();
    assert_eq!(sound.stream(), MediaKind::Audio);
    assert_eq!((sound.start(), sound.end()), (seconds(2.0), seconds(6.0)));
}

#[test]
fn copies_share_content_until_one_is_made_independent() {
    let (mut project, clips) = row_of_clips(1);
    let (inside, folded) = fold(&mut project, &clips);
    let copy = project.copy_clip_fragment(&folded).unwrap();
    let pasted = project
        .paste_clip_fragment(&copy, seconds(10.0), LINKED)
        .unwrap();
    assert!(project.shares_compound(pasted[0]));
    assert_eq!(
        project.make_compound_independent(pasted[0]).unwrap(),
        EditOutcome::Changed
    );
    assert_ids_are_unique(&project);
    let own = project.clip(pasted[0]).unwrap().compound().unwrap();
    assert_eq!(project.clip(pasted[1]).unwrap().compound(), Some(own));
    assert_eq!(project.compound(own).unwrap().name(), "Compound 1 copy");
    // Правка первой копии второй уже не касается.
    project.enter_sequence(inside).unwrap();
    project
        .trim_clip(clips[0], ClipEdge::End, seconds(1.0))
        .unwrap();
    project.enter_sequence(SequenceId::Compound(own)).unwrap();
    assert_eq!(project.content_duration(), seconds(4.0));
    project.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(
        project.make_compound_independent(pasted[0]).unwrap(),
        EditOutcome::Unchanged
    );
}

#[test]
fn compound_never_goes_inside_itself() {
    let (mut project, clips) = row_of_clips(2);
    let (inner, inner_clips) = fold(&mut project, &clips[..1]);
    let (_, outer_clips) = fold(&mut project, &[inner_clips[0], clips[1]]);
    let fragment = project.copy_clip_fragment(&outer_clips).unwrap();
    project.enter_sequence(inner).unwrap();
    let before = project.clone();
    assert_eq!(
        project.paste_clip_fragment(&fragment, seconds(20.0), LINKED),
        Err(ClipOpError::CompoundIntoItself)
    );
    assert_eq!(project, before);
}

#[test]
fn breaking_apart_returns_clips_to_their_places() {
    let (mut project, clips) = row_of_clips(3);
    let titled = title(&mut project, 5.0, 7.0);
    let (_, folded) = fold(&mut project, &[clips[0], clips[1], titled]);
    let unfolded = project
        .unfold_compounds(&folded[..1], LINKED, &Knowledge::default())
        .unwrap();
    assert_eq!(unfolded.lost, []);
    let placed = |stream, text: bool| {
        let clips = unfolded.clips.iter().map(|id| project.clip(*id).unwrap());
        let mut spans: Vec<_> = clips
            .filter(|clip| clip.stream() == stream && !clip.has_material() == text)
            .map(|clip| (clip.start().as_secs_f64(), clip.end().as_secs_f64()))
            .collect();
        spans.sort_by(f64_pair);
        spans
    };
    assert_eq!(placed(MediaKind::Video, false), [(0.0, 4.0), (4.0, 8.0)]);
    assert_eq!(placed(MediaKind::Audio, false), [(0.0, 4.0), (4.0, 8.0)]);
    assert_eq!(placed(MediaKind::Video, true), [(5.0, 7.0)]);
    assert_eq!(span(&project, clips[2]), (8.0, 12.0));
    // Картинка снова связана со своим звуком.
    let first = unfolded.clips[0];
    assert_eq!(project.linked_partners(first).len(), 1);
    assert_ids_are_unique(&project);
}

fn f64_pair(left: &(f64, f64), right: &(f64, f64)) -> std::cmp::Ordering {
    left.0.total_cmp(&right.0)
}

#[test]
fn breaking_apart_shows_only_the_visible_part_and_names_what_is_lost() {
    let (mut project, clips) = row_of_clips(2);
    let (_, folded) = fold(&mut project, &clips);
    for clip in &folded {
        project
            .trim_clip(*clip, ClipEdge::Start, seconds(3.0))
            .unwrap();
        project
            .trim_clip(*clip, ClipEdge::End, seconds(7.0))
            .unwrap();
    }
    let tint = EffectKind::from(BuiltInEffect::Tint);
    project.add_clip_effect(folded[0], tint).unwrap();
    let unfolded = project
        .unfold_compounds(&folded, LINKED, &Knowledge::default())
        .unwrap();
    assert_eq!(unfolded.lost, [LostOnUnfold::Effects]);
    let main = project.track(project.main_track().unwrap()).unwrap();
    let spans: Vec<_> = main
        .clips()
        .iter()
        .map(|clip| (span(&project, clip.id()), clip.source_start().as_secs_f64()))
        .collect();
    assert_eq!(spans, [((3.0, 4.0), 3.0), ((4.0, 7.0), 0.0)]);
}

#[test]
fn retimed_compound_is_not_broken_apart() {
    let (mut project, clips) = row_of_clips(1);
    let (_, folded) = fold(&mut project, &clips);
    let fast = Speed::from_multiplier(2.0).unwrap();
    project
        .retime_clips(
            vec![crate::model::project::ClipPace {
                clip: folded[0],
                speed: fast.into(),
            }],
            GapPolicy::CloseOnMainTrack,
            LINKED,
        )
        .unwrap();
    assert_eq!(span(&project, folded[0]), (0.0, 2.0));
    assert_eq!(
        project.unfold_compounds(&folded, LINKED, &Knowledge::default()),
        Err(ClipOpError::CompoundRetimed)
    );
    assert_eq!(
        project.unfold_compounds(&[], LINKED, &Knowledge::default()),
        Err(ClipOpError::CompoundExpected)
    );
}

#[test]
fn transitions_go_inside_or_pass_to_the_compound_and_back() {
    let (mut project, clips) = row_of_clips(3);
    let dissolve = || crate::test_support::transition("cross_dissolve");
    let inner = project
        .add_transition(
            crate::test_support::cut(clips[0], clips[1]),
            seconds(1.0),
            dissolve(),
        )
        .unwrap();
    let edge = project
        .add_transition(
            crate::test_support::cut(clips[1], clips[2]),
            seconds(1.0),
            dissolve(),
        )
        .unwrap();
    let (inside, folded) = fold(&mut project, &clips[..2]);
    assert_eq!(project.transitions().len(), 1);
    assert_eq!(project.transitions()[0].id(), edge);
    assert_eq!(project.transitions()[0].joint().outgoing(), Some(folded[0]));
    assert_eq!(
        project.montage(inside).unwrap().transitions()[0].id(),
        inner
    );
    project
        .unfold_compounds(&folded, LINKED, &Knowledge::default())
        .unwrap();
    assert_eq!(project.transitions().len(), 2);
    assert!(
        project
            .transitions()
            .iter()
            .any(|transition| transition.joint().incoming() == Some(clips[2]))
    );
}

/// Появление клипа уезжает внутрь вместе с ним, а своё у составного клипа при разборе теряется, и
/// об этом сказано.
#[test]
fn clip_edges_go_inside_with_their_clip_and_a_lost_one_is_named() {
    use crate::model::motion::{Edge, MotionKind};
    let (mut project, clips) = row_of_clips(2);
    let dissolve = |edge| {
        MotionEdit::Add(MotionKind::Join {
            edge,
            duration: seconds(0.5),
            effect: crate::test_support::transition("cross_dissolve"),
        })
    };
    let has = |project: &Project, clip, edge| {
        let clip = project.clip(clip).unwrap();
        clip.motions().join_at(edge, clip.duration()).is_some()
    };
    project
        .edit_clip_motion(clips[0], dissolve(Edge::In), &Knowledge::default())
        .unwrap();
    let (inside, folded) = fold(&mut project, &clips);
    assert!(!has(&project, folded[0], Edge::In));
    assert!(has(&project.opened_at(inside).unwrap(), clips[0], Edge::In));

    project
        .edit_clip_motion(folded[0], dissolve(Edge::Out), &Knowledge::default())
        .unwrap();
    let unfolded = project
        .unfold_compounds(&folded, LINKED, &Knowledge::default())
        .unwrap();
    assert_eq!(unfolded.lost, [LostOnUnfold::Animation]);
    assert!(has(&project, unfolded.clips[0], Edge::In));
}

#[test]
fn overlapping_overlays_get_an_empty_main_track_inside() {
    let (mut project, _) = row_of_clips(1);
    let media = footage(&mut project, 4.0);
    let spec = |start: f64| {
        ClipSpec::media(
            "b-roll",
            media,
            range(start, start + 4.0),
            Time::ZERO,
            Speed::NORMAL,
        )
    };
    let place = MediaPlace::NewTrack(NewTrackPlace::Above(project.tracks()[0].id()));
    let first = project.insert_media(spec(0.0), place).unwrap().main;
    let second = project
        .insert_media(spec(2.0), MediaPlace::Track(first.track))
        .unwrap()
        .main;
    let (inside, folded) = fold(&mut project, &[first.clip, second.clip]);
    assert_eq!(project.track_of_clip(folded[0]).unwrap().id(), first.track);
    project.enter_sequence(inside).unwrap();
    let main = project.track(project.main_track().unwrap()).unwrap();
    assert!(main.clips().is_empty());
}

#[test]
fn unused_compound_leaves_the_project_and_a_used_one_stays() {
    let (mut project, clips) = row_of_clips(1);
    let folded = project
        .fold_into_compound(&clips, LINKED, &Knowledge::default())
        .unwrap();
    let id = folded.compound;
    assert_eq!(project.remove_compound(id), Err(CompoundOpError::InUse));
    project
        .delete_clips(
            &folded.clips,
            GapPolicy::Keep,
            LINKED,
            &Knowledge::default(),
        )
        .unwrap();
    project.enter_sequence(SequenceId::Compound(id)).unwrap();
    assert_eq!(project.remove_compound(id), Err(CompoundOpError::IsOpen));
    project.enter_sequence(SequenceId::Root).unwrap();
    // Материал ещё нужен содержимому составного клипа.
    let media = project.media_sources()[0].id();
    assert_eq!(project.clips_using_media(media).len(), 2);
    project.remove_compound(id).unwrap();
    assert!(project.clips_using_media(media).is_empty());
    assert_eq!(
        project.enter_sequence(SequenceId::Compound(id)),
        Err(CompoundOpError::NotFound)
    );
}

#[test]
fn new_name_reaches_every_copy() {
    let (mut project, clips) = row_of_clips(2);
    let (_, inner_clips) = fold(&mut project, &clips[..1]);
    let id = project.clip(inner_clips[0]).unwrap().compound().unwrap();
    let (outer, _) = fold(&mut project, &[inner_clips[0], clips[1]]);
    assert_eq!(
        project.rename_compound(id, "  "),
        Err(CompoundOpError::EmptyName)
    );
    project.rename_compound(id, " Intro ").unwrap();
    assert_eq!(project.compound(id).unwrap().name(), "Intro");
    let montage = project.montage(outer).unwrap();
    let copies = montage.clips().filter(|clip| clip.compound() == Some(id));
    assert!(copies.map(Clip::name).all(|name| name == "Intro"));
}

#[test]
fn effect_layer_alone_does_not_become_a_compound() {
    let (mut project, _) = row_of_clips(1);
    let place = project
        .layer_place(MediaKind::Video, range(0.0, 2.0), None)
        .unwrap();
    let tint = EffectKind::from(BuiltInEffect::Tint);
    let layer = project
        .insert_effect_layer(tint, range(0.0, 2.0), place)
        .unwrap();
    assert_eq!(
        project.fold_into_compound(&[layer.main.clip], LINKED, &Knowledge::default()),
        Err(ClipOpError::NothingBeneathLayer)
    );
}

fn picture_track(project: &mut Project, name: &str, at: (f64, f64)) -> ClipId {
    let media = footage(project, 30.0);
    let top = project.tracks()[0].id();
    let place = MediaPlace::NewTrack(NewTrackPlace::Above(top));
    let spec = ClipSpec::media(name, media, range(at.0, at.1), Time::ZERO, Speed::NORMAL);
    project.insert_media(spec, place).unwrap().main.clip
}

fn row_of(project: &Project, clip: ClipId) -> usize {
    let track = project.track_of_clip(clip).unwrap().id();
    let mut tracks = project.tracks().iter();
    tracks.position(|other| other.id() == track).unwrap()
}

/// Чужой клип между выбранными закрывал только нижний из них: составной встаёт под ним.
/// Закрывался только верхним — встаёт над ним. Закрывал один и закрывался другим — об этом
/// сказано словами.
#[test]
fn folding_keeps_the_order_of_layers_or_says_it_could_not() {
    for (middle, above, picture) in [
        ((0.0, 3.0), false, FoldedPicture::Same),
        ((5.0, 8.0), true, FoldedPicture::Same),
        ((2.0, 6.0), false, FoldedPicture::Changed),
    ] {
        let mut project = Project::new(ProjectSettings::default());
        project.add_track(TrackKind::Video, "V1");
        let low = picture_track(&mut project, "low", (0.0, 4.0));
        let between = picture_track(&mut project, "between", middle);
        let high = picture_track(&mut project, "high", (4.0, 8.0));
        let folded = project
            .fold_into_compound(&[low, high], LINKED, &Knowledge::default())
            .unwrap();
        assert_eq!(folded.picture, picture, "{middle:?}");
        let is_above = row_of(&project, folded.clips[0]) < row_of(&project, between);
        assert_eq!(is_above, above, "{middle:?}");
    }
}

/// Слой эффектов внутри больше не достаёт до клипа, который остался снаружи.
#[test]
fn folding_a_layer_away_from_what_it_changed_is_reported() {
    let (mut project, clips) = row_of_clips(2);
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let over = range(2.0, 6.0);
    let place = project.layer_place(MediaKind::Video, over, None).unwrap();
    let layer = project.insert_effect_layer(blur, over, place).unwrap();
    let layer = layer.main.clip;
    let mut whole = project.clone();
    let all = [clips[0], clips[1], layer];
    let folded = whole
        .fold_into_compound(&all, LINKED, &Knowledge::default())
        .unwrap();
    assert_eq!(folded.picture, FoldedPicture::Same);
    let folded = project
        .fold_into_compound(&all[1..], LINKED, &Knowledge::default())
        .unwrap();
    assert_eq!(folded.picture, FoldedPicture::Changed);
}

#[test]
fn copies_broken_apart_together_stay_separate() {
    let (mut project, clips) = row_of_clips(1);
    let (inside, folded) = fold(&mut project, &clips);
    let SequenceId::Compound(compound) = inside else {
        panic!("внутри составного клипа")
    };
    let second = project
        .place_material(
            Material::Compound(compound),
            SourceEdit::Append,
            Time::ZERO,
            LINKED,
            &Knowledge::default(),
        )
        .unwrap()
        .main
        .clip;
    let unfolded = project
        .unfold_compounds(&[folded[0], second], LINKED, &Knowledge::default())
        .unwrap();
    assert_eq!(unfolded.clips.len(), 4);
    for clip in unfolded.clips {
        let partners = project.linked_partners(clip);
        assert_eq!(partners.len(), 1, "картинка связана только со своим звуком");
        assert_eq!(span(&project, partners[0]), span(&project, clip));
    }
}

/// Правка внутри двигает соседа, а растворения картинки и звука на стыке с ним остаются.
#[test]
fn both_transitions_survive_a_change_of_length_inside() {
    for new_end in [3.0, 6.0] {
        let (mut project, _) = row_of_clips(0);
        let media = footage(&mut project, 30.0);
        let mut put = |at: f64| {
            let spec = ClipSpec::media(
                "clip",
                media,
                range(at, at + 4.0),
                seconds(2.0),
                Speed::NORMAL,
            );
            let track = project.main_track().unwrap();
            let placed = project
                .insert_media(spec, MediaPlace::Track(track))
                .unwrap();
            placed.main.clip
        };
        let clips = [put(0.0), put(4.0)];
        let (inside, folded) = fold(&mut project, &clips[..1]);
        let dissolve = || crate::test_support::transition("cross_dissolve");
        let sound = project.linked_partners(clips[1])[0];
        for (left, right) in [(folded[0], clips[1]), (folded[1], sound)] {
            project
                .add_transition(
                    crate::test_support::cut(left, right),
                    seconds(0.5),
                    dissolve(),
                )
                .unwrap();
        }
        project.enter_sequence(inside).unwrap();
        for half in project.with_partners(&clips[..1], LINKED) {
            project
                .trim_clip(half, ClipEdge::End, seconds(new_end))
                .unwrap();
        }
        project.follow_compounds();
        project.enter_sequence(SequenceId::Root).unwrap();
        assert_eq!(project.clip(clips[1]).unwrap().start(), seconds(new_end));
        assert_eq!(project.transitions().len(), 2, "длина {new_end}");
    }
}

/// Дорожка со звуком первого клипа.
fn sound_track(project: &Project) -> TrackId {
    let mut tracks = project.tracks().iter();
    tracks
        .find(|track| track.kind() == TrackKind::Audio)
        .unwrap()
        .id()
}

/// Громкость уезжает внутрь вместе со звуком, а не действует дважды; обратно — возвращается.
#[test]
fn track_volume_moves_inside_and_comes_back() {
    let (mut project, clips) = row_of_clips(1);
    let quiet = Volume::from_db(-6.0);
    let track = sound_track(&project);
    for state in [TrackState::Volume(quiet), TrackState::Solo(true)] {
        project.set_track_state(track, state).unwrap();
    }
    let folded = project
        .fold_into_compound(&clips, LINKED, &Knowledge::default())
        .unwrap();
    let inside = project
        .montage(SequenceId::Compound(folded.compound))
        .unwrap();
    let inner = inside
        .tracks()
        .iter()
        .find(|track| track.kind() == TrackKind::Audio);
    assert_eq!(inner.unwrap().mix().volume, quiet);
    let holder = |project: &Project, clip: ClipId| {
        let mut tracks = project.tracks().iter();
        let track = tracks.find(|track| track.clip(clip).is_some()).unwrap();
        (track.mix(), project.is_silenced(track, project.tracks()))
    };
    let outer = TrackMix {
        solo: true,
        ..TrackMix::default()
    };
    assert_eq!(holder(&project, folded.clips[1]), (outer, false));

    let unfolded = project
        .unfold_compounds(&folded.clips, LINKED, &Knowledge::default())
        .unwrap();
    let sound = unfolded
        .clips
        .iter()
        .find(|clip| project.clip(**clip).unwrap().stream() == MediaKind::Audio);
    let (mix, silenced) = holder(&project, *sound.unwrap());
    assert_eq!((mix.volume, silenced), (quiet, false));
}

/// Эффекты и занятие дорожки уезжают внутрь один раз и возвращаются, когда клип разбирают.
#[test]
fn track_effects_and_role_survive_folding_and_breaking_apart() {
    let (mut project, clips) = row_of_clips(1);
    let track = sound_track(&project);
    let kind = EffectKind::from(BuiltInEffect::HighPass);
    let add = TrackEffectChange::Add(kind.clone());
    project.change_track_effects(track, add).unwrap();
    let role = RoleChoice::Chosen(SoundRole::Music);
    project
        .set_track_state(track, TrackState::Role(role))
        .unwrap();
    let kinds = |track: &Track| {
        let effects = track.effects().instances().iter();
        effects
            .map(|effect| effect.kind().clone())
            .collect::<Vec<_>>()
    };
    let holder = |project: &Project, clip: ClipId| {
        let mut tracks = project.tracks().iter();
        tracks
            .find(|track| track.clip(clip).is_some())
            .unwrap()
            .clone()
    };
    let folded = project
        .fold_into_compound(&clips, LINKED, &Knowledge::default())
        .unwrap();
    let inside = project
        .montage(SequenceId::Compound(folded.compound))
        .unwrap();
    let mut inner = inside.tracks().iter();
    let inner = inner
        .find(|track| track.kind() == TrackKind::Audio)
        .unwrap();
    assert_eq!(kinds(inner), std::slice::from_ref(&kind));
    assert_eq!(kinds(&holder(&project, folded.clips[1])), []);

    let unfolded = project
        .unfold_compounds(&folded.clips, LINKED, &Knowledge::default())
        .unwrap();
    let mut clips = unfolded.clips.iter();
    let sound = clips.find(|clip| project.clip(**clip).unwrap().stream() == MediaKind::Audio);
    let back = holder(&project, *sound.unwrap());
    assert_eq!(kinds(&back), [kind]);
    assert_eq!(back.mix().role, role);
}

/// Соло внутри глушит соседнюю дорожку, но не слой эффектов на ней: и после разборки тоже.
#[test]
fn a_layer_beside_soloed_clips_stays_after_unfolding() {
    let (mut project, clips) = row_of_clips(2);
    let folded = project
        .fold_into_compound(&clips, LINKED, &Knowledge::default())
        .unwrap();
    project
        .enter_sequence(SequenceId::Compound(folded.compound))
        .unwrap();
    let mixed = sound_track(&project);
    let effect = EffectKind::from(BuiltInEffect::LowPass);
    let free = range(0.0, 1.0);
    let place = project.layer_place(MediaKind::Audio, free, None).unwrap();
    let layer = project.insert_effect_layer(effect, free, place).unwrap();
    // Клип и слой на одной дорожке: звуковые дорожки допускают наложение.
    project
        .move_clip(layer.main.clip, mixed, Time::ZERO)
        .unwrap();
    let soloed = project.add_track(TrackKind::Audio, "A2");
    let beside = project.track(mixed).unwrap().clips().iter();
    let beside = beside.map(Clip::id).collect::<Vec<_>>();
    let second = seconds(4.0);
    let own = beside
        .into_iter()
        .find(|clip| project.clip(*clip).unwrap().start() == second);
    project.move_clip(own.unwrap(), soloed, second).unwrap();
    project
        .set_track_state(soloed, TrackState::Solo(true))
        .unwrap();
    project.enter_sequence(SequenceId::Root).unwrap();

    let unfolded = project
        .unfold_compounds(&folded.clips, LINKED, &Knowledge::default())
        .unwrap();
    for clip in unfolded.clips {
        let track = project
            .tracks()
            .iter()
            .find(|track| track.clip(clip).is_some());
        let (track, clip) = (track.unwrap(), project.clip(clip).unwrap());
        if track.kind() == TrackKind::Audio {
            assert!(!track.muted());
            let is_listened_to = clip.start() == second;
            assert_eq!(clip.enabled(), clip.is_adjustment() || is_listened_to);
        }
    }
}

/// Две громкости вместе не поместились в шкалу одной дорожки: об этом говорят.
#[test]
fn loudness_beyond_the_scale_is_reported_on_unfolding() {
    for (outside, lost) in [(2.0, vec![]), (12.0, vec![LostOnUnfold::Loudness])] {
        let (mut project, clips) = row_of_clips(1);
        let volume = |db| TrackState::Volume(Volume::from_db(db));
        let inner = sound_track(&project);
        project.set_track_state(inner, volume(10.0)).unwrap();
        let folded = project
            .fold_into_compound(&clips, LINKED, &Knowledge::default())
            .unwrap();
        let mut tracks = project.tracks().iter();
        let outer = tracks.find(|track| track.clip(folded.clips[1]).is_some());
        let outer = outer.unwrap().id();
        project.set_track_state(outer, volume(outside)).unwrap();
        let unfolded = project
            .unfold_compounds(&folded.clips, LINKED, &Knowledge::default())
            .unwrap();
        assert_eq!(unfolded.lost, lost);
    }
}

#[test]
fn an_effect_is_updated_inside_compounds_but_not_on_locked_tracks() {
    use effect_catalog::Effect;
    use std::sync::Arc;

    let (mut project, clips) = row_of_clips(2);
    let title = title(&mut project, 0.0, 2.0);
    let effect = crate::test_support::sample_effect();
    for clip in [clips[0], clips[1], title] {
        project.add_clip_effect(clip, effect.clone()).unwrap();
    }
    let before = Arc::clone(effect.settings().unwrap().effect());
    let mut files = before.files().clone();
    files.description = format!("# next\n{}", files.description);
    let next = Arc::new(Effect::from_files(files).unwrap());
    let (inside, _) = fold(&mut project, &clips[..1]);
    let mut tracks = project.tracks().iter();
    let locked = tracks.find(|track| track.clips().iter().any(|clip| clip.id() == title));
    let locked = locked.unwrap().id();
    project
        .set_track_state(locked, TrackState::Lock(true))
        .unwrap();

    let code = |clip: &Clip| {
        let kind = clip.effects().instances().first()?.kind().clone();
        Some(Arc::clone(kind.settings()?.effect()))
    };
    assert_eq!(
        project.update_effect_everywhere(&next),
        EditOutcome::Changed
    );
    assert_eq!(code(project.clip(clips[1]).unwrap()), Some(next.clone()));
    assert_eq!(code(project.clip(title).unwrap()), Some(before));
    let folded = project.montage(inside).unwrap();
    assert!(folded.clips().any(|clip| code(clip) == Some(next.clone())));
    let again = project.update_effect_everywhere(&next);
    assert_eq!(again, EditOutcome::Unchanged);
}
