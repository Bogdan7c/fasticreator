//! Кому нужны файлы рядом с проектом: ни одна уборка не трогает того, на что ссылаются.
#![allow(clippy::unwrap_used)]
use super::{
    KeptShelf, MontagePhysics, Needing, PaperPhysics, Shared,
    tests::{Stage, range},
};
use crate::{
    model::{
        ids::ClipId,
        knowledge::Knowledge,
        physics::{PhysicsKnob as Knob, PhysicsRole},
        project::{ClipSpec, Place, Project},
    },
    test_support::TempDir,
};
use std::{collections::HashSet, fs, path::PathBuf};

const NEVER: &dyn Fn() -> bool = &|| false;

/// Проекты и папка рядом с ними.
struct Yard {
    folder: TempDir,
    stage: Stage,
    load: ClipId,
}

impl Yard {
    fn new(name: &str) -> Self {
        let mut stage = Stage::new();
        let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
        Self {
            folder: TempDir::new(name),
            stage,
            load,
        }
    }

    fn shelf(&self) -> KeptShelf {
        KeptShelf::beside(Some(self.folder.path().join("Film Physics")))
    }

    /// Тот же проект, но падает иначе.
    fn bouncing(&mut self, bounce: f32) -> Project {
        self.stage.set(self.load, Knob::Bounce, bounce.into());
        self.stage.project.clone()
    }

    fn keep(&self, project: &Project) -> PathBuf {
        let shelf = self.shelf();
        let physics = PaperPhysics::of(project, &Knowledge::default()).unwrap();
        shelf.make_room().unwrap();
        let path = physics.place_on(&shelf).unwrap();
        physics.write(&path).unwrap();
        path
    }

    fn unneeded(&self, documents: &[&Project]) -> Vec<PathBuf> {
        let documents = documents.iter().copied().cloned().map(Held);
        self.shelf()
            .unneeded(documents, &HashSet::new(), NEVER)
            .unwrap()
            .unwrap()
    }
}

struct Held(Project);

impl AsRef<Project> for Held {
    fn as_ref(&self) -> &Project {
        &self.0
    }
}

/// Убирают только то, чего не ждёт никто: ни записанный проект, ни другая ветка, ни прошлое, к которому можно вернуться.
#[test]
fn a_file_is_needed_while_anyone_refers_to_it() {
    let mut yard = Yard::new("needs");
    let [first, second, third] = [10.0, 40.0, 70.0].map(|bounce| yard.bouncing(bounce));
    let files = [&first, &second].map(|own| yard.keep(own));
    fs::write(
        yard.shelf().beside_project.unwrap().join("notes.txt"),
        "mine",
    )
    .unwrap();
    assert_eq!(yard.unneeded(&[&second]), [files[0].clone()]);
    assert_eq!(yard.unneeded(&[&second, &first]), Vec::<PathBuf>::new());
    // У третьего падения своего файла нет: вдруг оно играет из прежнего. Пока это не ясно, лежат оба.
    assert_eq!(yard.unneeded(&[&third]), Vec::<PathBuf>::new());
    yard.keep(&third);
    assert_eq!(yard.unneeded(&[&third]).len(), 2);
    // Предметов больше нет вовсе.
    let empty = Project::new(Default::default());
    assert_eq!(yard.unneeded(&[&empty]).len(), 3);
    assert_eq!(
        yard.shelf()
            .unneeded([Held(empty)], &HashSet::new(), &|| true)
            .unwrap(),
        None
    );
}

/// Правка, до которой падению дела нет, отпечатка не меняет, а чего не прочесть, того не судят.
#[test]
fn what_is_not_understood_stays() {
    let mut yard = Yard::new("needs-unclear");
    let film = yard.bouncing(10.0);
    let own = yard.keep(&film);
    let before = MontagePhysics::of_document(&film).unwrap();
    // Соседний титр ни с кем не встречается.
    let title = ClipSpec::text("o", "o", range(0.0, 1.0));
    yard.stage.put(title, [0.0, 0.0]);
    let after = MontagePhysics::of_document(&yard.stage.project).unwrap();
    assert_eq!(after.document_print(), before.document_print());

    fs::write(&own, "spoiled").unwrap();
    let empty = Project::new(Default::default());
    assert_eq!(yard.unneeded(&[&empty]), Vec::<PathBuf>::new());
    // Но испорченный файл под этим именем монтажу мешает, и о нём знают.
    assert_eq!(yard.shelf().spoiled_for(&before).unwrap(), [own]);
    assert!(MontagePhysics::of_document(&empty).is_none());
}

/// Посчитанное прежним решателем берегут, пока другого файла у падения нет. Посчитали нынешним — оно лишнее.
#[test]
fn a_fall_of_a_former_solver_stays_until_it_is_counted_anew() {
    let mut yard = Yard::new("needs-solver");
    let film = yard.bouncing(10.0);
    let path = yard.keep(&film);
    let first = &path.file_stem().unwrap().to_str().unwrap()[..16];
    let former = path.with_file_name(format!("{first}-00000000000000aa.physics"));
    fs::rename(&path, &former).unwrap();
    super::kept::solved_by(&former, u64::from(physics::SOLVER) + 1);
    assert_eq!(yard.unneeded(&[&film]), Vec::<PathBuf>::new());
    yard.keep(&film);
    assert_eq!(yard.unneeded(&[&film]), [former]);
}

/// «Remove from project» берёт своё и ничьё, соседнее не трогает, а об общем спрашивает.
#[test]
fn removing_tells_own_files_from_shared_ones() {
    let mut yard = Yard::new("needs-remove");
    let [old, here, branch] = [10.0, 40.0, 70.0].map(|bounce| yard.bouncing(bounce));
    let [old_file, own, its] = [&old, &here, &branch].map(|project| yard.keep(project));
    let montage = MontagePhysics::of_document(&here).unwrap();
    let shelf = yard.shelf();
    let sorted = shelf
        .sorted_for((&montage, &here), [&branch], Vec::new())
        .unwrap();
    let mut free = vec![old_file.clone(), own.clone()];
    free.sort();
    assert_eq!((sorted.free, sorted.shared), (free, vec![]));
    assert!(its.is_file());
    // Та же самая физика у другой ветки: об этом надо спросить.
    let sorted = shelf
        .sorted_for((&montage, &here), [&branch, &here], Vec::new())
        .unwrap();
    let by = |document| Needing {
        document: Some(document),
        place: Place::MAIN,
    };
    let shared = |file: &PathBuf, document| {
        let file = file.clone();
        [Shared {
            file,
            by: vec![by(document)],
        }]
    };
    assert_eq!(sorted.shared, shared(&own, 1));
    // Испорченный файл под этим же именем: у соседа со своим целым его не спросят, а у того, кто играет то же самое, — спросят.
    fs::write(&own, "spoiled").unwrap();
    let spoiled = || shelf.spoiled_for(&montage).unwrap();
    assert_eq!(spoiled(), std::slice::from_ref(&own));
    let sorted = shelf.sorted_for((&montage, &here), [&branch], spoiled());
    assert!(sorted.unwrap().free.contains(&own));
    let sorted = shelf.sorted_for((&montage, &here), [&branch, &here], spoiled());
    let sorted = sorted.unwrap();
    assert_eq!(sorted.shared.last(), shared(&own, 1).last());
    // Своего файла уже нет, а соседний от этого нашим не стал: удалять его никто не просил.
    fs::remove_file(own).unwrap();
    let sorted = shelf
        .sorted_for((&montage, &here), [&branch], Vec::new())
        .unwrap();
    assert_eq!((sorted.free, sorted.shared), (vec![old_file], vec![]));
    assert!(its.is_file());
}
