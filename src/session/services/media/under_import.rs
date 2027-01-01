//! Какие файлы ввозят прямо сейчас и какие не прочитались. Помнит это сама служба ввоза, поэтому отвечает и тогда, когда диск завис.
use kernel::{Frozen, ProjectTurn};
use protocol::{Refusal, Value, VariantId};
use serde_json::json;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Столько неудач помнят. Не настройка: это предел памяти, а не то, что человек захочет выбрать.
const MOST_FAILED: usize = 1000;

/// Копия — та же самая память.
#[derive(Clone, Default)]
pub(super) struct UnderImport(Arc<Mutex<Files>>);

#[derive(Default)]
struct Files {
    all: Vec<Entry>,
    last: u64,
}

struct Entry {
    number: u64,
    path: String,
    /// Клип, которому файл нужен картинкой.
    wanted_by: Option<String>,
    variant: VariantId,
    project: ProjectTurn,
    state: State,
}

#[derive(PartialEq)]
enum State {
    Waiting,
    Reading,
    Failed(Refusal),
}

/// Один файл в этой памяти. Живёт столько же, сколько работа о нём: кончилась она хорошо или её остановили — файла здесь больше нет.
pub(super) struct Track {
    files: UnderImport,
    number: u64,
}

impl UnderImport {
    fn files(&self) -> MutexGuard<'_, Files> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// О файле попросили. Прежняя неудача с ним больше ни о чём не говорит.
    pub fn track(&self, path: &str, wanted_by: Option<String>, asked: &Frozen) -> Track {
        let mut files = self.files();
        files.all.retain(|own| {
            let is_failed = matches!(own.state, State::Failed(_));
            let is_about_it =
                own.path == path && own.variant == asked.variant && own.wanted_by == wanted_by;
            !is_failed || (own.project == asked.project && !is_about_it)
        });
        files.last += 1;
        let number = files.last;
        files.all.push(Entry {
            number,
            path: path.to_owned(),
            wanted_by,
            variant: asked.variant,
            project: asked.project,
            state: State::Waiting,
        });
        Track {
            files: self.clone(),
            number,
        }
    }

    /// Рассказ для клиентов: файлы этой ветки, в том порядке, в каком о них просили.
    pub fn told(&self, asked: &Frozen) -> Value {
        let files = self.files();
        let own = files.all.iter();
        let own = own.filter(|file| file.project == asked.project && file.variant == asked.variant);
        let told = own.map(|file| {
            let (state, refusal) = match &file.state {
                State::Waiting => ("waiting", None),
                State::Reading => ("reading", None),
                State::Failed(refusal) => ("failed", Some(refusal)),
            };
            let mut told = json!({ "path": file.path, "state": state });
            if let Some(refusal) = refusal {
                told["refusal"] = json!(refusal);
            }
            if let Some(clip) = &file.wanted_by {
                told["for"] = json!(clip);
            }
            told
        });
        told.collect()
    }
}

impl Track {
    fn set(&self, state: State) {
        let mut files = self.files.files();
        let own = files.all.iter_mut().find(|own| own.number == self.number);
        if let Some(own) = own {
            own.state = state;
        }
        let failed = |own: &Entry| matches!(own.state, State::Failed(_));
        while files.all.iter().filter(|own| failed(own)).count() > MOST_FAILED {
            let oldest = files.all.iter().position(failed);
            oldest.map(|oldest| files.all.remove(oldest));
        }
    }

    pub fn is_read(&self) {
        self.set(State::Reading);
    }

    pub fn has_failed(&self, refusal: &Refusal) {
        self.set(State::Failed(refusal.clone()));
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        let mut files = self.files.files();
        files
            .all
            .retain(|own| own.number != self.number || matches!(own.state, State::Failed(_)));
    }
}
