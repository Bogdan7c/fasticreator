//! Точная подрезка: общая длина не меняется, материал не заканчивается, пары не расходятся.

use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{Material, SourceEdit, Speed, TrackKind};
use crate::model::time::TimeRange;
use FineTrimKind::{Roll, Slide, Slip};
use LinkPolicy::{IgnoreLinks, PreserveLinks};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Три куска одного файла со звуком: [0, 4), [4, 8), [8, 12), каждый — середина своего материала.
fn three_shots() -> (Project, [ClipId; 3]) {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let clips = [0, 1, 2].map(|index| {
        let spec = MediaSourceSpec::new(&format!("shot {index}"), streams, seconds(10.0));
        let media = project.add_source(spec).unwrap();
        let placed = project
            .place_material(
                Material::Media(media),
                SourceEdit::Append,
                Time::ZERO,
                PreserveLinks,
                &Knowledge::default(),
            )
            .unwrap();
        placed.main.clip
    });
    // У каждого остаётся по три секунды материала с обеих сторон.
    for (index, clip) in clips.iter().enumerate() {
        let from = index as f64 * 4.0;
        for id in project.with_partners(&[*clip], PreserveLinks) {
            let range = TimeRange::new(seconds(from), seconds(from + 4.0)).unwrap();
            let clip = project.editable_clip_mut(id).unwrap();
            clip.set_geometry(range, seconds(3.0));
        }
    }
    (project, clips)
}

/// Начало, конец и начало материала каждого клипа дорожек этого вида.
fn spans(project: &Project, kind: TrackKind) -> Vec<(f64, f64, f64)> {
    let tracks = project.tracks().iter().filter(|track| track.kind() == kind);
    tracks
        .flat_map(|track| track.clips())
        .map(|clip| {
            let times = [clip.start(), clip.end(), clip.source_start()];
            let [start, end, source] = times.map(Time::as_secs_f64);
            (start, end, source)
        })
        .collect()
}

fn assert_both(project: &Project, expected: [(f64, f64, f64); 3]) {
    assert_eq!(spans(project, TrackKind::Video), expected, "картинка");
    assert_eq!(spans(project, TrackKind::Audio), expected, "звук");
}

fn trim(project: &mut Project, kind: FineTrimKind, by: f64) -> TrimRoom {
    let trim = project.plan_fine_trim(kind, PreserveLinks).unwrap();
    project.fine_trim(&trim, seconds(by)).unwrap();
    project.fine_trim_room(&trim).unwrap()
}

#[test]
fn roll_moves_the_cut_and_nothing_else() {
    let (mut project, [left, right, _]) = three_shots();
    let room = trim(&mut project, Roll { left, right }, 1.0);
    let rest = (8.0, 12.0, 3.0);
    assert_both(&project, [(0.0, 5.0, 3.0), (5.0, 8.0, 4.0), rest]);
    // Осталось: материала слева на две секунды, а правый клип не короче кадра.
    let frame = project.settings().frame_rate().frame_duration();
    assert_eq!(room.forward, seconds(2.0));
    assert_eq!(room.back, seconds(-4.0));
    assert!(frame > Time::ZERO);
}

#[test]
fn slip_changes_the_material_but_not_the_place() {
    let (mut project, [_, clip, _]) = three_shots();
    let room = trim(&mut project, Slip { clip }, 1.0);
    let (first, last) = ((0.0, 4.0, 3.0), (8.0, 12.0, 3.0));
    assert_both(&project, [first, (4.0, 8.0, 2.0), last]);
    assert_eq!((room.back, room.forward), (seconds(-4.0), seconds(2.0)));
}

#[test]
fn slip_follows_speed_and_direction() {
    let (mut project, [_, clip, _]) = three_shots();
    let pair = project.with_partners(&[clip], PreserveLinks);
    for id in &pair {
        let clip = project.editable_clip_mut(*id).unwrap();
        clip.speed = Speed::from_multiplier(0.5).unwrap().into();
    }
    // Вдвое медленнее: секунда монтажа — полсекунды материала.
    trim(&mut project, Slip { clip }, 1.0);
    assert_eq!(project.clip(clip).unwrap().source_start(), seconds(2.5));
    project
        .set_clips_reversed(&[clip], true, PreserveLinks)
        .unwrap();
    let seen = |project: &Project, at| project.clip(clip).unwrap().source_time_at(seconds(at));
    let before = seen(&project, 5.0);
    trim(&mut project, Slip { clip }, 1.0);
    assert_eq!(seen(&project, 6.0), before, "картинка не поехала за рукой");
    // До упора и ни тиком дальше.
    for toward in [TrimRoom::ANY.back, TrimRoom::ANY.forward] {
        let edit = project
            .plan_fine_trim(Slip { clip }, PreserveLinks)
            .unwrap();
        let by = project.fine_trim_room(&edit).unwrap().clamp(toward);
        project.fine_trim(&edit, by).unwrap();
        let used = project.clip(clip).unwrap().source_range();
        assert!(!used.start().is_negative() && used.end() <= seconds(10.0));
    }
}

#[test]
fn slide_moves_the_clip_and_neighbours_give_way() {
    let (mut project, [_, clip, _]) = three_shots();
    trim(&mut project, Slide { clip }, -1.5);
    let expected = [(0.0, 2.5, 3.0), (2.5, 6.5, 3.0), (6.5, 12.0, 1.5)];
    assert_both(&project, expected);
}

#[test]
fn slide_without_neighbours_stops_at_the_next_clip_on_the_main_track() {
    let (mut project, [first, clip, last]) = three_shots();
    for id in [first, last] {
        let edge = if id == first {
            ClipEdge::End
        } else {
            ClipEdge::Start
        };
        let at = seconds(if id == first { 3.0 } else { 9.0 });
        for id in project.with_partners(&[id], PreserveLinks) {
            project.trim_clip(id, edge, at).unwrap();
        }
    }
    let edit = project
        .plan_fine_trim(Slide { clip }, PreserveLinks)
        .unwrap();
    let room = project.fine_trim_room(&edit).unwrap();
    assert_eq!((room.back, room.forward), (seconds(-1.0), seconds(1.0)));
    // Клип доехал до соседа вплотную: тот не начинает подрезаться посреди движения.
    project.fine_trim(&edit, seconds(1.0)).unwrap();
    let room = project.fine_trim_room(&edit).unwrap();
    assert_eq!(room.forward, Time::ZERO);
}

#[test]
fn edits_stop_at_the_end_of_material_and_refuse_to_go_further() {
    let (mut project, [left, right, _]) = three_shots();
    let edit = project
        .plan_fine_trim(Roll { left, right }, PreserveLinks)
        .unwrap();
    let before = project.clone();
    let refused = project.fine_trim(&edit, seconds(3.5));
    assert_eq!(refused, Err(ClipOpError::NoRoomToTrim));
    assert_eq!(project, before);
    project.fine_trim(&edit, seconds(3.0)).unwrap();
    let frame = project.settings().frame_rate().frame_duration();
    let used = project.clip(right).unwrap();
    assert!(used.duration() >= frame);
}

#[test]
fn transition_on_the_cut_survives_and_limits_the_roll() {
    let (mut project, [left, right, _]) = three_shots();
    project
        .add_transition(
            crate::test_support::cut(left, right),
            seconds(1.0),
            crossfade(),
        )
        .unwrap();
    let room = trim(&mut project, Roll { left, right }, 2.0);
    assert_eq!(project.transitions().len(), 1);
    // Материал кончится через секунду, и ровно столько же осталось до длины перехода.
    assert_eq!(room.forward, seconds(1.0));
    trim(&mut project, Roll { left, right }, -5.0);
    assert_eq!(project.clip(left).unwrap().duration(), seconds(1.0));
    assert_eq!(project.transitions().len(), 1);
}

#[test]
fn refusals_name_the_reason() {
    let (mut project, [left, middle, last]) = three_shots();
    let far = Roll { left, right: last };
    assert_eq!(
        project.plan_fine_trim(far, PreserveLinks),
        Err(ClipOpError::ClipsNotAdjacent)
    );
    project
        .set_clips_reversed(&[middle], false, IgnoreLinks)
        .unwrap();
    project.editable_clip_mut(middle).unwrap().motion = ClipMotion::Hold;
    assert_eq!(
        project.plan_fine_trim(Slip { clip: middle }, IgnoreLinks),
        Err(ClipOpError::NothingToSlip)
    );
    let main = project.main_track().unwrap();
    project
        .set_track_state(main, crate::model::project::TrackState::Lock(true))
        .unwrap();
    assert_eq!(
        project.plan_fine_trim(Slip { clip: left }, PreserveLinks),
        Err(ClipOpError::TrackLocked)
    );
}

#[test]
fn unlinked_sound_stays_where_it_was() {
    let (mut project, [left, right, _]) = three_shots();
    let edit = project
        .plan_fine_trim(Roll { left, right }, IgnoreLinks)
        .unwrap();
    project.fine_trim(&edit, seconds(1.0)).unwrap();
    assert_eq!(spans(&project, TrackKind::Audio)[0], (0.0, 4.0, 3.0));
    // Теперь склейки картинки и звука врозь: правка картинки звук больше не трогает.
    trim(&mut project, Roll { left, right }, -2.0);
    assert_eq!(spans(&project, TrackKind::Video)[0], (0.0, 3.0, 3.0));
    assert_eq!(spans(&project, TrackKind::Audio)[0], (0.0, 4.0, 3.0));
}

fn crossfade() -> crate::model::creative::EffectKind {
    crate::test_support::transition("cross_dissolve")
}

#[test]
fn titles_have_no_material_and_give_way_in_both_directions() {
    let mut project = Project::new(Default::default());
    let title = |start| {
        let range = TimeRange::new(seconds(start), seconds(start + 4.0)).unwrap();
        crate::model::project::ClipSpec::text("Title", "Title", range)
    };
    let left = project.connect_clip(title(0.0)).unwrap().main.clip;
    let right = project.connect_clip(title(4.0)).unwrap().main.clip;
    trim(&mut project, Roll { left, right }, -2.0);
    assert_eq!(
        spans(&project, TrackKind::Text),
        [(0.0, 2.0, 0.0), (2.0, 8.0, 0.0)]
    );
    trim(&mut project, Roll { left, right }, 3.0);
    assert_eq!(
        spans(&project, TrackKind::Text),
        [(0.0, 5.0, 0.0), (5.0, 8.0, 0.0)]
    );
    // И обычная обрезка: начало титра тянется влево.
    project
        .trim_clip(right, ClipEdge::Start, seconds(4.5))
        .unwrap();
}

#[test]
fn sliding_by_the_sound_moves_the_neighbour_of_the_picture() {
    let (mut project, [first, second, _]) = three_shots();
    // Первый кадр немой: рядом со звуком второго клипа никого нет.
    let silent = project.linked_partners(first);
    project
        .delete_clip(silent[0], &Knowledge::default())
        .unwrap();
    let sound = project.linked_partners(second)[0];
    trim(&mut project, Slide { clip: sound }, -1.0);
    let pictures = spans(&project, TrackKind::Video);
    assert_eq!(pictures[..2], [(0.0, 3.0, 3.0), (3.0, 7.0, 3.0)]);
    assert_eq!(spans(&project, TrackKind::Audio)[0], (3.0, 7.0, 3.0));
}
