//! Что из физики монтажа на экране уже лежит файлом. Спрашивает окно, в каждом кадре, а на диск ходит свой поток.
use super::planned::{Planned, Planning};
use crate::solids::{KeptShelf, KeptStanding, ShownWorld};
use media_engine::playback::Wake;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, PartialEq)]
struct Question {
    world: ShownWorld,
    shelf: KeptShelf,
    /// Папки рядом с прежними файлами проекта, откуда физика ещё не доехала.
    left_at: Vec<PathBuf>,
}

/// Ответ вместе с тем, о чём спрашивали: ветку сменили — и к новой он уже не относится.
#[derive(Clone, Default, PartialEq)]
struct Answered {
    about: Option<Question>,
    /// `None` — тела ещё не собраны, и сказать о файлах нечего.
    standing: Option<Arc<KeptStanding>>,
}

struct Looking;

impl Planning for Looking {
    type Question = Question;
    type Plan = Answered;
    /// Файлов на полке стало больше или меньше.
    type News = ();

    const NAME: &'static str = "physics-files";

    fn is_about(one: &Question, other: &Question) -> bool {
        // Проект сохранили под другим именем — и прежний ответ уже не о той папке.
        one.world.is_course_of(&other.world) && one.shelf == other.shelf
    }

    fn note(&mut self, (): ()) {}

    fn plan(&mut self, question: &Question, is_stale: &dyn Fn() -> bool) -> Option<Answered> {
        Some(Answered {
            standing: question
                .world
                .standing((&question.shelf, &question.left_at), is_stale)
                .map(Arc::new),
            about: Some(question.clone()),
        })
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
    pub fn seek(&self, world: Option<ShownWorld>, shelf: &KeptShelf, left_at: Vec<PathBuf>) {
        match world {
            Some(world) => self.looking.seek(Question {
                world,
                shelf: shelf.clone(),
                left_at,
            }),
            None => self.looking.forget(),
        }
    }

    /// Открыли другой проект: виденное в прежнем не о нём. Монтаж нового назовёт окно, когда его покажет.
    pub fn forget_project(&self) {
        self.looking.forget();
    }

    /// Показывает ли окно монтаж, в котором кто-то падает.
    pub fn is_asked(&self) -> bool {
        self.looking.asked().is_some()
    }

    /// Что лежит от монтажа на экране. `None` — ещё смотрят: прежний ответ был о другом монтаже или другой папке.
    pub fn standing(&self) -> Option<Arc<KeptStanding>> {
        let asked = self.looking.asked()?;
        let answered = self.looking.plan();
        let about = answered.about.as_ref()?;
        let is_own = Looking::is_about(about, &asked);
        is_own.then(|| answered.standing.clone())?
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
