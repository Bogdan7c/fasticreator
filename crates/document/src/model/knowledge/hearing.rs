//! Документ под звук. Хранится документ без услышанного: уровни звука — ответ службы, а не часть монтажа. Клипам их
//! раздают в копии, по которой показывают и правят.
use super::Knowledge;
use crate::model::project::Project;
use std::{
    collections::VecDeque,
    fmt,
    sync::{Arc, Mutex, PoisonError},
};

/// Сколько документов держат под звуком готовыми: подтверждённый, основа жеста, то, что под рукой, и один прежний. На
/// ответы предел не влияет: забытый раздают заново.
const KEPT: usize = 4;

/// Последние документы под этот звук, свежие впереди. Память общая у всех копий набора.
#[derive(Clone, Default)]
pub(super) struct Hearings(Arc<Mutex<VecDeque<Hearing>>>);

/// Один документ в обоих видах.
#[derive(Clone)]
struct Hearing {
    stored: Project,
    heard: Project,
}

impl Hearings {
    fn find(&self, stored: &Project) -> Option<Project> {
        // Паника соседа память не портит: в ней только готовые ответы.
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let place = known.iter().position(|one| one.stored.is_same(stored))?;
        let found = known.remove(place)?;
        let heard = found.heard.clone();
        known.push_front(found);
        Some(heard)
    }

    fn latest(&self) -> Option<Hearing> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.front().cloned()
    }

    fn keep(&self, hearing: Hearing) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.push_front(hearing);
        known.truncate(KEPT);
    }
}

impl Knowledge {
    /// Хранимый документ, клипы которого идут под то, что услышано к этому времени.
    #[must_use]
    pub fn hear(&self, stored: &Project) -> Project {
        if !stored.listens() {
            return stored.clone();
        }
        if let Some(heard) = self.hearings.find(stored) {
            return heard.with_numbers_of(stored);
        }
        let known = self.hearings.latest();
        let known = known.as_ref().map(|one| (&one.stored, &one.heard));
        let heard = stored.put_under_sound(known, self);
        self.hearings.keep(Hearing {
            stored: stored.clone(),
            heard: heard.clone(),
        });
        heard
    }

    /// Каким хранить документ `heard`, получившийся после правки под звуком. `before` — каким он был до неё, в обоих
    /// видах: нетронутые клипы остаются общими с ним.
    pub(crate) fn store(&self, heard: Project, before: (&Project, &Project)) -> Project {
        let (stored_before, heard_before) = before;
        if heard_before.is_same(stored_before) && !heard.listens() {
            return heard;
        }
        let stored = heard.without_sound((heard_before, stored_before));
        if stored.listens() {
            self.hearings.keep(Hearing {
                stored: stored.clone(),
                heard,
            });
        }
        stored
    }
}

/// Память о готовом описанию набора ничего не добавляет.
impl fmt::Debug for Hearings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Hearings")
    }
}
