//! Что из физики монтажа на экране уже лежит файлом. Спрашивает окно, в каждом кадре, а на диск ходит свой поток.
use super::planned::{Planned, Planning};
use crate::solids::{KeptShelf, KeptStanding, ShownWorld};
use media_engine::playback::Wake;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, PartialEq)]
struct Question {
    world: ShownWorld,
    shelf: KeptShelf,
}

struct Looking;

impl Planning for Looking {
    type Question = Question;
    type Plan = KeptStanding;
    /// Файлов на полке стало больше или меньше.
    type News = ();

    const NAME: &'static str = "physics-files";

    fn is_about(one: &Question, other: &Question) -> bool {
        one.world.is_course_of(&other.world)
    }

    fn note(&mut self, (): ()) {}

    fn plan(&mut self, question: &Question, _: &dyn Fn() -> bool) -> Option<KeptStanding> {
        question.world.standing(&question.shelf)
    }
}

/// Память об этом. Копия — о том же самом.
#[derive(Clone)]
pub struct KnownKept {
    looking: Planned<Looking>,
    /// Растёт, когда файлы появляются или пропадают: показ берёт монтаж заново.
    edition: Arc<AtomicU64>,
}

impl Default for KnownKept {
    fn default() -> Self {
        Self {
            looking: Planned::new(|| Looking),
            edition: Arc::default(),
        }
    }
}

impl KnownKept {
    /// Кого звать, когда посмотрели на диск.
    pub fn calls(&self, wake: Wake) {
        self.looking.calls(wake);
    }

    /// Показывают этот мир. `None` — падать в монтаже некому.
    pub fn seek(&self, world: Option<ShownWorld>, shelf: &KeptShelf) {
        match world {
            Some(world) => self.looking.seek(Question {
                world,
                shelf: shelf.clone(),
            }),
            None => self.looking.forget(),
        }
    }

    pub fn standing(&self) -> Arc<KeptStanding> {
        self.looking.plan()
    }

    /// То же, но `None`, пока окно ни о чём не спросило или падать в монтаже некому.
    pub fn shown(&self) -> Option<Arc<KeptStanding>> {
        self.looking.of_shown()
    }

    /// Файлов стало больше или меньше.
    pub fn look_at_disk(&self) {
        self.edition.fetch_add(1, Ordering::AcqRel);
        self.looking.tell(());
        // О том, что показ берёт монтаж заново, говорят, даже когда спрашивать о файлах некому.
        self.looking.call();
    }

    pub fn edition(&self) -> u64 {
        self.edition.load(Ordering::Acquire)
    }
}
