//! Правки нескольких клипов: дыры, связь, переходы и отказы.

use super::*;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, MediaPlace, NewTrackPlace, Speed, TrackKind};
use LinkPolicy::{IgnoreLinks, PreserveLinks};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Видео со звуком, разрезанное на пары `[0,2) [2,5) [5,9)`.
struct Montage {
    project: Project,
    videos: Vec<ClipId>,
    sounds: Vec<ClipId>,
}

fn montage() -> Montage {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let media = project
        .add_source(
            MediaSourceSpec::new("talk.mp4", streams, seconds(30.0)).with_path("/tmp/talk.mp4"),
        )
        .unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(9.0)).unwrap();
    let spec = ClipSpec::media("talk.mp4", media, range, Time::ZERO, Speed::NORMAL);
    let inserted = project
        .insert_media(spec, MediaPlace::NewTrack(NewTrackPlace::Bottom))
        .unwrap();
    let mut videos = vec![inserted.main.clip];
    let mut sounds = vec![inserted.sound.unwrap().clip];
    for (index, at) in [2.0, 5.0].into_iter().enumerate() {
        let rights = project
            .split_clips(&[videos[index]], seconds(at), PreserveLinks)
            .unwrap();
        videos.push(rights[0]);
        sounds.push(rights[1]);
    }
    Montage {
        project,
        videos,
        sounds,
    }
}

impl Montage {
    fn spans(&self, clips: &[ClipId]) -> Vec<(f64, f64)> {
        clips
            .iter()
            .filter_map(|clip| self.project.clip(*clip))
            .map(|clip| (clip.start().as_secs_f64(), clip.end().as_secs_f64()))
            .collect()
    }

    /// Картинка и её звук стоят одинаково.
    fn assert_pairs_at(&self, expected: &[(f64, f64)]) {
        assert_eq!(self.spans(&self.videos), expected, "картинка");
        assert_eq!(self.spans(&self.sounds), expected, "звук");
    }

    fn dissolve(&mut self, left: usize) {
        let kind = crate::test_support::transition("cross_dissolve");
        self.project
            .add_transition(
                crate::test_support::cut(self.videos[left], self.videos[left + 1]),
                seconds(1.0),
                kind,
            )
            .unwrap();
    }
}

#[test]
fn deleting_closes_or_keeps_the_gap_as_asked() {
    for (gap, after) in [
        (GapPolicy::Keep, [(0.0, 2.0), (5.0, 9.0)]),
        (GapPolicy::CloseOnMainTrack, [(0.0, 2.0), (2.0, 6.0)]),
        (GapPolicy::Close, [(0.0, 2.0), (2.0, 6.0)]),
    ] {
        let mut montage = montage();
        let deleted = montage
            .project
            .delete_clips(
                &[montage.videos[1]],
                gap,
                PreserveLinks,
                &Knowledge::default(),
            )
            .unwrap();
        assert_eq!(deleted, [montage.videos[1], montage.sounds[1]]);
        montage.assert_pairs_at(&after);
    }
}

#[test]
fn deleting_several_clips_shifts_the_rest_once() {
    let mut montage = montage();
    let both = [montage.videos[0], montage.videos[1]];
    montage
        .project
        .delete_clips(
            &both,
            GapPolicy::Close,
            PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    montage.assert_pairs_at(&[(0.0, 4.0)]);
}

#[test]
fn unlinked_delete_touches_only_its_own_track() {
    let mut montage = montage();
    montage
        .project
        .delete_clips(
            &[montage.videos[0]],
            GapPolicy::Close,
            IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(montage.spans(&montage.videos), [(0.0, 3.0), (3.0, 7.0)]);
    assert_eq!(
        montage.spans(&montage.sounds),
        [(0.0, 2.0), (2.0, 5.0), (5.0, 9.0)]
    );
}

#[test]
fn transition_survives_when_its_clips_move_together() {
    let mut montage = montage();
    montage.dissolve(1);
    let kept = montage.project.transitions().to_vec();
    montage
        .project
        .delete_clips(
            &[montage.videos[0]],
            GapPolicy::Close,
            PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(montage.project.transitions(), kept);
    montage
        .project
        .delete_clips(
            &[montage.videos[2]],
            GapPolicy::Close,
            PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert!(montage.project.transitions().is_empty());
}

#[test]
fn trimming_to_a_point_closes_the_gap_on_either_side() {
    for (edge, after, source_start) in [
        (ClipEdge::Start, [(0.0, 2.0), (2.0, 4.0), (4.0, 8.0)], 3.0),
        (ClipEdge::End, [(0.0, 2.0), (2.0, 3.0), (3.0, 7.0)], 2.0),
    ] {
        let mut montage = montage();
        montage
            .project
            .trim_clips_to(
                &[montage.videos[1]],
                edge,
                seconds(3.0),
                GapPolicy::CloseOnMainTrack,
                PreserveLinks,
            )
            .unwrap();
        montage.assert_pairs_at(&after);
        let clip = montage.project.clip(montage.videos[1]).unwrap();
        assert_eq!(clip.source_start(), seconds(source_start));
    }
}

#[test]
fn trimming_away_from_the_point_is_refused() {
    let mut montage = montage();
    let result = montage.project.trim_clips_to(
        &[montage.videos[0]],
        ClipEdge::End,
        seconds(7.0),
        GapPolicy::Close,
        PreserveLinks,
    );
    assert_eq!(result, Err(ClipOpError::SplitPointOutsideClip));
}

#[test]
fn gap_is_found_and_closed_only_between_clips() {
    let mut montage = montage();
    let track = montage
        .project
        .track_of_clip(montage.videos[0])
        .unwrap()
        .id();
    montage
        .project
        .delete_clips(
            &[montage.videos[1]],
            GapPolicy::Keep,
            PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    let gap = montage.project.gap_at(track, seconds(3.0)).unwrap();
    assert_eq!((gap.start(), gap.end()), (seconds(2.0), seconds(5.0)));
    assert_eq!(montage.project.gap_at(track, seconds(1.0)), None);
    assert_eq!(montage.project.gap_at(track, seconds(20.0)), None);
    assert_eq!(
        montage
            .project
            .close_gap(track, seconds(20.0), PreserveLinks),
        Err(ClipOpError::NoGapHere)
    );
    montage
        .project
        .close_gap(track, seconds(3.0), PreserveLinks)
        .unwrap();
    montage.assert_pairs_at(&[(0.0, 2.0), (2.0, 6.0)]);
}

#[test]
fn covered_part_of_an_overlay_track_is_not_a_gap() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let [first, _, last] = [(0.0, 4.0), (3.0, 6.0), (6.0, 8.0)].map(|(start, end)| {
        let range = TimeRange::new(seconds(start), seconds(end)).unwrap();
        project
            .add_clip(track, ClipSpec::text("Title", "Text", range))
            .unwrap()
    });
    project
        .delete_clips(
            &[first],
            GapPolicy::Close,
            PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    // Свободны только три секунды: четвёртую закрывает соседний титр.
    assert_eq!(project.clip(last).unwrap().start(), seconds(3.0));
}

#[test]
fn locked_partner_refuses_the_whole_edit() {
    let mut montage = montage();
    let sounds = montage
        .project
        .track_of_clip(montage.sounds[0])
        .unwrap()
        .id();
    montage
        .project
        .set_track_state(sounds, crate::model::project::TrackState::Lock(true))
        .unwrap();
    for result in [
        montage
            .project
            .clone()
            .delete_clips(
                &[montage.videos[0]],
                GapPolicy::Close,
                PreserveLinks,
                &Knowledge::default(),
            )
            .map(|_| ()),
        montage.project.clone().trim_clips_to(
            &[montage.videos[0]],
            ClipEdge::End,
            seconds(1.0),
            GapPolicy::Close,
            PreserveLinks,
        ),
    ] {
        assert_eq!(result, Err(ClipOpError::TrackLocked));
    }
}

#[test]
fn removed_range_moves_every_free_track_and_leaves_locked_ones() {
    let mut montage = montage();
    let music = {
        let streams = MediaStreams::only(crate::model::media::MediaKind::Audio);
        let spec = MediaSourceSpec::new("song", streams, seconds(9.0));
        let media = montage.project.add_source(spec).unwrap();
        let placed = montage.project.place_material(
            super::super::Material::Media(media),
            super::super::SourceEdit::Connect,
            Time::ZERO,
            PreserveLinks,
            &Knowledge::default(),
        );
        placed.unwrap().main.clip
    };
    let track = montage.project.track_of_clip(music).unwrap().id();
    montage
        .project
        .set_track_state(track, crate::model::project::TrackState::Lock(true))
        .unwrap();
    montage.dissolve(1);
    let range = |start, end| TimeRange::new(seconds(start), seconds(end)).unwrap();
    // Отрезок накрывает конец первого клипа и начало второго.
    let gone = montage
        .project
        .remove_range(
            range(1.0, 3.0),
            GapPolicy::Close,
            &[],
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(gone.len(), 4, "по куску от двух клипов и их звука");
    assert_eq!(montage.spans(&[music]), [(0.0, 9.0)]);
    let ends: Vec<f64> = montage
        .project
        .tracks()
        .iter()
        .filter(|other| other.id() != track)
        .map(|track| track.clips().last().unwrap().end().as_secs_f64())
        .collect();
    assert_eq!(ends, [7.0, 7.0]);
    assert_eq!(montage.project.transitions().len(), 1, "переход потерян");
    let nothing = montage.project.remove_range(
        range(20.0, 21.0),
        GapPolicy::Close,
        &[],
        &Knowledge::default(),
    );
    assert_eq!(nothing, Err(ClipOpError::NothingInRange));
}

#[test]
fn range_is_not_cut_when_a_locked_partner_would_fall_behind() {
    let mut montage = montage();
    let sounds = montage.project.track_of_clip(montage.sounds[0]).unwrap();
    let lock = crate::model::project::TrackState::Lock(true);
    let sounds = sounds.id();
    montage.project.set_track_state(sounds, lock).unwrap();
    // Границы отрезка совпадают со склейками: резать нечего, но звук остался бы на месте.
    let first = TimeRange::new(Time::ZERO, seconds(2.0)).unwrap();
    for gap in [GapPolicy::Close, GapPolicy::Keep] {
        let result = montage
            .project
            .clone()
            .remove_range(first, gap, &[], &Knowledge::default());
        assert_eq!(result, Err(ClipOpError::LinkedTrackLocked));
    }
}

#[test]
fn removed_range_keeps_offset_picture_and_sound_linked() {
    let mut montage = montage();
    let (video, sound) = (montage.videos[2], montage.sounds[2]);
    // Звук клипа [5, 9) начинается на секунду раньше картинки.
    montage
        .project
        .trim_clip(video, ClipEdge::Start, seconds(6.0))
        .unwrap();
    let range = TimeRange::new(seconds(5.5), seconds(7.0)).unwrap();
    montage
        .project
        .remove_range(range, GapPolicy::Close, &[], &Knowledge::default())
        .unwrap();
    let last = |kind| {
        let mut tracks = montage.project.tracks().iter();
        let track = tracks.find(|track| track.kind() == kind).unwrap();
        track.clips().last().unwrap()
    };
    let (picture, voice) = (last(TrackKind::Video), last(TrackKind::Audio));
    assert_eq!(picture.timeline(), voice.timeline());
    assert_eq!(picture.source_start(), voice.source_start());
    assert_eq!(montage.project.linked_partners(picture.id()), [voice.id()]);
    assert!(!montage.project.has_link(sound), "остаток звука без пары");
}

#[test]
fn unlinked_clip_joins_an_existing_pair() {
    let mut montage = montage();
    let (video, sound) = (montage.videos[0], montage.sounds[0]);
    montage.project.unlink_clips(&[video]).unwrap();
    montage.project.link_clips(&[video, sound]).unwrap();
    assert_eq!(montage.project.linked_partners(video), [sound]);
}

fn speed(multiplier: f32) -> Speed {
    Speed::from_multiplier(multiplier).unwrap()
}

/// Ускорение и замедление первой пары двигает остальные вместе со звуком: ни дыр, ни наложений.
#[test]
fn retiming_moves_the_rest_of_the_main_track() {
    for (multiplier, first_end) in [(2.0, 1.0), (0.5, 4.0)] {
        let mut montage = montage();
        for clip in [montage.videos[0], montage.sounds[0]] {
            montage
                .project
                .retime_clips(
                    vec![crate::model::project::ClipPace {
                        clip,
                        speed: speed(multiplier).into(),
                    }],
                    GapPolicy::CloseOnMainTrack,
                    PreserveLinks,
                )
                .unwrap();
        }
        let expected = vec![
            (0.0, first_end),
            (first_end, first_end + 3.0),
            (first_end + 3.0, first_end + 7.0),
        ];
        assert_eq!(montage.spans(&montage.videos), expected, "{multiplier}x");
        assert_eq!(montage.spans(&montage.sounds), expected, "{multiplier}x");
    }
}

/// Без магнита ускорение оставляет дыру, а замедление всё равно никого не накрывает.
#[test]
fn retiming_without_the_magnet_only_makes_room() {
    let mut montage = montage();
    let first = montage.videos[0];
    let mut retime = |multiplier| {
        montage
            .project
            .retime_clips(
                vec![crate::model::project::ClipPace {
                    clip: first,
                    speed: speed(multiplier).into(),
                }],
                GapPolicy::Keep,
                PreserveLinks,
            )
            .unwrap();
        montage.spans(&montage.videos)
    };
    assert_eq!(retime(2.0), [(0.0, 1.0), (2.0, 5.0), (5.0, 9.0)]);
    assert_eq!(retime(1.0), [(0.0, 2.0), (2.0, 5.0), (5.0, 9.0)]);
    assert_eq!(retime(0.5), [(0.0, 4.0), (4.0, 7.0), (7.0, 11.0)]);
}

#[test]
fn retiming_keeps_the_transition_on_the_cut() {
    let mut montage = montage();
    montage.dissolve(0);
    montage
        .project
        .retime_clips(
            vec![crate::model::project::ClipPace {
                clip: montage.videos[0],
                speed: speed(0.5).into(),
            }],
            GapPolicy::CloseOnMainTrack,
            PreserveLinks,
        )
        .unwrap();
    assert_eq!(montage.project.transitions().len(), 1);
}

/// Два выреза почти вплотную не оставляют между собой клочка, а лезвие у самого края не режет.
#[test]
fn a_piece_shorter_than_a_frame_is_never_made() {
    let base = montage();
    let frame = base.project.settings().frame_rate().frame_duration();
    let after = |ticks: i64| Time::from_ticks(seconds(3.0).ticks() + ticks);
    let half = frame.ticks() / 2;
    let mut project = base.project.clone();
    let ranges = [
        TimeRange::new(seconds(2.5), seconds(3.0)).unwrap(),
        TimeRange::new(after(half), after(half + frame.ticks() * 5)).unwrap(),
    ];
    project
        .remove_ranges(&ranges, GapPolicy::Close, &[], &Knowledge::default())
        .unwrap();
    let clips = || project.tracks().iter().flat_map(|track| track.clips());
    assert!(clips().all(|clip| clip.duration() >= frame));

    let mut project = base.project.clone();
    let near = Time::from_ticks(seconds(5.0).ticks() - half);
    let refused = project.split_clips(&[base.videos[1]], near, PreserveLinks);
    assert_eq!(refused, Err(ClipOpError::SplitPointOutsideClip));
    let whole = Time::from_ticks(seconds(5.0).ticks() - frame.ticks());
    assert!(
        project
            .split_clips(&[base.videos[1]], whole, PreserveLinks)
            .is_ok()
    );
}

/// Быстрый клип не ложится на сетку кадров, и после вырезания не остаётся клочка короче кадра.
#[test]
fn cutting_fast_clips_leaves_no_scraps() {
    let mut fast = montage();
    let paces =
        fast.videos
            .iter()
            .chain(&fast.sounds)
            .map(|clip| crate::model::project::ClipPace {
                clip: *clip,
                speed: speed(7.0).into(),
            });
    let paces = paces.collect();
    fast.project
        .retime_clips(paces, GapPolicy::Close, PreserveLinks)
        .unwrap();
    let frame = fast.project.settings().frame_rate().frame_duration();
    let at = |frames: i64| Time::from_ticks(frame.ticks() * frames);
    let mut scraps = Vec::new();
    for from in 0..38 {
        for to in from + 1..39 {
            let mut project = fast.project.clone();
            let range = TimeRange::new(at(from), at(to)).unwrap();
            project
                .remove_range(range, GapPolicy::Close, &[], &Knowledge::default())
                .unwrap();
            let clips = project.tracks().iter().flat_map(|track| track.clips());
            let short = clips.filter(|clip| clip.duration() < frame);
            scraps.extend(short.map(|clip| (from, to, clip.timeline())));
            for (video, sound) in fast.videos.iter().zip(&fast.sounds) {
                let span = |clip: &ClipId| project.clip(*clip).map(Clip::timeline);
                assert_eq!(span(video), span(sound), "звук разошёлся: {from}..{to}");
            }
        }
    }
    assert!(scraps.is_empty(), "{scraps:?}");
}

/// Пары находят одним обходом монтажа, а ответ тот же, что у каждого клипа по отдельности: каждый по разу и в том же порядке.
#[test]
fn partners_of_many_clips_are_the_partners_of_each() {
    let Montage {
        mut project,
        videos,
        sounds,
    } = montage();
    project.unlink_clips(&[videos[1]]).unwrap();
    let asked = [sounds[2], videos[0], videos[1], videos[2], sounds[0]];
    for links in [PreserveLinks, IgnoreLinks] {
        let mut expected = Vec::new();
        for clip in asked {
            let partners = match links {
                PreserveLinks => project.linked_partners(clip),
                IgnoreLinks => Vec::new(),
            };
            for id in std::iter::once(clip).chain(partners) {
                if !expected.contains(&id) {
                    expected.push(id);
                }
            }
        }
        assert_eq!(project.with_partners(&asked, links), expected, "{links:?}");
    }
}
