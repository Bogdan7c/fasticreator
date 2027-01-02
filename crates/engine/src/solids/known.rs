//! Мир на экране глазами того, кто ищет его физику на диске.
use super::{
    shelf::KeptShelf,
    stage::stage_of,
    standing::{KeptStanding, KeptTrouble},
    track::Course,
};
use crate::model::{physics::Bodies, time::Time};
use media_engine::playback::Wake;
use std::{
    ops::Range,
    path::PathBuf,
    sync::{Arc, Weak},
};

/// Мир, который показывают. Смотреть на него этим не считается, и видеопамяти за ним не держат: закрыли монтаж — нет и ответа.
#[derive(Clone)]
pub struct ShownWorld {
    course: Weak<Course>,
    wakes_works: Wake,
    /// Собраны ли его тела: до этого о файлах сказать нечего.
    is_assembled: bool,
    /// Играет ли он из файла. Узнают это, только когда соберут тела, и ответ тогда нужен другой.
    is_from_file: bool,
}

impl ShownWorld {
    /// `None` — тела посчитал не этот расчёт.
    pub fn of(bodies: &Arc<dyn Bodies>) -> Option<Self> {
        let stage = stage_of(bodies)?;
        let course = stage.course();
        let progress = course.progress();
        Some(Self {
            course: Arc::downgrade(course),
            wakes_works: stage.wakes(),
            is_assembled: progress.layout().is_some() || progress.is_over(),
            is_from_file: progress.kept().is_some(),
        })
    }

    /// Тот ли это самый мир, даже если теперь он играет из файла.
    pub(crate) fn is_course_of(&self, other: &Self) -> bool {
        self.course.ptr_eq(&other.course)
    }

    /// Взят ли он готовым, а не считается здесь.
    pub const fn is_from_file(&self) -> bool {
        self.is_from_file
    }

    /// Когда хоть кто-то из участников на экране. `None` — монтаж уже закрыли.
    pub fn reach(&self) -> Option<Range<Time>> {
        Some(self.course.upgrade()?.world.reach())
    }

    /// Что закреплено за ним на этой полке. `left_at` — папки, откуда физика ещё не доехала. Ходит на диск. `None` — ещё неизвестно: тела не собраны, велели остановиться или монтаж уже закрыли.
    pub fn standing(
        &self,
        (shelf, left_at): (&KeptShelf, &[PathBuf]),
        should_stop: &dyn Fn() -> bool,
    ) -> Option<KeptStanding> {
        let course = self.course.upgrade()?;
        let (layout, kept) = {
            let progress = course.progress();
            let Some(layout) = progress.layout().cloned() else {
                // Тел не вышло вовсе: и лежать от них нечему.
                return progress.is_over().then(KeptStanding::default);
            };
            (layout, progress.kept().cloned())
        };
        let standing = shelf.standing(&course.world, (&layout, kept.as_ref()), should_stop);
        if course.plays_rejected() {
            // Файл только что оказался негодным, а играют из него прямо сейчас.
            (self.wakes_works)();
        }
        let standing = standing?;
        let mut left_at = left_at.iter().filter(|_| standing.own.is_none());
        let mut is_unread = false;
        let left_at = left_at.find(|folder| {
            let there = shelf.moved_to(folder.to_path_buf());
            match there.files() {
                Ok(files) => there.made_for(&course.world, &layout, &files).is_some(),
                Err(error) => {
                    eprintln!("Папка {} не прочиталась: {error}", folder.display());
                    is_unread = true;
                    false
                }
            }
        });
        // Осталось ли оно там, неизвестно, и «ничего нет» было бы неправдой.
        let unread = is_unread.then_some(KeptTrouble::FolderUnreadable);
        Some(KeptStanding {
            trouble: standing.trouble.or(unread.filter(|_| left_at.is_none())),
            left_at: left_at.cloned(),
            ..standing
        })
    }
}

impl PartialEq for ShownWorld {
    fn eq(&self, other: &Self) -> bool {
        (self.is_from_file, self.is_assembled) == (other.is_from_file, other.is_assembled)
            && self.course.ptr_eq(&other.course)
    }
}
