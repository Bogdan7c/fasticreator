//! Локальный путь окна: типизированная команда идёт в сессию прямо, без JSON, и не копирует проект целиком. По времени этого не
//! поймать, поэтому считает настоящий распределитель программы — всё, что этот поток взял за одну правку окна и за чтение того,
//! что после неё показать.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::desk::{Desk, film};
use document::{
    editor::EditorCommand,
    model::{
        fixtures::{Fixture, FixtureId},
        ids::ClipId,
        project::{LinkPolicy, Place, Project},
    },
};
use kernel::*;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static TAKEN: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

fn count(bytes: usize) {
    TAKEN.set(TAKEN.get() + bytes);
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
        count(new_size);
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.realloc(block, layout, new_size) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn taken_in(work: impl FnOnce()) -> usize {
    let before = TAKEN.get();
    work();
    TAKEN.get() - before
}

/// Команду и документ нельзя превратить в JSON вовсе: у них нет `Serialize`, и появись он — эта функция перестанет собираться
/// из-за двух подходящих реализаций. Значит, окно не может отдавать их ядру текстом.
const _: fn() = || {
    trait AmbiguousIfPrintable<Mark> {
        fn probe() {}
    }
    impl<T: ?Sized> AmbiguousIfPrintable<()> for T {}
    struct Printable;
    impl<T: ?Sized + serde::Serialize> AmbiguousIfPrintable<Printable> for T {}
    let _ = <EditorCommand as AmbiguousIfPrintable<_>>::probe;
    let _ = <Project as AmbiguousIfPrintable<_>>::probe;
};

fn first_clip(project: &Project) -> ClipId {
    let clip = project
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .next();
    clip.unwrap().id()
}

fn switch(clip: ClipId, enabled: bool) -> EditorCommand {
    EditorCommand::SetClipsEnabled {
        clips: vec![clip],
        enabled,
        links: LinkPolicy::IgnoreLinks,
    }
}

/// Сколько памяти берёт одна правка окна и то, что окно после неё читает. Первые правки не в счёт: они заводят списки, которые
/// дальше только растут.
fn weigh_window_edit(project: Project) -> usize {
    let clip = first_clip(&project);
    let desk = Desk::with(
        project,
        common::desk::settings(),
        std::sync::Arc::new(NothingHere),
    );
    let edit = |enabled: bool| {
        let done = desk
            .session
            .apply(desk.window, Place::MAIN, switch(clip, enabled));
        done.unwrap();
        desk.session.view(desk.window).unwrap()
    };
    for step in 0..4 {
        edit(step % 2 == 1);
    }
    let mut most = 0;
    for step in 0..4 {
        most = most.max(taken_in(|| {
            edit(step % 2 == 1);
        }));
    }
    most
}

fn clips_in(project: &Project) -> usize {
    project
        .tracks()
        .iter()
        .map(|track| track.clips().len())
        .sum()
}

/// Правка переписывает тронутое и списки указателей над ним: по восемь байт на соседа по дорожке. Отдаётся вдвое больше, а копия
/// самих клипов или источников (сотни байт на каждый) в эту меру не влезает.
const POINTER_BYTES: usize = 16;
/// Разброс, не зависящий от размера проекта.
const SLACK: usize = 4096;

/// Правка окна в проекте на тысячи клипов или источников берёт почти столько же, сколько в маленьком: копируется тронутое и
/// списки указателей над ним, а не проект.
#[test]
fn a_window_edit_does_not_copy_the_project() {
    let small = weigh_window_edit(film());
    for id in [FixtureId::ManyClips, FixtureId::BigLibrary] {
        let project = Fixture::load(id).into_project();
        let (clips, sources) = (clips_in(&project), project.media_sources().len());
        assert!(clips > 2000 || sources > 2000, "{id:?} не большой");
        let large = weigh_window_edit(project);
        assert!(
            large <= small + POINTER_BYTES * clips + SLACK,
            "{id:?}: {clips} клипов, {sources} источников; правка берёт {large} байт против {small} в маленьком"
        );
    }
}
