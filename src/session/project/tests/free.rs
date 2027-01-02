//! Писарь освобождается мгновением позже, чем расскажет о деле. Разбуженный рассказом застал бы его занятым и заснул снова — уже навсегда.
use super::*;
use crate::saving::{Autosaving, SafetyCopies, SaveReason};
use std::sync::mpsc::channel;

#[test]
fn the_one_who_found_the_scribe_busy_is_told_when_it_is_free() {
    let desk = Desk::of_service();
    let path = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": path })).unwrap();
    let (news, told) = channel();
    let (go, may_go) = channel::<()>();
    let tell = move |what: Told| {
        let is_end = matches!(what, Told::Ended(_));
        // Проверка могла кончиться и раньше.
        let _ = news.send(what);
        if is_end {
            let _ = may_go.recv();
        }
    };
    let writer = Box::new(AtomicProjectWriter::new());
    let scribe = Scribe::start(desk.host.clone(), desk.home.clone(), writer, tell).unwrap();
    // Сам он здесь ничего не начинает.
    let autosaving = desk.home.autosaving();
    scribe.save_itself(Autosaving {
        is_on: false,
        ..autosaving
    });
    scribe.keep_copies(SafetyCopies::OFF);
    for (at, is_asked) in [(3.0, true), (4.0, false)] {
        desk.mark(at);
        let scope = AutosaveScope::Everything;
        let saving = desk.home.begin_autosave(&desk.host, scope).unwrap();
        scribe.write(saving, SaveReason::User);
        let ended = told.recv_timeout(PATIENCE).unwrap();
        assert!(matches!(ended, Told::Ended(_)), "{ended:?}");
        if is_asked {
            assert!(scribe.is_busy(), "рассказал раньше, чем освободился");
        }
        go.send(()).unwrap();
        if is_asked {
            let next = told.recv_timeout(PATIENCE);
            let next = next.expect("застали занятым, а что свободен, не сказал");
            assert!(matches!(next, Told::IsFree), "{next:?}");
        }
        // Свободен ли он, здесь уже не спросить: спросивший, если застанет его занятым, снова ждал бы ответа. Молчит — значит, и тех, кто не спрашивал, не будит.
        let extra = told.recv_timeout(Duration::from_millis(300));
        assert!(extra.is_err(), "никто не спрашивал: {extra:?}");
    }
    assert!(!scribe.is_busy());
}
