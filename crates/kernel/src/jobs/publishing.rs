//! Готовое встаёт на место: кто его ждёт, пора ли и что из этого вышло.
use super::{
    Customer, Inputs, JobRun, Jobs,
    entry::{Stage, WrongStep},
};
use crate::rights::Permit;
use protocol::{OperationId, Refusal};
use std::{path::PathBuf, time::Duration};

/// Почему готовое не встанет на место.
#[derive(Clone, Debug, PartialEq)]
pub enum NotPublished {
    /// Работу остановили, или её уже не ждут.
    Stopped,
    /// Вход стал другим: сделано не то, что теперь нужно.
    Outdated,
    /// Не вышло: диск не записал, документ не стоял на месте или упала сама служба.
    Refused(Refusal),
}

/// Кто ждёт результата работы и на каком праве.
pub(crate) struct Expected {
    /// `None` — работу завело само ядро.
    pub customer: Option<Customer>,
    pub permit: Option<Permit>,
    /// Просьба, которой её заказали.
    pub operation: Option<OperationId>,
    /// Файлы, которые она сделала сама.
    pub own_files: Vec<PathBuf>,
}

impl Jobs {
    /// Работа в руках у этого исполнителя, если результат ещё ждут. `None` — её уже велено остановить, или она из другой сессии.
    pub fn expected(&mut self, run: &JobRun) -> Option<Expected> {
        let entry = self.entry_of(run)?;
        entry.is_open().then(|| Expected {
            customer: entry.customer.clone(),
            permit: entry.permit.clone(),
            operation: entry.order.operation.clone(),
            own_files: entry.own_files.clone(),
        })
    }

    /// Этот файл работа сделала сама, и назвать его в правке она вправе.
    pub fn add_own_file(&mut self, run: &JobRun, file: PathBuf) {
        if let Some(entry) = self.entry_of(run) {
            entry.own_files.push(file);
        }
    }

    /// Готовое принесли, а взять его пока не могут: [`Entry::await_customer`](super::entry::Entry::await_customer).
    pub fn await_customer(&mut self, run: &JobRun) {
        if let Some(entry) = self.entry_of(run) {
            entry.await_customer();
        }
    }

    /// Его несут снова.
    pub fn bring_again(&mut self, run: &JobRun, now: Duration) {
        if let Some(entry) = self.entry_of(run) {
            entry.bring_again(now);
        }
    }

    /// Готовое пора ставить на место. Обратно этого уже не взять, поэтому входы сверяют сейчас, а не в конце. Право отдельно не спрашивают:
    /// отобрали его — остановлена и работа. Отказ — чем она кончится.
    pub fn begin_publishing(
        &mut self,
        run: &JobRun,
        current: Inputs<'_>,
        now: Duration,
    ) -> Result<(), NotPublished> {
        let entry = self.entry_of(run).filter(|entry| entry.is_open());
        let entry = entry.ok_or(NotPublished::Stopped)?;
        if !current.are_still(&entry.order.versions) {
            return Err(NotPublished::Outdated);
        }
        let progress = match entry.stage {
            Stage::Running { progress } => progress,
            _ => None,
        };
        let then = None;
        let begun = entry.shift(Stage::Publishing { progress, then }, now);
        begun.map_err(|WrongStep| NotPublished::Stopped)?;
        let told = entry.view(entry.state(), now);
        self.changes.push(told);
        // Смотрителю пора считать время: диск может зависнуть и на переезде.
        self.for_overseers.ring();
        Ok(())
    }

    /// Один файл из нескольких на месте, и пора ставить следующий. Отказ — ставить его уже незачем: велели остановиться, или работу кончили без исполнителя, сочтя
    /// прошлый переезд зависшим. Спрашивают и меняют номер разом, поэтому решение о прошлом переезде следующему не достанется.
    pub fn begin_next_file(&mut self, run: &JobRun) -> Result<(), NotPublished> {
        let entry = self.entry_of(run).ok_or(NotPublished::Stopped)?;
        let is_placing = matches!(entry.stage, Stage::Publishing { .. });
        if !is_placing || entry.signal.is_stopped() {
            return Err(NotPublished::Stopped);
        }
        entry.signal.next_move();
        Ok(())
    }

    /// Часть готового на месте. Дальше работа продолжается, а если за это время ей велели остановиться — останавливается теперь.
    pub fn end_publishing(&mut self, run: &JobRun, now: Duration) {
        let Some(entry) = self.entry_of(run) else {
            return;
        };
        let Stage::Publishing { progress, then } = entry.stage.clone() else {
            return;
        };
        let next = then.map_or(Stage::Running { progress }, |then| Stage::Stopping { then });
        let moved = entry.shift(next, now);
        debug_assert!(moved.is_ok(), "переезд кончается всегда");
        let told = entry.view(entry.state(), now);
        self.changes.push(told);
    }
}
