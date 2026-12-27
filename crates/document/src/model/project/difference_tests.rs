use super::*;
use crate::model::{
    clip_style::StyleEdit,
    keyframe::StyleParameter,
    knowledge::Knowledge,
    project::{ClipSpec, GapPolicy, LinkPolicy, TrackKind},
    time::{Time, TimeRange},
};

/// Полторы тысячи титров подряд на одной дорожке.
const CLIPS: i64 = 1500;

fn span(from: i64) -> TimeRange {
    let at = |second: i64| Time::from_ticks(second * 35_280_000);
    TimeRange::new(at(from), at(from + 1)).unwrap()
}

/// Правка одного клипа сверяет один клип, сколько бы их ни стояло рядом. Соседи по дорожке в списки не попадают, даже
/// когда они сдвинулись по номеру места.
#[test]
fn only_what_changed_is_compared() {
    let nothing = Knowledge::default();
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "");
    let clips: Vec<ClipId> = (0..CLIPS)
        .map(|at| {
            let spec = ClipSpec::text("Title", "Anna", span(at * 2));
            project.add_clip(track, spec).unwrap()
        })
        .collect();
    let before = project.clone();
    let compared = |after: &Project| {
        let sides = [
            Apart::between(&before, after),
            Apart::between(after, &before),
        ];
        sides.map(|side| side.clips.into_keys().collect::<Vec<_>>())
    };
    assert_eq!(compared(&project), [vec![], vec![]]);

    let turned = clips[clips.len() / 2];
    let edits = [StyleEdit::Number(StyleParameter::Rotation, 5.0)];
    project.edit_clip_style(turned, &edits, &nothing).unwrap();
    assert_eq!(compared(&project), [vec![turned], vec![turned]]);

    let gone = [clips[1], clips[7]];
    let links = LinkPolicy::PreserveLinks;
    let removed = project.delete_clips(&gone, GapPolicy::Keep, links, &nothing);
    assert_eq!(removed.unwrap().len(), gone.len());
    let new = ClipSpec::text("Title", "Boris", span(CLIPS * 2));
    let new = project.add_clip(track, new).unwrap();
    let was = vec![gone[0], gone[1], turned];
    assert_eq!(compared(&project), [was, vec![turned, new]]);
}
