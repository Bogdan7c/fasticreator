//! Мир на экране глазами того, кто ищет его физику на диске.
use super::{
    kept::{KeptShelf, KeptStanding},
    stage::stage_of,
    track::Course,
};
use crate::model::physics::Bodies;
use std::sync::{Arc, Weak};

/// Мир, который показывают. Смотреть на него этим не считается, и видеопамяти за ним не держат: закрыли монтаж — нет и ответа.
#[derive(Clone)]
pub struct ShownWorld {
    course: Weak<Course>,
    /// Играет ли он из файла. Узнают это, только когда соберут тела, и ответ тогда нужен другой.
    is_from_file: bool,
}

impl ShownWorld {
    /// `None` — тела посчитал не этот расчёт.
    pub fn of(bodies: &Arc<dyn Bodies>) -> Option<Self> {
        let stage = stage_of(bodies)?;
        let course = stage.course();
        Some(Self {
            course: Arc::downgrade(course),
            is_from_file: course.progress().kept().is_some(),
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

    /// Что закреплено за ним на этой полке. Ходит на диск. `None` — монтаж уже закрыли.
    pub fn standing(&self, shelf: &KeptShelf) -> Option<KeptStanding> {
        let course = self.course.upgrade()?;
        let kept = course.progress().kept().cloned();
        Some(shelf.standing(&course.world, kept.as_deref()))
    }
}

impl PartialEq for ShownWorld {
    fn eq(&self, other: &Self) -> bool {
        self.is_from_file == other.is_from_file && self.course.ptr_eq(&other.course)
    }
}
