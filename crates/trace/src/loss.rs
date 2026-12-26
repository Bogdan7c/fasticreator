//! Потери: чьи, почему, сколько и насколько точно это известно.
use crate::{
    clock::Moment,
    ids::ThreadNumber,
    label::{Directory, Label},
    lane::Rings,
    refusals::Refused,
};
use std::ops::{Range, RangeInclusive};

/// Сколько записей не дошло.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    Exactly(u64),
    /// Столько потеряно всего, а сколько из них пришлось на нужное время, доказать нельзя.
    AtMost(u64),
}

/// Чьи записи потеряны.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whose {
    Thread(ThreadNumber),
    /// Имени не сохранилось: у кольца сменилось слишком много владельцев либо потоков без кольца было
    /// больше, чем мест под их имена.
    Forgotten,
}

/// Почему записи нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossReason {
    /// Вытеснена новыми до того, как её прочитали.
    Displaced,
    /// Поток застигнут посреди записи: времени она ещё не получила или уже получила, но в кольце её нет.
    BeingWritten,
    /// Потоку не досталось кольца: запись не ложилась в журнал вовсе.
    NoRing,
    /// Прочитана, но не уместилась в память, отданную снимку.
    OverMemory,
}

/// Потери одного пишущего по одной причине.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loss {
    pub whose: Whose,
    /// Роль потока, если он себя назвал.
    pub role: Option<&'static Label>,
    pub reason: LossReason,
    pub records: Lost,
}

/// Прибавляет к такой же потере, а новую ставит отдельно.
pub(crate) fn add_loss(losses: &mut Vec<Loss>, added: Loss) {
    let is_same = |known: &&mut Loss| known.whose == added.whose && known.reason == added.reason;
    for known in losses.iter_mut().filter(is_same) {
        match (&mut known.records, added.records) {
            (Lost::Exactly(sum), Lost::Exactly(more)) | (Lost::AtMost(sum), Lost::AtMost(more)) => {
                *sum += more;
                known.role = added.role;
                return;
            }
            (Lost::Exactly(_), Lost::AtMost(_)) | (Lost::AtMost(_), Lost::Exactly(_)) => {}
        }
    }
    losses.push(added);
}

/// Время, которое нужно читателю, оба края включены.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub from: Moment,
    pub to: Moment,
}

impl Bounds {
    pub const ALWAYS: Self = Self {
        from: Moment::EARLIEST,
        to: Moment::LATEST,
    };

    /// Что можно сказать о потерях, если каждая случилась где-то в `known`. `None` — в нужное время ни одна
    /// попасть не могла.
    fn judge(self, records: u64, known: &RangeInclusive<Moment>) -> Option<Lost> {
        let (earliest, latest) = (*known.start(), *known.end());
        if records == 0 || latest < self.from || earliest > self.to {
            None
        } else if self.from <= earliest && latest <= self.to {
            Some(Lost::Exactly(records))
        } else {
            Some(Lost::AtMost(records))
        }
    }
}

/// Собирает потери одного читателя: отбирает по времени и называет по именам.
pub(crate) struct LossList {
    bounds: Bounds,
    pub directory: Directory,
    pub found: Vec<Loss>,
}

impl LossList {
    pub fn new(bounds: Bounds) -> Self {
        Self {
            bounds,
            directory: Directory::default(),
            found: Vec::new(),
        }
    }

    /// Записи `range` вытеснены, и каждая положена где-то в `known`.
    pub fn add_displaced(
        &mut self,
        rings: &Rings,
        range: Range<u64>,
        known: RangeInclusive<Moment>,
    ) {
        for share in rings.shares(range) {
            let of_share = share.since.max(*known.start())..=share.until.min(*known.end());
            if let Some(records) = self.bounds.judge(share.records, &of_share) {
                self.add(share.whose(), share.role, LossReason::Displaced, records);
            }
        }
    }

    /// Запись `position` застигнута на полпути. Время у неё может оказаться и позже нужного.
    pub fn add_being_written(&mut self, rings: &Rings, position: u64) {
        for share in rings.shares(position..position + 1) {
            let records = Lost::AtMost(share.records);
            self.add(share.whose(), share.role, LossReason::BeingWritten, records);
        }
    }

    /// Потери потока без кольца, кроме `counted` уже известных. Новые случились не раньше `not_before`.
    pub fn add_refused(&mut self, refused: &Refused, counted: u64, not_before: Moment) {
        let known = refused.first.max(not_before)..=refused.last;
        let records = refused.records.saturating_sub(counted);
        if let Some(records) = self.bounds.judge(records, &known) {
            self.add(refused.whose, refused.role, LossReason::NoRing, records);
        }
    }

    /// Ещё столько потерь потока без кольца застигнуто посреди подсчёта.
    pub fn add_being_counted(&mut self, refused: &Refused, records: u64) {
        let records = Lost::AtMost(records);
        self.add(refused.whose, refused.role, LossReason::NoRing, records);
    }

    fn add(&mut self, whose: Whose, role: u32, reason: LossReason, records: Lost) {
        let role = self.directory.label(role);
        let loss = Loss {
            whose,
            role,
            reason,
            records,
        };
        add_loss(&mut self.found, loss);
    }
}
