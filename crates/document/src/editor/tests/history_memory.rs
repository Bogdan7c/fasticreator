//! Счёт памяти, которую держат история и версии.
#![allow(clippy::unwrap_used)]
use super::{
    recount::{recounted, remembered},
    *,
};
use crate::editor::{Basis, versions::Versions, weights::Weighed};
use crate::editor::{EditorCommand, apply_to};
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::knowledge::Knowledge;
use crate::model::project::{GapPolicy, LinkPolicy};

/// Правки, отмены, дописывание последней записи и вытеснение ведут один и тот же счёт, общий с версиями.
#[test]
fn bytes_are_kept_right_through_every_change_of_the_list() {
    let mut document = Fixture::load(FixtureId::MixedMedia).into_project();
    let limits = HistoryLimits {
        states: NonZeroUsize::new(6).unwrap(),
        ..HistoryLimits::default()
    };
    let mut memory = Memory::default();
    let mut history = History::new(&document, limits, &mut memory);
    assert_eq!(memory.bytes(), recounted(&[remembered(&history)]));
    let mut revision = DocumentRevision::INITIAL;
    let mut versions = Versions::new(&document, revision);
    versions.keep();
    let start = Weighed::of(document.clone());
    versions.weights_mut().unwrap().weigh(&mut memory, &start);
    let count = |history: &History, versions: &Versions| {
        recounted(&[remembered(history), versions.remembered()])
    };
    for turn in 0..40_usize {
        let clips: Vec<_> = document
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .collect();
        let clip = clips[turn % clips.len()].clone();
        let command = if turn % 9 == 8 && clips.len() > 1 {
            EditorCommand::DeleteClips {
                clips: vec![clip.id()],
                gap: GapPolicy::Keep,
                links: LinkPolicy::IgnoreLinks,
            }
        } else {
            let mut style = clip.style().clone();
            style.opacity = turn as f32;
            EditorCommand::SetClipStyle {
                clip: clip.id(),
                style,
            }
        };
        let before = document.clone();
        apply_to(
            &mut document,
            Place::MAIN,
            command,
            Basis::AsShown(&Knowledge::default()),
        )
        .unwrap();
        let before_revision = revision;
        revision = revision.advanced();
        // Каждый третий раз правит другой: его отменённое чужая правка не стирает, а своё лежит в середине списка.
        let author = Author::new(u64::from(turn % 3 == 2));
        let edit = Edit {
            signature: Signature::of(author),
            change: DocumentChange::ProjectMatchedToClip,
            place: Place::MAIN,
            before,
            after: document.clone(),
            before_revision,
            revision,
        };
        let snapshots = [edit.before.clone(), edit.after.clone()];
        let version = Version::new(revision, edit.signature.clone(), snapshots);
        versions.push(version, &mut memory);
        match turn % 5 {
            0..=2 => history.record(edit, &mut memory),
            // После отмены дописывать нечего: правка встаёт новой записью.
            3 => history.amend(edit, &mut memory),
            _ => history.extend(edit, &mut memory),
        }
        let told = format!("правка {turn}");
        assert_eq!(memory.bytes(), count(&history, &versions), "{told}");
        history.make_room(&mut memory);
        while versions.count() > 4 {
            assert!(versions.forget_oldest(&mut memory).is_some());
        }
        assert_eq!(memory.bytes(), count(&history, &versions), "{told}");
        let own = history.entries.iter();
        let own = own.filter(|entry| entry.signature.author == author);
        assert!(own.count() < 6, "{told}");
        if turn % 7 == 6 {
            for _ in 0..2 {
                let step = history.next(author, Direction::Back).unwrap();
                let [_, to] = step.ends();
                let (was, to) = (document.clone(), to.clone());
                document = to.clone();
                revision = revision.advanced();
                history.turn(&step, [was, to], (revision, None), &mut memory);
                assert_eq!(memory.bytes(), count(&history, &versions), "{told}");
            }
        }
    }
    assert_eq!(history.states(), 11, "по пять шагов у каждого");
    while versions.forget_oldest(&mut memory).is_some() {}
    let rest = Weighed::of(versions.weights().unwrap().first().clone());
    versions.stop_keeping(&mut memory, &rest);
    assert_eq!(memory.bytes(), recounted(&[remembered(&history)]));
}
