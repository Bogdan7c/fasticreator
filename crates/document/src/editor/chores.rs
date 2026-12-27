//! Дела, которые выпуск версии оставляет после себя: пересчитать чужие жесты поверх неё, взвесить и забыть лишнее прошлое.
//!
//! Все они обходят документ, а кое-какие зовут и расчёты служб. Поэтому под замком дело только берут — это несколько
//! указателей, — делают его снаружи ([`Chore::work`]) и приносят обратно ([`EditorController::accept`]). Кто успел первым,
//! тот и прав: опоздавшее просто выбрасывают. Окно, которое правит документ само, делает то же подряд.
use super::{
    EditorController,
    author::Author,
    conflict::Contested,
    foreseen::{IsSaved, Saved},
    gesture_draft::GestureDraft,
    history::{EntryNumber, Published, Superfluous},
    history_step::note_contested,
    versions::Version,
    weights::{Measured, Weighed},
};
use crate::model::project::Project;
use std::{any::Any, sync::Arc};

/// Одно дело вместе со всем, что для него нужно.
#[derive(Debug)]
pub struct Chore(Kind);

#[derive(Debug)]
enum Kind {
    /// Документ под жестом сменился.
    Gesture(Box<GestureDraft>),
    /// Цепочку снимков завели, а сколько весит её начало, ещё не считали.
    Weigh(Chain, Project),
    /// Самую старую версию пора забыть. Задела ли она чужие шаги, выясняют напоследок.
    Version {
        version: Arc<Version>,
        steps: Vec<(EntryNumber, Arc<Published>)>,
    },
    /// Прежние версии больше никому не нужны: осталась одна.
    Close(Project),
    /// Шаг истории, которому в ней больше не место.
    Step(Box<Superfluous>),
    /// Файл записали, а то же ли в нём, что в документе, не знают.
    Compare(Saved, Project),
}

#[derive(Debug, Clone, Copy)]
enum Chain {
    History,
    Versions,
}

/// Сделанное дело.
#[derive(Debug)]
#[must_use = "без EditorController::accept дело останется несделанным"]
pub struct Done(Outcome);

#[derive(Debug)]
enum Outcome {
    Gesture(Box<GestureDraft>),
    Weighed(Chain, Weighed),
    Forgotten {
        version: Arc<Version>,
        disputes: Vec<(EntryNumber, Arc<Published>, Vec<Contested>)>,
    },
    Closed(Weighed),
    Step(Box<Superfluous>, Measured),
    Compared(IsSaved, Project),
}

/// То, что больше никому не нужно: прежние снимки, отвергнутые правки, забытые шаги. Освобождать это — тоже труд, и под
/// замком ему не место.
#[derive(Debug, Default)]
#[must_use = "лишнее освобождают вне замка"]
pub struct Leftovers(Vec<Box<dyn Any + Send>>);

impl Chore {
    /// Чей жест пересчитывают. `None` — дело о самом документе.
    pub fn gesture_of(&self) -> Option<Author> {
        match &self.0 {
            Kind::Gesture(draft) => Some(draft.author()),
            _ => None,
        }
    }

    /// Делает долгую часть. Владельцу документа ничто не мешает работать дальше.
    pub fn work(self) -> Done {
        Done(match self.0 {
            Kind::Gesture(mut draft) => {
                draft.catch_up();
                Outcome::Gesture(draft)
            }
            Kind::Weigh(chain, first) => Outcome::Weighed(chain, Weighed::of(first)),
            Kind::Version { version, steps } => Outcome::Forgotten {
                disputes: disputes(&version, steps),
                version,
            },
            Kind::Close(rest) => Outcome::Closed(Weighed::of(rest)),
            Kind::Step(step) => {
                let measured = step.measure();
                Outcome::Step(step, measured)
            }
            Kind::Compare(saved, document) => Outcome::Compared(saved.compare(&document), document),
        })
    }
}

/// Какие шаги версия задела и чем.
fn disputes(
    version: &Arc<Version>,
    steps: Vec<(EntryNumber, Arc<Published>)>,
) -> Vec<(EntryNumber, Arc<Published>, Vec<Contested>)> {
    if steps.is_empty() {
        return Vec::new();
    }
    let written = version.claims().by_object();
    let touched = steps.into_iter().filter_map(|(entry, last)| {
        let mut contested = Vec::new();
        note_contested(&mut contested, last.claims(), (version, &written));
        (!contested.is_empty()).then_some((entry, last, contested))
    });
    touched.collect()
}

impl EditorController {
    /// Следующее дело. `None` — всё сделано.
    ///
    /// Прошлое держится в общих пределах. Первыми уходят версии: без них клиент перечитает документ, а без шага человек
    /// останется без отмены.
    pub fn next_chore(&self) -> Option<Chore> {
        let gesture = || self.gesture_behind().map(Box::new).map(Kind::Gesture);
        let weigh = || {
            let history = self.history.weights().waiting_for_weight();
            let versions = || self.versions.weights()?.waiting_for_weight();
            let of = |chain| move |first: &Project| Kind::Weigh(chain, first.clone());
            history
                .map(of(Chain::History))
                .or_else(|| versions().map(of(Chain::Versions)))
        };
        let version = || {
            let version = Arc::clone(self.versions.oldest().filter(|_| self.has_old_versions())?);
            let steps = self.history.older_than(&version);
            Some(Kind::Version { version, steps })
        };
        let close = || {
            let rest = self
                .versions
                .weights()
                .filter(|_| self.versions.is_closing())?;
            Some(Kind::Close(rest.first().clone()))
        };
        let step = || {
            let step = self.history.superfluous(&self.memory);
            step.map(Box::new).map(Kind::Step)
        };
        let compare = || {
            let saved = self.savepoint.waiting_to_compare()?;
            Some(Kind::Compare(saved, self.confirmed.clone()))
        };
        gesture()
            .or_else(compare)
            .or_else(weigh)
            .or_else(version)
            .or_else(close)
            .or_else(step)
            .map(Chore)
    }

    fn has_old_versions(&self) -> bool {
        let limits = self.history.limits();
        let count = self.versions.count();
        self.versions.is_closing()
            || count >= limits.states.get()
            || (self.memory.bytes() > limits.bytes && count > 1)
    }

    /// Принимает сделанное. Если тем временем всё изменилось, оно никому не нужно: [`Self::next_chore`] назовёт дело заново.
    pub fn accept(&mut self, done: Done) {
        match done.0 {
            // Жест успели подвинуть: догонит он уже с нового места.
            Outcome::Gesture(draft) => {
                let _ = self.put_gesture(*draft);
            }
            Outcome::Compared(is_saved, document) => {
                if self.confirmed.is_same(&document) {
                    self.savepoint
                        .refresh_knowing(&self.confirmed, Some(&is_saved));
                }
                self.leave((is_saved, document));
            }
            Outcome::Weighed(Chain::History, weighed) => {
                self.history.weights_mut().weigh(&mut self.memory, &weighed);
                self.leave(weighed);
            }
            Outcome::Weighed(Chain::Versions, weighed) => {
                if let Some(weights) = self.versions.weights_mut() {
                    weights.weigh(&mut self.memory, &weighed);
                }
                self.leave(weighed);
            }
            Outcome::Forgotten { version, disputes } => {
                let oldest = self.versions.oldest();
                if oldest.is_some_and(|oldest| Arc::ptr_eq(oldest, &version)) {
                    for (entry, last, contested) in disputes {
                        self.history.settle(entry, &last, contested);
                    }
                    let forgotten = self.versions.forget_oldest(&mut self.memory);
                    self.leave(forgotten);
                }
                self.leave(version);
            }
            Outcome::Closed(rest) => {
                if self.versions.is_closing() && self.versions.count() == 0 {
                    self.versions.stop_keeping(&mut self.memory, &rest);
                }
                self.leave(rest);
            }
            Outcome::Step(step, measured) => {
                self.memory.expect(measured);
                let forgotten = self.history.forget(step.entry, &mut self.memory);
                self.memory.expect(Measured::default());
                self.leave((forgotten, step));
            }
        }
    }

    /// Откладывает лишнее до того, кто освободит его вне замка.
    pub(super) fn leave(&mut self, leftover: impl Any + Send) {
        self.leftovers.0.push(Box::new(leftover));
    }

    /// Всё, что стало лишним с прошлого раза. Забирают под замком, а освобождают снаружи.
    pub fn take_leftovers(&mut self) -> Leftovers {
        std::mem::take(&mut self.leftovers)
    }

    /// Делает всё подряд: так работает тот, кто документ ни с кем не делит.
    pub(super) fn finish_chores(&mut self) {
        while let Some(chore) = self.next_chore() {
            self.accept(chore.work());
        }
        drop(self.take_leftovers());
    }
}
