//! Под замком не копируют и не освобождают того, что растёт вместе с правкой. По времени этого не поймать: оно зависит от
//! машины. Поэтому считает настоящий распределитель программы, и только пока поток под замком сессии.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    branch::everything_of,
    desk::{Client, Desk, clips, command, mark, package, session_limits, settings, turn},
};
use document::model::fixtures::{Fixture, FixtureId};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::Arc,
};

thread_local! {
    static HANDLED: Cell<usize> = const { Cell::new(0) };
}

/// Байты, которые этот поток взял или отдал под замком.
struct Counting;

fn count(bytes: usize) {
    if is_under_lock() {
        HANDLED.set(HANDLED.get() + bytes);
    }
}

// SAFETY: вся работа отдана системному распределителю, счётчик памяти не касается.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(layout.size() + new_size);
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.realloc(block, layout, new_size) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        count(layout.size());
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn handled_in(work: impl FnOnce()) -> usize {
    let before = HANDLED.get();
    work();
    HANDLED.get() - before
}

fn disable(clips: &[String]) -> Vec<Command> {
    let input = json!({ "clips": clips, "enabled": false, "links": "ignore_links" });
    vec![command("clip.set_enabled", input)]
}

/// Сколько байт прошло через распределитель под замком за каждое дело, если правка трогает столько клипов.
fn weigh(count: usize) -> Vec<(&'static str, usize)> {
    let film = Fixture::load(FixtureId::ManyClips).into_project();
    let mut roomy = settings();
    // Чтобы большие ответы дожили до того дня, когда их забудут все сразу.
    roomy.hub.operations.answers = 1_000_000;
    roomy.session.commands_in_edit = u32::try_from(count).unwrap();
    let desk = Desk::with(film, roomy, Arc::new(NothingHere));
    let clips: Vec<String> = clips(&desk.document()).into_iter().take(count).collect();
    assert_eq!(clips.len(), count);
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    for client in [&ann, &bob] {
        client.listen(&common::EVERY_TOPIC);
    }
    bob.send("warm", vec![mark(0.1)]).unwrap();
    let mut told = Vec::new();
    let mut note = |name, work: &mut dyn FnMut()| told.push((name, handled_in(work)));

    let edit = package("all", desk.revision(), disable(&clips));
    let sent = |edit: &Edit| ann.edit(edit.clone()).unwrap();
    note("правка", &mut || {
        assert!(sent(&edit).touched.len() >= count)
    });
    note("её повтор", &mut || assert!(sent(&edit).repeated));
    note("новости о ней", &mut || {
        bob.hear();
    });
    // Правка от прежней версии спорит обо всём сразу.
    let stale = package("stale", edit.expected, disable(&clips));
    note("спор", &mut || {
        let refusal = bob.edit(stale.clone()).unwrap_err();
        assert!(!refusal.conflicts.is_empty());
    });
    note("отмена", &mut || {
        ann.undo("undo", desk.revision()).unwrap();
    });

    let begun = |client: &Client, gesture| {
        client.begin(gesture).unwrap();
        client.show(gesture, 1, disable(&clips)).unwrap();
    };
    note("проба", &mut || begun(&ann, 1));
    note("чужая правка под рукой", &mut || {
        bob.send("turn", vec![turn(&clips[0], 7.0)]).unwrap();
    });
    note("пересчитанная проба", &mut || {
        let refusal = ann.commit(1, 1, "blind").unwrap_err();
        assert_eq!(refusal.reason.as_deref(), Some(reasons::GESTURE_RECOUNTED));
    });
    note("подтверждение", &mut || {
        ann.commit(1, 1, "seen").unwrap();
    });
    note("снятый жест", &mut || {
        begun(&bob, 2);
        let gesture = GestureId(2);
        bob.ask(Request::Gesture(GestureStep::Cancel { gesture }));
    });
    let made = told_of_branches(&desk, &ann, &clips, &mut note);
    note("убранная ветка", &mut || {
        ann.drop_branch("drop", made).unwrap();
    });
    note("забытые ответы и новости", &mut || {
        let mut hub = settings().hub;
        hub.operations.answers = 1;
        hub.events.kept = 1;
        desk.host.set_limits(hub, session_limits());
        // Лишнее замечает и правка, и сторож.
        ann.send("one more", vec![mark(0.2)]).unwrap();
        desk.host.tick();
    });
    note("уход клиента", &mut || {
        desk.session.disconnect(bob.link);
        desk.session.expel(desk.window, bob.id()).unwrap();
    });
    told
}

/// То же о ветке, в которой правкой тронули все эти клипы.
fn told_of_branches(
    desk: &Desk,
    ann: &Client,
    clips: &[String],
    note: &mut impl FnMut(&'static str, &mut dyn FnMut()),
) -> VariantId {
    let mut made = None;
    note("ветка", &mut || made = Some(ann.branch("bright")));
    let made = made.unwrap();
    let turned: Vec<_> = clips.iter().map(|clip| turn(clip, 9.0)).collect();
    let mut edit = package("in the branch", desk.revision(), turned);
    edit.place = Place::root(made);
    ann.edit(edit).unwrap();
    note("сравнение", &mut || {
        let how = CompareVariants::default();
        let found = desk.session.compare_variants(desk.window, made, &how);
        assert_eq!(found.unwrap().differences.len(), clips.len());
    });
    note("принятие", &mut || {
        let work = ann.looked(everything_of(made));
        desk.session.accept_work(desk.window, &work).unwrap();
    });
    note("отмена принятого", &mut || {
        let past = desk.session.past_of(desk.window, VariantId::MAIN).unwrap();
        let work = RevertWork {
            variant: VariantId::MAIN,
            edit: past[0].revision,
            reach: Reach::ThisEdit,
            mode: EditMode::Apply,
        };
        desk.session.revert_work(desk.window, work).unwrap();
    });
    // Убирают ветку, у начала которой ещё есть куда вернуться: снимки уходят вместе с ней.
    let work = ann.looked(everything_of(made));
    desk.session.accept_work(desk.window, &work).unwrap();
    made
}

/// Правка трёх тысяч клипов держит замок так же недолго, как правка тридцати.
#[test]
fn the_weight_of_an_edit_never_goes_under_the_lock() {
    let few = weigh(30);
    let many = weigh(3000);
    // Запас на то, что растёт не с правкой: записи в деревьях и таблицах бывают и длиннее, и короче.
    let spare = 4 * 1024;
    let grown: Vec<_> = few
        .iter()
        .zip(&many)
        .filter(|((_, few), (_, many))| *many > few + spare)
        .collect();
    assert!(
        grown.is_empty(),
        "под замком растёт вместе с правкой: {grown:#?}"
    );
}
