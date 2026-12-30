//! Захваченное: чьё оно, сколько живёт и чего рекордер не возьмёт.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{CARD_LOST, FAILED, Stand, quiet, stand};
use recorder::{
    CaptureLayout, CaptureNote, CapturePoint, CaptureRefused, Captured, FragmentId, PieceKind,
    Pinned, Sensitivity, TriggerKind,
};
use std::{
    collections::BTreeSet,
    sync::mpsc::{self, Receiver},
    time::Duration,
};
use trace::{Label, Window};

fn piece(stand: &Stand, point: CapturePoint, bytes: usize) -> Captured {
    Captured {
        title: String::new(),
        note: CaptureNote {
            point,
            clip: Vec::new(),
            frame: None,
            at_seconds: None,
            drawn_for: None,
            taken: stand.journal.now(),
            layout: CaptureLayout::Numbers {
                words: bytes as u64 / 4,
                meaning: String::new(),
            },
            reduced: Vec::new(),
        },
        content: vec![0; bytes].into(),
    }
}

/// Рекордер, у которого места на мегабайт захваченного, а звук захватывать нельзя, и записки о закреплённом.
fn tight() -> (Stand, Receiver<Pinned>) {
    let mut settings = quiet();
    settings.captures.memory_bytes = 1 << 20;
    settings.captures.contents.remove(&Sensitivity::Sound);
    let stand = stand(settings);
    let (told, pinned) = mpsc::channel();
    stand.flight.tell_pinned(move |pinned, _| {
        let _ = told.send(pinned);
    });
    (stand, pinned)
}

fn trouble(stand: &Stand, label: &'static Label) -> FragmentId {
    stand.writer().event(label).send();
    stand.flight.collect_now();
    stand.flight.status().fragments.last().unwrap().id
}

fn keep(stand: &Stand, bytes: usize, of: &[FragmentId]) -> Result<(), CaptureRefused> {
    let own = piece(stand, CapturePoint::Frame, bytes);
    let of = of.iter().copied().collect();
    stand.flight.keep_captured(own, &of)
}

fn held(stand: &Stand) -> u64 {
    stand.flight.status().memory.captured_bytes
}

#[test]
fn whoever_takes_pictures_hears_about_every_pinned_moment() {
    let (stand, told) = tight();
    let first = trouble(&stand, &FAILED);
    let asked = Window {
        before: Duration::from_secs(1),
        after: Duration::ZERO,
    };
    let second = stand.flight.pin(asked).unwrap();
    // Такая же беда следом — та же самая: о ней второй раз не говорят.
    stand.writer().event(&FAILED).send();
    stand.flight.collect_now();
    let told: Vec<_> = told.try_iter().collect();
    let told: Vec<_> = told
        .iter()
        .map(|pinned| (pinned.fragment, pinned.fired.kind))
        .collect();
    assert_eq!(
        told,
        [(first, TriggerKind::Error), (second, TriggerKind::Manual)]
    );
}

#[test]
fn a_capture_lives_as_long_as_the_last_of_its_moments() {
    let (stand, _) = tight();
    let (first, second) = (trouble(&stand, &FAILED), trouble(&stand, &CARD_LOST));
    keep(&stand, 1000, &[first, second]).unwrap();
    keep(&stand, 10, &[second]).unwrap();
    assert_eq!(held(&stand), 1010, "общий кусок посчитан один раз");
    assert_eq!(stand.flight.captured(first).len(), 1);
    assert_eq!(stand.flight.captured(second).len(), 2);
    stand.flight.release(second);
    assert_eq!(held(&stand), 1000);
    assert_eq!(stand.flight.captured(second).len(), 0);
    stand.flight.release(first);
    assert_eq!(held(&stand), 0);
}

#[test]
fn what_is_not_allowed_does_not_fit_or_came_too_late_is_refused() {
    let (stand, _) = tight();
    let own = trouble(&stand, &FAILED);
    let fragments = BTreeSet::from([own]);
    let sound = piece(&stand, CapturePoint::Sound, 4);
    assert_eq!(
        stand.flight.keep_captured(sound, &fragments),
        Err(CaptureRefused::NotAllowed)
    );
    keep(&stand, 700 << 10, &[own]).unwrap();
    // Взятое ради происшествия места не уступает: отказано новому.
    assert_eq!(keep(&stand, 700 << 10, &[own]), Err(CaptureRefused::NoRoom));
    assert_eq!(held(&stand), 700 << 10);
    stand.flight.release(own);
    assert_eq!(keep(&stand, 4, &[own]), Err(CaptureRefused::IncidentGone));
    assert_eq!(held(&stand), 0);
}

/// Захват наготове — это глубокая запись, и индикатор обязан её назвать.
#[test]
fn being_ready_to_capture_counts_as_deep() {
    let (stand, _) = tight();
    assert!(!stand.flight.status().is_deep);
    let mut settings = quiet();
    settings.captures.enabled = true;
    stand.flight.apply(settings);
    assert!(stand.flight.status().is_deep);
}

#[test]
fn every_point_says_what_a_stranger_learns_from_it() {
    for point in CapturePoint::ALL {
        let sensitivity = point.sensitivity();
        assert!(!sensitivity.is_empty(), "{point:?}");
        assert!(
            !sensitivity.contains(&Sensitivity::Technical),
            "{point:?}: само такое в пакет не уходит"
        );
    }
    assert_eq!(CapturePoint::Matter.piece(), PieceKind::Buffer);
}
