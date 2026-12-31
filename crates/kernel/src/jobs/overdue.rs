//! Просрочившие, замолчавшие и пропавшие: кого пора остановить и когда посмотреть снова.
use super::{Jobs, entry::Stage, run::Moving};
use crate::reasons;
use protocol::{JobId, JobState, Refusal, RefusalCode};
use std::time::Duration;

/// Чего исполнитель не сделал вовремя. Решение смотрителя — о том, что он видел, а с тех пор работа могла сдвинуться.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overdue {
    /// Не остановился, хотя велели.
    Stop,
    /// Не поставил на место вот это.
    Move(Moving),
}

/// Согласно ли ядро кончить работу без исполнителя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "работа, которая идёт дальше, исполнителю ещё нужна"]
pub enum Unawaited {
    /// Работа кончена, сейчас или раньше: исполнитель ей больше ни к чему.
    Over,
    /// Она идёт дальше: переезд кончился, пока на него смотрели, или начался уже следующий, а останавливать её никто не велел.
    GoesOn,
}

impl Jobs {
    /// Исполнителю велено остановиться, а он не отвечает: диск завис и держит чтение. Больше его не ждут, и работа кончается тем, чем
    /// должна была. Отзовётся позже — сдавать ему уже нечего, и флаг скажет, что дальше делать незачем.
    pub fn stop_waiting_for(&mut self, id: JobId, overdue: Overdue, now: Duration) -> Unawaited {
        let Some(entry) = self.active.get(&id) else {
            return Unawaited::Over;
        };
        let is_so = match overdue {
            Overdue::Stop => entry.signal.is_stopped(),
            Overdue::Move(moving) => entry.signal.moving() == Some(moving),
        };
        if !is_so {
            return Unawaited::GoesOn;
        }
        let state = match &entry.stage {
            Stage::Stopping { then } => then.clone(),
            // Доехало ли готовое до места, не скажет никто: завис сам диск.
            Stage::Publishing { .. } => JobState::Failed {
                refusal: Refusal::new(RefusalCode::OutcomeUnknown)
                    .because(reasons::JOB_EXECUTOR_LOST),
            },
            // Расчёт остановил сам исполнитель: увидел, что вход устарел.
            _ if entry.signal.is_stopped() => JobState::Outdated,
            _ => return Unawaited::GoesOn,
        };
        entry.signal.stop();
        self.settle(id, state, now);
        Unawaited::Over
    }

    /// Останавливает просрочивших и замолчавших, закрывает брошенные и говорит о доле тех, о ком промолчали.
    pub fn check_on_executors(&mut self, now: Duration) {
        let mut overdue = Vec::new();
        let mut lost = Vec::new();
        for entry in self.active.values_mut() {
            if entry.signal.is_lost() {
                let refusal = Refusal::new(RefusalCode::Failed).because(reasons::JOB_EXECUTOR_LOST);
                lost.push(match &entry.stage {
                    Stage::Stopping { then } => (entry.id, then.clone()),
                    _ => (entry.id, JobState::Failed { refusal }),
                });
            } else if entry.deadline(now).is_some_and(|deadline| deadline <= now) {
                let most = entry.order.limits.run_ms;
                overdue.push((entry.id, over_limit(reasons::JOB_TIME_LIMIT, most)));
            } else if let Some(silent) = entry.overdue_silence(now) {
                overdue.push((entry.id, too_silent(silent)));
            }
        }
        let words = self.active.values_mut();
        self.changes
            .extend(words.filter_map(|entry| entry.word_due(now)));
        for (id, state) in lost {
            self.settle(id, state, now);
        }
        for (id, refusal) in overdue {
            self.stop(id, JobState::Failed { refusal }, now);
        }
    }

    /// Когда прийти в следующий раз: вышло время работы, пора сказать о её доле или прислушаться к ней. Пропавшего исполнителя ждать нечего: его работу пора закрыть
    /// сейчас же.
    pub fn next_deadline(&self, now: Duration) -> Option<Duration> {
        let deadlines = self.active.values().filter_map(|entry| {
            if entry.signal.is_lost() {
                Some(now)
            } else {
                let due = [entry.deadline(now), entry.tell_at, entry.listen_at()];
                due.into_iter().flatten().min()
            }
        });
        deadlines.min()
    }
}

fn too_silent(silent: Duration) -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reasons::JOB_SILENT)
        .with("seconds", silent.as_secs().max(1))
}

pub(super) fn over_limit(reason: &str, most: Option<u64>) -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reason)
        .with("most", most)
}
