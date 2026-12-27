use super::*;
use crate::{
    model::{
        clip_style::{ClipStyle, CropInsets},
        ids::ClipId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        motion::{Actor, Cycle, CycleKind, Edges, TravelPreset},
        project::{
            ClipEdge, ClipFades, ClipSpec, LinkPolicy, MediaPlace, Speed, TrackKind, TrackState,
        },
        time::TimeRange,
    },
    test_support::transition,
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Немое видео с нулевой секунды по восьмую.
fn filmed() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("film", streams, seconds(20.0));
    let source = project.add_source(source).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
    let spec = ClipSpec::media("film", source, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    (project, clip)
}

fn moving(edge: Edge, preset: MovePreset) -> MotionKind {
    MotionKind::Move {
        edge,
        movement: preset.movement(Subject::Picture),
    }
}

fn dissolve(edge: Edge) -> MotionKind {
    MotionKind::Join {
        edge,
        duration: seconds(1.0),
        effect: transition("cross_dissolve"),
    }
}

fn add(project: &mut Project, clip: ClipId, kind: MotionKind) -> MotionId {
    let edit = MotionEdit::Add(kind);
    assert_eq!(
        project.edit_clip_motion(clip, edit, &Knowledge::default()),
        Ok(EditOutcome::Changed)
    );
    motions(project, clip).last().unwrap().id()
}

fn motions(project: &Project, clip: ClipId) -> Vec<Motion> {
    project.clip(clip).unwrap().motions().as_slice().to_vec()
}

fn pose(project: &Project, clip: ClipId, at: f64) -> crate::model::motion::Pose {
    let actor = Actor::new(Subject::Picture, project.settings().frame_size());
    let clip = project.clip(clip).unwrap();
    let local = clip.local_time(seconds(at));
    clip.motions().pose_at(local, clip.duration(), actor)
}

#[test]
fn motions_are_added_changed_switched_and_removed() {
    let (mut project, clip) = filmed();
    let id = add(&mut project, clip, moving(Edge::In, MovePreset::Pop));
    assert_eq!(pose(&project, clip, 0.0).scale, 0.0);
    let off = |is_on| MotionEdit::Switch { motion: id, is_on };
    project
        .edit_clip_motion(clip, off(false), &Knowledge::default())
        .unwrap();
    assert_eq!(pose(&project, clip, 0.0).scale, 100.0);
    assert_eq!(
        project.edit_clip_motion(clip, off(false), &Knowledge::default()),
        Ok(EditOutcome::Unchanged)
    );
    project
        .edit_clip_motion(clip, off(true), &Knowledge::default())
        .unwrap();
    let change = MotionEdit::Change {
        motion: id,
        kind: moving(Edge::In, MovePreset::Slide),
    };
    project
        .edit_clip_motion(clip, change, &Knowledge::default())
        .unwrap();
    assert_eq!(pose(&project, clip, 0.0).x, -100.0);
    project
        .edit_clip_motion(clip, MotionEdit::Remove(id), &Knowledge::default())
        .unwrap();
    assert!(motions(&project, clip).is_empty());
    let gone = project.edit_clip_motion(clip, MotionEdit::Remove(id), &Knowledge::default());
    assert_eq!(gone, Err(ClipOpError::MotionNotFound));
}

/// Главная боль соседних программ: после подрезки появление и уход остаются на своих краях.
#[test]
fn trimming_and_stretching_keep_the_motions_at_their_edges() {
    let (mut project, clip) = filmed();
    add(&mut project, clip, moving(Edge::In, MovePreset::Fade));
    add(&mut project, clip, moving(Edge::Out, MovePreset::Fade));
    for (edge, at, start, end) in [
        (ClipEdge::End, 5.0, 0.0, 5.0),
        (ClipEdge::Start, 2.0, 2.0, 5.0),
        (ClipEdge::End, 11.0, 2.0, 11.0),
    ] {
        project.trim_clip(clip, edge, seconds(at)).unwrap();
        let opacity = |at| pose(&project, clip, at).opacity.round();
        assert_eq!(opacity(start), 0.0);
        assert_eq!(opacity(start + 0.25), 50.0);
        assert_eq!(opacity((start + end) / 2.0), 100.0);
        assert_eq!(opacity(end - 0.25), 50.0);
    }
    project
        .set_clip_speed(clip, Speed::from_multiplier(3.0).unwrap().into())
        .unwrap();
    let length = project.clip(clip).unwrap().duration();
    assert_eq!(length, seconds(3.0));
    assert_eq!(
        project.clip(clip).unwrap().edge_motion(Edge::In),
        seconds(0.5)
    );
}

#[test]
fn a_split_goes_unnoticed_and_the_halves_grow_together_again() {
    let (mut project, clip) = filmed();
    add(&mut project, clip, moving(Edge::In, MovePreset::Pop));
    add(&mut project, clip, dissolve(Edge::Out));
    let shake = Cycle::new(CycleKind::Shake, Subject::Picture);
    add(&mut project, clip, MotionKind::Cycle(shake));
    let drift = TravelPreset::Drift.travel(Subject::Picture);
    add(&mut project, clip, MotionKind::Travel(drift));
    let moments: Vec<f64> = (0..32).map(|step| f64::from(step) * 0.25).collect();
    let before: Vec<_> = moments.iter().map(|at| pose(&project, clip, *at)).collect();
    let right = project
        .split_clips(&[clip], seconds(3.1), LinkPolicy::IgnoreLinks)
        .unwrap()[0];
    let places = |clip| {
        let motions = motions(&project, clip).into_iter();
        motions.map(|motion| motion.place()).collect::<Vec<_>>()
    };
    let during = [MotionPlace::During; 2];
    assert_eq!(places(clip), [&[MotionPlace::In], &during[..]].concat());
    assert_eq!(places(right), [&[MotionPlace::Out], &during[..]].concat());
    for (at, before) in moments.iter().zip(before) {
        let side = if *at < 3.1 { clip } else { right };
        let after = pose(&project, side, *at);
        assert!(
            (after.x - before.x).abs() < 1e-3,
            "{at}: {after:?} {before:?}"
        );
        assert!((after.scale - before.scale).abs() < 1e-3, "{at}");
    }
    let mut ids: Vec<_> = [clip, right]
        .into_iter()
        .flat_map(|clip| motions(&project, clip))
        .map(|motion| motion.id())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 6, "у половин свои номера");
}

/// Стоп-кадр посреди клипа не появляется и не уходит, но продолжает то, что шло.
#[test]
fn a_still_frame_only_continues_what_was_going_on() {
    let (mut project, clip) = filmed();
    add(&mut project, clip, moving(Edge::In, MovePreset::Pop));
    let grow = TravelPreset::Grow.travel(Subject::Picture);
    add(&mut project, clip, MotionKind::Travel(grow));
    let still = project
        .freeze_frame(clip, seconds(4.0), seconds(2.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    assert_eq!(motions(&project, still).len(), 1);
    assert!((pose(&project, still, 4.0).scale - 108.0).abs() < 1e-3);
    assert!((pose(&project, still, 5.0).scale - 110.0).abs() < 1e-3);
}

#[test]
fn a_handle_stretches_the_longest_motion_and_an_empty_edge_gets_a_fade() {
    let (mut project, clip) = filmed();
    let stretch = |project: &mut Project, edge, length| {
        let length = seconds(length);
        project.edit_clip_motion(
            clip,
            MotionEdit::Stretch { edge, length },
            &Knowledge::default(),
        )
    };
    let length = |project: &Project, edge| project.clip(clip).unwrap().edge_motion(edge);
    stretch(&mut project, Edge::Out, 1.5).unwrap();
    assert_eq!(length(&project, Edge::Out), seconds(1.5));
    assert_eq!(
        motions(&project, clip)[0].kind().label(Subject::Picture),
        "Fade"
    );
    stretch(&mut project, Edge::Out, 0.0).unwrap();
    assert!(motions(&project, clip).is_empty());

    // Настроенное движение нулём не стирается, а соседнее не длиннее него.
    add(&mut project, clip, moving(Edge::In, MovePreset::Pop));
    add(&mut project, clip, moving(Edge::In, MovePreset::Fade));
    stretch(&mut project, Edge::In, 0.0).unwrap();
    assert_eq!(motions(&project, clip).len(), 2);
    stretch(&mut project, Edge::In, 0.2).unwrap();
    let lengths = motions(&project, clip);
    let lengths: Vec<_> = lengths.iter().map(|one| one.kind().length()).collect();
    assert_eq!(lengths, [Some(seconds(0.2)); 2]);
}

#[test]
fn a_new_transition_replaces_the_one_at_its_edge() {
    let (mut project, clip) = filmed();
    add(&mut project, clip, dissolve(Edge::In));
    add(&mut project, clip, dissolve(Edge::Out));
    let wipe = MotionKind::Join {
        edge: Edge::In,
        duration: seconds(0.5),
        effect: transition("wipe"),
    };
    add(&mut project, clip, wipe.clone());
    let kinds: Vec<_> = motions(&project, clip)
        .into_iter()
        .map(|motion| motion.kind().clone())
        .collect();
    assert_eq!(kinds, [dissolve(Edge::Out), wipe]);
}

#[test]
fn what_does_not_suit_is_refused_and_nothing_changes() {
    let (mut project, clip) = filmed();
    let endless = moving(Edge::In, MovePreset::Fade).with_length(Time::ZERO);
    let refused = project.edit_clip_motion(clip, MotionEdit::Add(endless), &Knowledge::default());
    assert_eq!(refused, Err(ClipOpError::MotionRejected));
    // Эффект клипа картинки не сводит, приводить ею нечего.
    let effect = EffectKind::from(crate::model::effects::BuiltInEffect::GaussianBlur);
    let wrong = MotionKind::Join {
        edge: Edge::In,
        duration: seconds(1.0),
        effect,
    };
    let refused = project.edit_clip_motion(clip, MotionEdit::Add(wrong), &Knowledge::default());
    assert_eq!(refused, Err(ClipOpError::MotionRejected));
    let fades = ClipFades::new(seconds(1.0), seconds(1.0));
    let refused = project.set_clip_fades(clip, fades);
    assert_eq!(refused, Err(ClipOpError::MotionRejected));
    let track = project.tracks()[0].id();
    project
        .set_track_state(track, TrackState::Lock(true))
        .unwrap();
    let edit = MotionEdit::Add(moving(Edge::In, MovePreset::Fade));
    let locked = project.edit_clip_motion(clip, edit, &Knowledge::default());
    assert_eq!(locked, Err(ClipOpError::TrackLocked));
    assert!(motions(&project, clip).is_empty());
}

#[test]
fn copies_carry_the_motions_under_their_own_numbers() {
    let (mut project, clip) = filmed();
    let own = add(&mut project, clip, moving(Edge::In, MovePreset::Drop));
    let fragment = project.copy_clip_fragment(&[clip]).unwrap();
    let copy = project
        .paste_clip_fragment(&fragment, seconds(20.0), LinkPolicy::IgnoreLinks)
        .unwrap()[0];
    let copied = motions(&project, copy);
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].kind(), motions(&project, clip)[0].kind());
    assert_ne!(copied[0].id(), own);
}

/// Край кадра прячут у картинки на весь кадр. Вывеску в углу или вырезанный предмет то же движение
/// раздуло бы без причины.
#[test]
fn only_a_picture_that_fills_the_frame_is_enlarged_to_hide_its_edges() {
    let swing = || MotionKind::Cycle(Cycle::new(CycleKind::Swing, Subject::Picture));
    let drift = || MotionKind::Travel(TravelPreset::Drift.travel(Subject::Picture));
    let small = |style: &mut ClipStyle| style.set_scale_axes(42.0, 42.0);
    let cropped = |style: &mut ClipStyle| style.set_crop(CropInsets::new(0.0, 0.2, 0.0, 0.0));
    type Change = fn(&mut ClipStyle);
    let whole: Change = |_| {};
    let shapes: [(Change, bool); 3] = [(whole, true), (small, false), (cropped, false)];
    for (shape, is_enlarged) in shapes {
        for kind in [swing(), drift()] {
            let (mut project, clip) = filmed();
            shape(&mut project.editable_clip_mut(clip).unwrap().style);
            // Под мышью в меню клип показан таким же, каким станет.
            let parts = [(clip, kind.clone(), Time::ZERO)];
            let audition = project.auditioning(&parts, &Knowledge::default());
            add(&mut project, clip, kind);
            for shown in [&project, &audition] {
                let scale = pose(shown, clip, 2.0).scale;
                assert_eq!(scale > 100.0, is_enlarged, "размер {scale}");
            }
        }
    }
}

/// Решает человек: включённый руками переключатель остаётся включённым.
#[test]
fn hide_edges_turned_on_by_hand_stays_on() {
    let (mut project, clip) = filmed();
    let sign = project.editable_clip_mut(clip).unwrap();
    sign.style.set_scale_axes(42.0, 42.0);
    let mut cycle = Cycle::new(CycleKind::Swing, Subject::Picture);
    let motion = add(&mut project, clip, MotionKind::Cycle(cycle.clone()));
    cycle.edges = Edges::Covered;
    let kind = MotionKind::Cycle(cycle);
    let edit = MotionEdit::Change {
        motion,
        kind: kind.clone(),
    };
    project
        .edit_clip_motion(clip, edit, &Knowledge::default())
        .unwrap();
    assert_eq!(motions(&project, clip)[0].kind(), &kind);
}

/// Показ под мышью трогает только свою копию монтажа и опережает плеер.
#[test]
fn an_audition_runs_ahead_of_the_player() {
    let (project, clip) = filmed();
    let slide = moving(Edge::In, MovePreset::Slide);
    // Плеер стоит на пятой секунде, а показать нужно первый миг.
    let ahead = Time::from_ticks(-seconds(5.0).ticks());
    let shown = project.auditioning(&[(clip, slide, ahead)], &Knowledge::default());
    assert_eq!(pose(&shown, clip, 5.0).x, -100.0);
    assert_eq!(pose(&shown, clip, 7.0).x, 0.0);
    assert!(motions(&project, clip).is_empty());
}

/// Описание клипа проверяют до вставки теми же правилами, по которым клип потом откроется из файла.
#[test]
fn a_new_clip_says_what_does_not_suit_it() {
    let range = TimeRange::new(Time::ZERO, seconds(2.0)).unwrap();
    let title = ClipSpec::text("title", "Привет", range);
    assert_eq!(title.unfit(), None);
    let drawing_itself = MotionKind::Move {
        edge: Edge::In,
        movement: MovePreset::Draw.movement(Subject::Drawing),
    };
    assert!(drawing_itself.is_fit_for(Subject::Drawing));
    let mut strange = title.clone();
    strange.motions = vec![drawing_itself];
    assert_eq!(strange.unfit(), Some(ClipOpError::MotionRejected));
    let mut moving_title = title;
    moving_title.motions = vec![MotionKind::Move {
        edge: Edge::In,
        movement: MovePreset::Pop.movement(Subject::Letters),
    }];
    assert_eq!(moving_title.unfit(), None);
}

/// Движение картинки не достаётся её звуку: файл его там не хранит.
#[test]
fn the_sound_of_a_moving_film_stands_still() {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let source = MediaSourceSpec::new("film", streams, seconds(20.0));
    let source = project.add_source(source).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
    let mut spec = ClipSpec::media("film", source, range, Time::ZERO, Speed::NORMAL);
    spec.motions = vec![moving(Edge::In, MovePreset::Pop)];
    let placed = project
        .insert_media(spec, MediaPlace::Track(track))
        .unwrap();
    let sound = placed.sound.unwrap().clip;
    assert_eq!(motions(&project, placed.main.clip).len(), 1);
    assert_eq!(motions(&project, sound).len(), 0);
}
