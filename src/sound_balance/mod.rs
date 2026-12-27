//! «Сбалансировать звук»: одна кнопка, которая сама ставит громкости.
//!
//! Считает в своём потоке, окно не ждёт. Правка посреди расчёта не мешает: расчёт начнётся
//! заново уже для нового монтажа. Результат — обычные настройки, их видно и можно подвинуть.
mod work;

pub(crate) use work::{Balanced, Unbalanced};

use crate::editor::{DocumentRevision, EditorCommand};
use crate::engine::automation::Hearing;
use crate::engine::shelves::Shelves;
use crate::model::ids::MediaId;
use crate::model::knowledge::Knowledge;
use crate::model::project::Project;
use crate::model::sound_care::LoudnessTarget;
use media_engine::error::EngineError;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use work::Order;

/// Связь окна с расчётом: просьба остановиться и доля сделанного.
#[derive(Default)]
struct Watch {
    stop: AtomicBool,
    /// Сколько сведений всего монтажа предстоит.
    passes: AtomicU32,
    /// Сколько уже сделано, вместе с начатыми.
    done: Mutex<f32>,
}

impl Watch {
    fn stop_flag(&self) -> &AtomicBool {
        &self.stop
    }

    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn expect(&self, passes: usize) {
        let passes = u32::try_from(passes).unwrap_or(u32::MAX);
        self.passes.store(passes, Ordering::Relaxed);
    }

    /// Сведён ещё один кусок размером `share` от всего монтажа.
    fn advance(&self, share: f32) {
        *self.done.lock().unwrap_or_else(PoisonError::into_inner) += share;
    }

    /// Доля сделанного от нуля до единицы.
    fn progress(&self) -> f32 {
        let done = *self.done.lock().unwrap_or_else(PoisonError::into_inner);
        let passes = self.passes.load(Ordering::Relaxed).max(1);
        (done / passes as f32).min(1.0)
    }
}

/// Расчёт, который сейчас идёт.
struct Job {
    revision: DocumentRevision,
    target: LoudnessTarget,
    watch: Arc<Watch>,
    answer: Receiver<Result<Balanced, Unbalanced>>,
}

/// Уходящий расчёт останавливается сам: его ответ больше никому не нужен.
impl Drop for Job {
    fn drop(&mut self) {
        self.watch.stop.store(true, Ordering::Relaxed);
    }
}

/// Монтаж в том виде, в каком он открыт сейчас.
pub(crate) struct Montage<'a> {
    /// Хранимый документ, а не то, что видно в окне.
    pub(crate) document: &'a Project,
    pub(crate) knowledge: &'a Knowledge,
    pub(crate) revision: DocumentRevision,
    pub(crate) hearing: &'a Hearing,
    pub(crate) offline: HashSet<MediaId>,
    pub(crate) shelves: Shelves,
}

#[derive(Default)]
pub(crate) struct SoundBalancer {
    job: Option<Job>,
}

impl SoundBalancer {
    /// Начинает расчёт. Прежний, если он ещё шёл, останавливается.
    pub(crate) fn start(&mut self, target: LoudnessTarget, montage: Montage<'_>) {
        let order = Order {
            document: montage.document.clone(),
            knowledge: montage.knowledge.clone(),
            hearing: montage.hearing.clone(),
            offline: montage.offline,
            target,
            shelves: montage.shelves,
        };
        let watch = Arc::new(Watch::default());
        let (reply, answer) = channel();
        let watched = watch.clone();
        let work = move || {
            // Окну ответ уже не нужен, если оно закрыло расчёт.
            let _ = reply.send(work::balance(order, &watched));
        };
        let spawned = std::thread::Builder::new()
            .name("sound-balance".to_owned())
            .spawn(work);
        if let Err(error) = spawned {
            // Отправитель пропал вместе с потоком: `poll` ответит отказом.
            eprintln!("Не удалось начать баланс звука: {error}");
        }
        self.job = Some(Job {
            revision: montage.revision,
            target,
            watch,
            answer,
        });
    }

    pub(crate) fn stop(&mut self) {
        self.job = None;
    }

    /// Доля сделанного, пока расчёт идёт.
    pub(crate) fn progress(&self) -> Option<f32> {
        self.job.as_ref().map(|job| job.watch.progress())
    }

    /// Цель расчёта, который устарел: монтаж с тех пор поменяли.
    pub(crate) fn outdated(&self, revision: DocumentRevision) -> Option<LoudnessTarget> {
        let job = self.job.as_ref()?;
        (job.revision != revision).then_some(job.target)
    }

    /// Забирает готовый ответ.
    pub(crate) fn poll(&mut self) -> Option<Result<Balanced, Unbalanced>> {
        let answer = match self.job.as_ref()?.answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                let reason = "расчёт баланса прервался".to_owned();
                Err(Unbalanced::Failed(EngineError::InvalidRequest(reason)))
            }
        };
        self.job = None;
        Some(answer)
    }
}

impl Balanced {
    /// Громкость ролика с этими настройками.
    pub(crate) fn loudness(&self) -> f64 {
        self.loudness
    }

    /// Одна правка на весь баланс: одна отмена возвращает всё. `None` — менять нечего.
    pub(crate) fn command(&self) -> Option<EditorCommand> {
        (!self.commands.is_empty()).then(|| EditorCommand::Group(self.commands.clone()))
    }
}

#[cfg(test)]
mod tests;
