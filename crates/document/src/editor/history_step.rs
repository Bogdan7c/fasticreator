//! Шаг по истории: отменить или повторить свою правку, не тронув чужого.
//!
//! Обращают то, что было выпущено последним: отменяют правку, повторяют её отмену. База — документ сразу после неё, наше —
//! нынешний, их — документ до неё. Писал ли в те же места кто-то другой, смотрят по записям, а не по значениям: увели и
//! вернули — всё равно чужой выбор. Готовый снимок вместо слияния подставляют, только когда нынешний документ — тот самый.
use super::{
    author::{Author, Operation},
    conflict::{Cause, Conflict, Contested, note_latest},
    foreseen::{Foreseen, Saved},
    history::Reversal,
    outcome::DocumentRevision,
    versions::{LastWrite, Records, Version, Write},
};
use crate::model::{
    dispute::{ByObject, Claims, Unit},
    knowledge::Knowledge,
    project::{Place, Project, Sides},
};

/// Шаг, который ещё не сделан. Копия стоит нескольких указателей: её забирают из-под замка и готовят снаружи.
#[derive(Debug, Clone)]
pub struct HistoryStep {
    pub(super) author: Author,
    pub(super) reversal: Reversal,
    pub(super) current: Project,
    pub(super) revision: DocumentRevision,
    /// Записи, если после обращаемой правки документ менял кто-то ещё.
    pub(super) foreign: Option<Records>,
    pub(super) knowledge: Knowledge,
    pub(super) saved: Saved,
}

/// Готовый шаг. Документом он станет, только если тот всё ещё в той же версии.
#[derive(Debug, Clone)]
pub struct PreparedStep {
    pub(super) author: Author,
    pub(super) reversal: Reversal,
    pub(super) before: Project,
    pub(super) document: Project,
    pub(super) revision: DocumentRevision,
    pub(super) foreseen: Foreseen,
}

impl PreparedStep {
    /// Каким документ станет.
    pub const fn document(&self) -> &Project {
        &self.document
    }

    /// Каким он был.
    pub const fn before(&self) -> &Project {
        &self.before
    }

    /// Где обращаемая правка сделана.
    pub const fn place(&self) -> Place {
        self.reversal.place
    }

    /// Операция, которую шаг обратит. `None` — её не называли.
    pub fn operation(&self) -> Option<&Operation> {
        self.reversal.operation()
    }
}

impl HistoryStep {
    /// Версия, которой обращаемая правка вышла в последний раз.
    pub fn published(&self) -> DocumentRevision {
        self.reversal.published()
    }

    /// Версия, поверх которой он лёг бы.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Ответы служб, по которым его сводят с документом.
    pub const fn knowledge(&self) -> &Knowledge {
        &self.knowledge
    }

    /// Считает, каким документ станет после шага.
    pub fn prepare(self) -> Result<PreparedStep, Box<Conflict>> {
        let [from, to] = self.reversal.ends();
        self.check_foreign_writes(from, to)?;
        let document = if self.current.is_same(from) {
            to.clone()
        } else {
            let sides = Sides {
                base: from,
                ours: &self.current,
                theirs: to,
            };
            let merged = sides.merge(&self.knowledge);
            merged.map_err(|disputes| {
                let contested = disputes.iter().map(|dispute| {
                    let written = self.who_wrote(dispute.ours);
                    Contested::of(dispute, written)
                });
                self.conflict(from, to, contested.collect())
            })?
        };
        let foreseen = Foreseen {
            claims: None,
            measured: self.reversal.measure(&self.current, &document),
            is_saved: Some(self.saved.compare(&document)),
        };
        Ok(PreparedStep {
            author: self.author,
            before: self.current,
            document,
            revision: self.revision,
            foreseen,
            reversal: self.reversal,
        })
    }

    /// Не писал ли после правки кто-то другой туда же.
    fn check_foreign_writes(&self, from: &Project, to: &Project) -> Result<(), Box<Conflict>> {
        let Some(records) = &self.foreign else {
            return Ok(());
        };
        let own = to.claims_since(from);
        // Записи помнят не с начала. Задело ли забытое этот шаг, выяснили, пока оно ещё было известно.
        let mut contested = self.reversal.settled.clone();
        for version in records.foreign(self.reversal.published(), self.author) {
            note_contested(
                &mut contested,
                &own,
                (version, &version.claims().by_object()),
            );
        }
        contested.sort_by_key(|one| one.proposed);
        if contested.is_empty() {
            Ok(())
        } else {
            Err(self.conflict(from, to, contested))
        }
    }

    fn who_wrote(&self, unit: Unit) -> Option<Write> {
        match self.foreign.as_ref()?.last_write(unit) {
            LastWrite::Known(write) => Some(write),
            LastWrite::NotSince(_) => None,
        }
    }

    fn conflict(
        &self,
        base: &Project,
        proposed: &Project,
        contested: Vec<Contested>,
    ) -> Box<Conflict> {
        Box::new(Conflict {
            base: base.clone(),
            current: self.current.clone(),
            proposed: proposed.clone(),
            contested,
        })
    }
}

/// Дописывает, что из `own` заняла чужая версия. О каждой своей части — самый поздний спор.
pub(super) fn note_contested(
    contested: &mut Vec<Contested>,
    own: &Claims,
    (version, written): (&Version, &ByObject<'_>),
) {
    for (claim, other) in own.disputed_with(written) {
        let next = Contested {
            proposed: claim.unit,
            current: other.unit,
            cause: Cause::Written,
            written: Some(version.write()),
        };
        note_latest(contested, next);
    }
}
