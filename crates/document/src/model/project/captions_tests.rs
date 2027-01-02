use super::*;
use crate::model::{
    motion::{Cycle, CycleKind, Subject},
    project::TrackState,
    settings::ProjectSettings,
    text::{TextColor, TextInk, TextLayer},
    time::Time,
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

fn caption(text: &str, start: f64) -> Caption {
    Caption {
        text: text.to_owned(),
        timeline: range(start, start + 1.0),
        words: WordTimes::default(),
    }
}

fn plain() -> CaptionDress {
    CaptionDress {
        text: TextPresentation::subtitle(SubtitleOrigin::Automatic),
        place: ClipStyle::default(),
        motions: Default::default(),
    }
}

/// Монтаж с субтитром, набранным руками, и двумя сделанными из речи.
fn captioned() -> Project {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let manual = ClipSpec::subtitle("Subtitle", "руками", range(0.0, 1.0));
    project.add_clip(track, manual).unwrap();
    let captions = vec![caption("раз", 0.0), caption("два", 1.0)];
    project
        .place_captions(captions, &plain(), &Knowledge::default())
        .unwrap();
    project
}

fn texts(project: &Project) -> Vec<&str> {
    project.visible_subtitles().map(|(_, text)| text).collect()
}

const PAINT: TextEdit = TextEdit::Ink {
    ink: TextInk::Fill,
    color: TextColor::BLACK,
};

#[test]
fn captions_get_their_own_track_above_and_replace_only_themselves() {
    let mut project = captioned();
    assert_eq!(project.tracks().len(), 2, "место ручного субтитра занято");
    assert_eq!(project.tracks()[0].clips().len(), 2);
    let home = project.tracks()[0].id();
    let again = vec![caption("три", 0.5)];
    let outcome = project
        .place_captions(again, &plain(), &Knowledge::default())
        .unwrap();
    assert_eq!(outcome, EditOutcome::Changed);
    assert_eq!(texts(&project), ["три", "руками"]);
    assert_eq!(project.tracks()[0].id(), home, "дорожка прежняя");

    project
        .place_captions(Vec::new(), &plain(), &Knowledge::default())
        .unwrap();
    assert_eq!(texts(&project), ["руками"]);
    let nothing = project
        .place_captions(Vec::new(), &plain(), &Knowledge::default())
        .unwrap();
    assert_eq!(nothing, EditOutcome::Unchanged);
}

#[test]
fn the_look_of_old_captions_passes_to_the_new_ones() {
    let mut project = captioned();
    let place = ClipStyle {
        opacity: 0.5,
        ..ClipStyle::default()
    };
    let sample = project.captions().next().unwrap().id();
    let edits = [
        CaptionEdit::Text(PAINT),
        CaptionEdit::Text(TextEdit::Switch {
            layer: TextLayer::Plate,
            on: true,
        }),
        CaptionEdit::Style(place.edits_since(project.clip(sample).unwrap().style())),
    ];
    assert_eq!(
        project.edit_captions(&edits, &Knowledge::default()),
        Ok(EditOutcome::Changed)
    );
    assert_eq!(
        project.edit_captions(&edits, &Knowledge::default()),
        Ok(EditOutcome::Unchanged)
    );
    let dress = project.caption_dress().unwrap();
    project
        .place_captions(
            vec![caption("три", 0.0), caption("ещё", 2.0)],
            &dress,
            &Knowledge::default(),
        )
        .unwrap();
    for clip in project.captions() {
        let look = &clip.text_presentation().unwrap().style().look;
        assert_eq!(look.color, TextColor::BLACK);
        assert!(look.is_on(TextLayer::Plate));
        assert_eq!(*clip.style(), place);
    }
    // Набранный руками субтитр общий вид не перенимает.
    let manual = project.tracks()[1].clips()[0].text_presentation().unwrap();
    assert_eq!(manual.style().look.color, TextColor::WHITE);
}

/// Субтитр, который подвинули отдельно, остаётся на своём месте, когда всем меняют прозрачность.
#[test]
fn a_common_edit_brings_only_what_was_changed() {
    let mut project = captioned();
    let ids: Vec<_> = project.captions().map(Clip::id).collect();
    let aside = ClipStyle {
        pos_y: -300.0,
        ..project.clip(ids[1]).unwrap().style().clone()
    };
    project
        .set_clip_style(ids[1], aside, &Knowledge::default())
        .unwrap();
    // С какого бы субтитра ни начали: место подвинутого не достаётся и остальным.
    for (sample, opacity) in [(ids[0], 50.0), (ids[1], 25.0)] {
        let before = project.clip(sample).unwrap().style();
        let style = ClipStyle {
            opacity,
            ..before.clone()
        };
        let edit = CaptionEdit::Style(style.edits_since(before));
        assert_eq!(
            project.edit_captions(&[edit], &Knowledge::default()),
            Ok(EditOutcome::Changed)
        );
        let places = project.captions().map(|clip| clip.style());
        let places: Vec<_> = places.map(|style| (style.pos_y, style.opacity)).collect();
        assert_eq!(places, [(0.0, opacity), (-300.0, opacity)]);
    }
}

#[test]
fn words_and_locked_tracks_are_not_touched_by_a_common_edit() {
    let mut project = captioned();
    let write = CaptionEdit::Text(TextEdit::Write("всем одно".into()));
    assert_eq!(
        project.edit_captions(&[write], &Knowledge::default()),
        Ok(EditOutcome::Unchanged)
    );
    let track = project.tracks()[0].id();
    project
        .set_track_state(track, TrackState::Lock(true))
        .unwrap();
    let paint = [CaptionEdit::Text(PAINT)];
    assert_eq!(
        project.edit_captions(&paint, &Knowledge::default()),
        Ok(EditOutcome::Unchanged)
    );
    let replaced =
        project.place_captions(vec![caption("три", 0.0)], &plain(), &Knowledge::default());
    assert_eq!(replaced, Err(ClipOpError::TrackLocked));
}

/// Единственный субтитр равняться не с кем, но движение на него поставили, и правка об этом говорит: иначе её сочли бы пустой и бросили.
#[test]
fn a_lonely_caption_takes_an_animation() {
    let mut project = captioned();
    let (one, knowledge) = (vec![caption("раз", 0.0)], Knowledge::default());
    project.place_captions(one, &plain(), &knowledge).unwrap();
    let sample = project.captions().next().unwrap().id();
    let pulse = MotionKind::Cycle(Cycle::new(CycleKind::Pulse, Subject::Letters));
    let edit = [CaptionEdit::Motion {
        sample,
        edit: MotionEdit::Add(pulse),
    }];
    let changed = project.edit_captions(&edit, &knowledge);
    assert_eq!(changed, Ok(EditOutcome::Changed));
    assert_eq!(project.clip(sample).unwrap().motions().as_slice().len(), 1);
}

#[test]
fn a_hidden_or_disabled_subtitle_is_not_seen_by_the_viewer() {
    let mut project = captioned();
    let track = project.tracks()[0].id();
    project
        .set_track_state(track, TrackState::Visibility(false))
        .unwrap();
    assert_eq!(texts(&project), ["руками"]);
}
