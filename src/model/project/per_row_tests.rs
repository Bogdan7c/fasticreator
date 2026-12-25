use super::*;
use crate::model::{
    outside::OutsideValue,
    project::ClipSpec,
    text::{Overflow, TextEdit, TextParameter},
    time::{TICKS_PER_SECOND, TimeRange},
};

fn seconds(seconds: i64) -> Time {
    Time::from_ticks(seconds * TICKS_PER_SECOND)
}

/// Графика с одним титром, который ужимается, и её клип на таймлайне.
fn stage() -> (Project, ClipId, Id) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, seconds(3)).unwrap();
    let title = project
        .connect_clip(ClipSpec::text("Title", "Kyiv", range))
        .unwrap()
        .main
        .clip;
    for edit in [
        TextEdit::Overflow(Overflow::Shrink),
        TextEdit::Values(vec![(TextParameter::Longest, 20.0)]),
    ] {
        project.edit_clip_text(title, edit).unwrap();
    }
    let folded = project.fold_into_compound(&[title], LinkPolicy::IgnoreLinks);
    let folded = folded.unwrap().clips[0];
    project.tie_together();
    let clip = project.clip(folded).unwrap();
    let knob = clip.outside().unwrap().face()[0].id;
    (project, folded, knob)
}

fn row(knob: Id, words: &str) -> Vec<(Id, OutsideValue)> {
    vec![(knob, OutsideValue::Words(words.to_owned()))]
}

fn shown(project: &Project, clip: ClipId, knob: Id) -> String {
    let clip = project.clip(clip).unwrap();
    clip.outside().unwrap().words_of(knob).unwrap().to_owned()
}

#[test]
fn every_row_is_its_own_clip_one_after_another() {
    let (mut project, clip, knob) = stage();
    let names = ["Odesa", "Lviv", "Dnipro"];
    let rows = names.map(|name| row(knob, name)).to_vec();
    let placed = project
        .place_rows(clip, rows, LinkPolicy::IgnoreLinks)
        .unwrap();
    assert_eq!(placed[0], clip, "первая строка — сама графика");
    project.tie_together();
    let words = placed.iter().map(|clip| shown(&project, *clip, knob));
    assert_eq!(words.collect::<Vec<_>>(), names);
    let ends: Vec<_> = placed
        .iter()
        .map(|clip| project.clip(*clip).unwrap())
        .collect();
    for pair in ends.windows(2) {
        assert_eq!(pair[0].end(), pair[1].start());
    }
    // Все показывают одну графику: правка внутри меняет их вместе.
    assert!(ends.iter().all(|one| one.compound() == ends[0].compound()));
}

#[test]
fn a_filled_project_leaves_the_original_alone() {
    let (project, clip, knob) = stage();
    let filled = FilledRow {
        clip,
        values: row(knob, "Odesa"),
    };
    let other = project.with_row(&filled).unwrap();
    assert_eq!(shown(&other, clip, knob), "Odesa");
    assert_eq!(shown(&project, clip, knob), "Kyiv");
}

#[test]
fn long_words_tell_how_much_they_shrink() {
    let (project, clip, knob) = stage();
    let clip = project.clip(clip).unwrap();
    assert_eq!(project.squeeze_in(clip, knob, "Kyiv"), 1.0);
    let long = project.squeeze_in(clip, knob, "Bila Tserkva and around");
    assert!(long < 0.9, "{long}");
}
