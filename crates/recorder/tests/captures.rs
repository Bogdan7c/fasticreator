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
    sync::{
        Arc, Weak,
        mpsc::{self, Receiver, Sender},
    },
    thread,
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

/// Чужое, которое, уходя, обращается к рекордеру и ждёт его замка.
struct Guest {
    stand: Weak<Stand>,
    gone: Sender<()>,
}

impl Drop for Guest {
    fn drop(&mut self) {
        if let Some(stand) = self.stand.upgrade() {
            stand.flight.release(FragmentId(u64::MAX));
        }
        let _ = self.gone.send(());
    }
}

/// Отпускает ли рекордер чужое без своего замка. Дело — в стороне: вставший поток проверку не держит.
#[track_caller]
fn check_guest_leaves(
    stand: &Arc<Stand>,
    gone: &Receiver<()>,
    act: impl FnOnce(&Stand) + Send + 'static,
) {
    let own = stand.clone();
    let acting = thread::spawn(move || act(&own));
    let left = gone.recv_timeout(Duration::from_secs(10));
    assert_eq!(left, Ok(()), "чужое отпустили под замком рекордера");
    acting.join().unwrap();
}

/// Взятое слушателем может оказаться последней ссылкой на что угодно, и рекордер отпускает его, когда его самого уже можно спросить, —
/// какой бы дорогой фрагмент ни закрепили.
#[test]
fn what_the_listener_took_is_released_when_the_recorder_can_be_asked() {
    let stand = Arc::new(stand(quiet()));
    let (gone, is_gone) = mpsc::channel();
    let guest = |stand: &Weak<Stand>, gone: &Sender<()>| Guest {
        stand: stand.clone(),
        gone: gone.clone(),
    };
    let own = Arc::downgrade(&stand);
    let its = (own.clone(), gone.clone());
    let taking = move |_, _: &dyn Fn(FragmentId) -> bool| guest(&its.0, &its.1);
    stand.flight.tell_pinned(taking);
    let last_second = Window {
        before: Duration::from_secs(1),
        after: Duration::ZERO,
    };
    check_guest_leaves(&stand, &is_gone, move |stand| {
        stand.flight.pin(last_second).unwrap();
    });
    check_guest_leaves(&stand, &is_gone, |stand| {
        stand.writer().event(&FAILED).send();
        stand.flight.collect_now();
    });
    check_guest_leaves(&stand, &is_gone, |stand| {
        stand.writer().event(&CARD_LOST).send();
        stand.flight.flush(Duration::ZERO);
    });
    // Своё есть и у самого слушателя: его отпускают, когда приходит другой.
    let kept = guest(&own, &gone);
    stand.flight.tell_pinned(move |_, _| {
        let _ = &kept;
    });
    check_guest_leaves(&stand, &is_gone, |stand| {
        stand.flight.tell_pinned(|_, _| ());
    });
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
