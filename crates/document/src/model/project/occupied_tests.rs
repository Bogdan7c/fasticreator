use super::*;
use crate::model::{
    media::MediaKind,
    project::{ClipSpec, Speed},
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(from: f64, to: f64) -> TimeRange {
    TimeRange::new(secs(from), secs(to)).unwrap()
}

/// Дорожки сверху вниз с клипами `(начало, конец)`.
fn montage(rows: &[(TrackKind, &[(f64, f64)])]) -> (Project, Vec<Vec<ClipId>>) {
    let mut project = Project::new(Default::default());
    let mut add_source = |kind| {
        project
            .add_media_source("source", kind, secs(100.0))
            .unwrap()
    };
    let film = add_source(MediaKind::Video);
    let voice = add_source(MediaKind::Audio);
    let clips = rows.iter().map(|(kind, spans)| {
        let track = project.add_track(*kind, "row");
        let spans = spans.iter().map(|(from, to)| {
            let place = range(*from, *to);
            let media = |source, kind| {
                ClipSpec::media("clip", source, place, Time::ZERO, Speed::NORMAL).with_stream(kind)
            };
            let spec = match kind {
                TrackKind::Text => ClipSpec::text("title", "title", place),
                TrackKind::Video => media(film, MediaKind::Video),
                TrackKind::Audio => media(voice, MediaKind::Audio),
            };
            project.add_clip(track, spec).unwrap()
        });
        spans.collect()
    });
    let clips = clips.collect();
    (project, clips)
}

/// Ведёт клипы на `rows` строк и в новое начало первого из них.
fn led(
    project: &Project,
    clips: &[ClipId],
    to: f64,
    rows: i64,
) -> (Vec<EditStep>, Vec<PlannedClip>) {
    let mut moving = project.clip_snapshot();
    moving.retain(|planned| clips.contains(&planned.clip));
    let lead = moving.iter().find(|it| it.clip == clips[0]).unwrap().start;
    let shift = secs(to).ticks() - lead.ticks();
    let steps = moving.iter().map(|planned| {
        let row = row_after(planned.track_index, rows).unwrap();
        EditStep::Move {
            clip: planned.clip,
            to_track: project.tracks()[row].id(),
            start: Time::from_ticks(planned.start.ticks() + shift),
        }
    });
    (steps.collect(), moving)
}

fn row_of(project: &Project, settled: &Settled, wanted: ClipId) -> Option<usize> {
    let track = settled.steps.iter().find_map(|step| match *step {
        EditStep::Move { clip, to_track, .. } if clip == wanted => Some(to_track),
        _ => None,
    })?;
    let mut tracks = project.tracks().iter();
    tracks.position(|known| known.id() == track)
}

const TEXT: TrackKind = TrackKind::Text;
const VIDEO: TrackKind = TrackKind::Video;
const AUDIO: TrackKind = TrackKind::Audio;

#[test]
fn a_free_place_changes_nothing() {
    let (project, clips) = montage(&[(TEXT, &[(0.0, 2.0), (5.0, 6.0)])]);
    let (steps, moving) = led(&project, &clips[0][..1], 3.0, 0);
    let settled = project.settle_aside(steps.clone(), &moving);
    assert_eq!((settled.steps, settled.new_rows), (steps.clone(), vec![]));
    let links = LinkPolicy::PreserveLinks;
    let (spots, over) = project.settle_over(steps.clone(), &moving, clips[0][0], links);
    assert_eq!((spots, over.steps), (vec![], steps));
}

/// Титру годится и дорожка ниже, картинке — нет: там её закрыли бы.
#[test]
fn a_title_may_go_below_and_a_picture_may_not() {
    let busy: &[(f64, f64)] = &[(0.0, 2.0), (5.0, 9.0)];
    let (project, clips) = montage(&[(TEXT, busy), (TEXT, &[(0.0, 1.0)]), (VIDEO, &[(0.0, 9.0)])]);
    let (steps, moving) = led(&project, &clips[0][..1], 6.0, 0);
    let settled = project.settle_aside(steps, &moving);
    assert_eq!(row_of(&project, &settled, clips[0][0]), Some(1));
    assert_eq!(settled.new_rows, []);

    let main: &[(f64, f64)] = &[(0.0, 9.0)];
    let (project, clips) = montage(&[(VIDEO, busy), (VIDEO, &[(0.0, 1.0)]), (VIDEO, main)]);
    let (steps, moving) = led(&project, &clips[0][..1], 6.0, 0);
    let settled = project.settle_aside(steps, &moving);
    let top = NewRow {
        kind: VIDEO,
        place: NewTrackPlace::Above(project.tracks()[0].id()),
        clips: vec![(clips[0][0], secs(6.0))],
    };
    assert_eq!((settled.steps, settled.new_rows), (vec![], vec![top]));
}

/// Титр над плашкой: место занято только у плашки, но уходят оба и порядка не меняют.
#[test]
fn a_pair_of_layers_keeps_its_order() {
    let rows: [(TrackKind, &[(f64, f64)]); 2] =
        [(TEXT, &[(0.0, 2.0)]), (TEXT, &[(0.0, 2.0), (5.0, 9.0)])];
    let (mut project, clips) = montage(&rows);
    let pair = [clips[0][0], clips[1][0]];
    let (steps, moving) = led(&project, &pair, 6.0, 0);
    let settled = project.settle_aside(steps, &moving);
    assert_eq!(settled.new_rows.len(), 2);
    for row in settled.new_rows {
        project.move_clips_to_new_track(row).unwrap();
    }
    let order: Vec<ClipId> = project.clip_snapshot().iter().map(|it| it.clip).collect();
    assert_eq!(order, [pair[0], pair[1], clips[1][1]]);
}

#[test]
fn a_locked_track_is_passed_by() {
    let rows: [(TrackKind, &[(f64, f64)]); 3] =
        [(TEXT, &[]), (TEXT, &[]), (TEXT, &[(0.0, 2.0), (5.0, 9.0)])];
    let (mut project, clips) = montage(&rows);
    let near = project.tracks()[1].id();
    project
        .set_track_state(near, crate::model::project::TrackState::Lock(true))
        .unwrap();
    let (steps, moving) = led(&project, &clips[2][..1], 6.0, 0);
    let settled = project.settle_aside(steps, &moving);
    assert_eq!(row_of(&project, &settled, clips[2][0]), Some(0));
}

/// Звук соседей монтажа заходит друг на друга нарочно, а чужой музыке под ним не место.
#[test]
fn neighbouring_sounds_of_the_montage_may_overlap() {
    let rows: [(TrackKind, &[(f64, f64)]); 2] = [
        (VIDEO, &[(0.0, 2.0), (4.0, 6.0)]),
        (AUDIO, &[(0.0, 2.0), (3.0, 6.0), (8.0, 9.0)]),
    ];
    let (mut project, clips) = montage(&rows);
    for (picture, sound) in clips[0].iter().zip(&clips[1]) {
        project.link_clips(&[*picture, *sound]).unwrap();
    }
    let pair = [clips[0][0], clips[1][0]];
    let (steps, moving) = led(&project, &pair, 2.0, 0);
    let settled = project.settle_aside(steps.clone(), &moving);
    assert_eq!((settled.steps, settled.new_rows), (steps, vec![]));
    let (steps, moving) = led(&project, &pair, 7.5, 0);
    let settled = project.settle_aside(steps, &moving);
    let [row] = &settled.new_rows[..] else {
        panic!("звуку нужна своя дорожка: {settled:?}");
    };
    assert_eq!((row.kind, row.place), (AUDIO, NewTrackPlace::Bottom));
    assert_eq!(row.clips, [(clips[1][0], secs(7.5))]);
    assert_eq!(row_of(&project, &settled, clips[0][0]), Some(0));
}

#[test]
fn a_cleared_spot_leaves_the_rest() {
    let (mut project, clips) = montage(&[(TEXT, &[(0.0, 9.0)]), (TEXT, &[(0.0, 1.0)])]);
    let track = project.tracks()[0].id();
    let spot = TakenSpot {
        track,
        range: range(3.0, 5.0),
    };
    let spans = |project: &Project| -> Vec<TimeRange> {
        let clips = project.tracks()[0].clips().iter();
        clips.map(Clip::timeline).collect()
    };
    let keep = [clips[0][0]];
    project
        .clear_spot(
            spot,
            &keep,
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(spans(&project), [range(0.0, 9.0)], "свой клип не трогают");
    project
        .clear_spot(spot, &[], LinkPolicy::PreserveLinks, &Knowledge::default())
        .unwrap();
    assert_eq!(spans(&project), [range(0.0, 3.0), range(5.0, 9.0)]);
    let unknown = TakenSpot {
        track: TrackId::from_value(9_999),
        ..spot
    };
    let refused = project.clear_spot(
        unknown,
        &[],
        LinkPolicy::PreserveLinks,
        &Knowledge::default(),
    );
    assert_eq!(refused, Err(ClipOpError::TrackNotFound));
}

/// Звук затирают на его дорожке, а картинка, которой он принадлежал, стоит в монтаже дальше.
#[test]
fn clearing_a_sound_spares_its_picture() {
    let (mut project, clips) = montage(&[(VIDEO, &[(0.0, 4.0)]), (AUDIO, &[(0.0, 4.0)])]);
    project.link_clips(&[clips[0][0], clips[1][0]]).unwrap();
    let spot = TakenSpot {
        track: project.tracks()[1].id(),
        range: range(0.0, 4.0),
    };
    project
        .clear_spot(spot, &[], LinkPolicy::PreserveLinks, &Knowledge::default())
        .unwrap();
    assert!(project.clip(clips[0][0]).is_some());
    assert!(project.clip(clips[1][0]).is_none());
}

#[test]
fn a_clip_that_only_touched_its_neighbour_stands_edge_to_edge() {
    let (project, _) = montage(&[(TEXT, &[(2.0, 4.0), (6.0, 8.0), (8.5, 8.7)])]);
    let track = project.tracks()[0].id();
    let pressed =
        |from: f64, to: f64| project.pressed_start(track, range(from, to), &[], secs(0.5));
    // Задел правый край соседа и левый край соседа.
    assert_eq!(pressed(3.75, 5.0), Some(secs(4.0)));
    assert_eq!(pressed(4.5, 6.25), Some(secs(4.25)));
    // Заехал глубоко, никого не задел, между соседями тесно.
    assert_eq!(pressed(3.0, 5.0), None);
    assert_eq!(pressed(4.0, 6.0), None);
    assert_eq!(pressed(3.75, 6.25), None);
    // Отодвинуть некуда: дальше стоит следующий.
    assert_eq!(pressed(7.75, 8.5), None);
    // Короткий клип накрыли целиком: это не «задел».
    assert_eq!(pressed(8.4, 9.4), None);
    // Раньше начала проекта места нет.
    assert_eq!(pressed(0.25, 2.5), None);
}

#[test]
fn a_new_clip_finds_a_free_row() {
    let (project, _) = montage(&[
        (VIDEO, &[]),
        (VIDEO, &[(0.0, 4.0)]),
        (VIDEO, &[(0.0, 9.0)]),
        (AUDIO, &[(0.0, 4.0)]),
    ]);
    let rows: Vec<TrackId> = project.tracks().iter().map(Track::id).collect();
    assert_eq!(project.row_for_new(rows[1], range(5.0, 6.0)), Ok(rows[1]));
    assert_eq!(project.row_for_new(rows[1], range(1.0, 2.0)), Ok(rows[0]));
    let below = Err(NewTrackPlace::Bottom);
    assert_eq!(project.row_for_new(rows[3], range(1.0, 2.0)), below);
}

/// Картинку кладут на чужую картинку: та исчезает вместе со своим звуком, и новый звук встаёт на его
/// место. Чужая музыка при этом цела: от неё звук уходит на другую дорожку.
#[test]
fn a_replacing_picture_takes_the_place_of_the_whole_pair() {
    for (music, place) in [(&[][..], Some(3)), (&[(6.0, 7.0)][..], None)] {
        let rows: [(TrackKind, &[(f64, f64)]); 5] = [
            (VIDEO, &[(0.0, 2.0), (5.0, 9.0)]),
            (VIDEO, &[(0.0, 9.0)]),
            (AUDIO, &[(0.0, 9.0)]),
            (AUDIO, &[(0.0, 2.0), (5.0, 9.0)]),
            (AUDIO, &[(0.0, 9.0)]),
        ];
        let mut rows = rows.to_vec();
        if !music.is_empty() {
            rows[3].1 = &[(0.0, 2.0), (5.0, 9.0), (6.0, 7.0)];
        }
        let (mut project, clips) = montage(&rows);
        for (picture, sound) in clips[0].iter().zip(&clips[3]) {
            project.link_clips(&[*picture, *sound]).unwrap();
        }
        let pair = [clips[0][0], clips[3][0]];
        let (steps, moving) = led(&project, &pair, 6.0, 0);
        let links = LinkPolicy::PreserveLinks;
        let (spots, settled) = project.settle_over(steps, &moving, pair[0], links);
        let taken = TakenSpot {
            track: project.tracks()[0].id(),
            range: range(6.0, 8.0),
        };
        assert_eq!(spots, [taken]);
        assert_eq!(row_of(&project, &settled, pair[0]), Some(0));
        assert_eq!(row_of(&project, &settled, pair[1]), place);
        assert_eq!(settled.new_rows.len(), usize::from(place.is_none()));
    }
}

/// Затирая чужой звук, свою картинку на соседнюю картинку монтажа не кладут: переносу мешает она.
#[test]
fn a_replacing_sound_does_not_push_its_picture_onto_the_montage() {
    let spans: &[(f64, f64)] = &[(0.0, 2.0), (4.0, 6.0)];
    let (mut project, clips) = montage(&[(VIDEO, spans), (AUDIO, spans)]);
    let pair = [clips[1][0], clips[0][0]];
    project.link_clips(&pair).unwrap();
    let mut moving = project.clip_snapshot();
    moving.retain(|planned| pair.contains(&planned.clip));
    let replaces = OccupiedSpot::Replaces;
    let plan = |primary| project.plan_shift(&moving, primary, secs(4.0), 0, replaces);
    use crate::model::project::ShiftPlan;
    assert_eq!(plan(pair[0]), ShiftPlan::Conflict { by: clips[0][1] });
    assert!(matches!(plan(pair[1]), ShiftPlan::Placed(_)));
}
