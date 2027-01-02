//! Физика монтажа, какой её знает диск. Ни видеокарты, ни самого расчёта здесь нет: по монтажу видно отпечаток падения и чьи файлы лежат рядом.
use super::{
    head::Key,
    listed::worlds_of,
    shelf::{clips_of, key_of},
};
use crate::{
    model::{ids::MediaId, knowledge::Knowledge, media::MediaSource, project::Project},
    plan::{PlaybackPlan, SnapshotError, World},
};
use std::collections::BTreeSet;

/// Физика открытого монтажа.
pub struct MontagePhysics {
    world: World,
    key: Key,
}

/// Отпечаток падения по одному документу, без ответов служб. Ответы приходят и уходят, а нужен ли файл проекту, решают по документу.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentPrint(pub(super) Key);

impl MontagePhysics {
    /// `None` — здесь никто не падает.
    pub fn of(project: &Project, knowledge: &Knowledge) -> Option<Self> {
        let world = PlaybackPlan::world_of(project, knowledge)?;
        Some(Self {
            key: key_of(&world),
            world,
        })
    }

    /// Физика всего, из чего складывают открытый монтаж: его собственная и вложенных монтажей, как угодно глубоко.
    pub fn everywhere(
        project: &Project,
        knowledge: &Knowledge,
    ) -> Result<Vec<Self>, SnapshotError> {
        let worlds = worlds_of(project, knowledge)?.into_iter();
        let all = worlds.map(|world| Self {
            key: key_of(&world),
            world,
        });
        Ok(all.collect())
    }

    /// То же по одному документу.
    pub fn of_document(project: &Project) -> Option<Self> {
        Self::of(project, &Knowledge::default())
    }

    /// Отпечаток всех, кто в падении участвует, и всего, что на них действует. Правка, которая их не касается, его не меняет.
    pub fn print(&self) -> u64 {
        let mut first = [0; 8];
        first.copy_from_slice(&self.key[..8]);
        u64::from_le_bytes(first)
    }

    /// Этот же отпечаток целиком. Смысл он имеет только у [`of_document`](Self::of_document).
    pub const fn document_print(&self) -> DocumentPrint {
        DocumentPrint(self.key)
    }

    pub(super) const fn key(&self) -> &Key {
        &self.key
    }

    /// Кто в падении участвует, по возрастанию.
    pub(super) fn clips(&self) -> Vec<u64> {
        clips_of(&self.world)
    }

    /// Чем одно падение на бумаге отличается от другого: одной физикой предметов. Цвет и имя в неё не входят.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn fall_on_paper(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash as _, Hasher as _};
        let physics: Vec<_> = self.world.physics_of_members().collect();
        let mut print = DefaultHasher::new();
        format!("{physics:?}").hash(&mut print);
        print.finish()
    }

    /// Узнают ли по этому монтажу такой файл.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn names(&self, tape: &super::kept::KeptTape) -> bool {
        tape.is_named_for(&self.world)
    }

    /// Файлы библиотеки, по картинке которых узнают форму предметов. `project` — тот самый монтаж.
    pub fn sources<'a>(&self, project: &'a Project) -> impl Iterator<Item = &'a MediaSource> {
        let bare = self
            .world
            .members
            .iter()
            .filter_map(|own| own.bare.as_ref());
        let seen: BTreeSet<MediaId> = bare
            .flat_map(|bare| bare.plan.sources())
            .map(|source| source.resolved().media())
            .collect();
        let all = project.media_sources().iter();
        all.filter(move |source| seen.contains(&source.id()))
    }
}
