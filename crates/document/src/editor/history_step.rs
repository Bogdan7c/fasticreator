//! Шаг по истории: отменить или повторить свою правку, не тронув чужого.
//!
//! Обращают то, что было выпущено последним: отменяют правку, повторяют её отмену. База — документ сразу после неё, наше —
//! нынешний, их — документ до неё. Писал ли в те же места кто-то другой, смотрят по записям, а не по значениям: увели и
//! вернули — всё равно чужой выбор. Готовый снимок вместо слияния подставляют, только когда нынешний документ — тот самый.
use super::{
    author::Author,
    conflict::{Cause, Conflict, Contested},
    history::Reversal,
    outcome::DocumentRevision,
    versions::Records,
};
use crate::model::{
    dispute::{Claims, Unit},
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
}

/// Готовый шаг. Документом он станет, только если тот всё ещё в той же версии.
#[derive(Debug, Clone)]
pub struct PreparedStep {
    pub(super) author: Author,
    pub(super) reversal: Reversal,
    pub(super) document: Project,
    pub(super) revision: DocumentRevision,
    /// Что шаг занял. `None` — ровно то, чем документы отличаются.
    pub(super) claims: Option<Claims>,
}

impl PreparedStep {
    /// Каким документ станет.
    pub const fn document(&self) -> &Project {
        &self.document
    }

    /// Где обращаемая правка сделана.
    pub const fn place(&self) -> Place {
        self.reversal.place
    }
}

impl HistoryStep {
    /// Считает, каким документ станет после шага.
    pub fn prepare(self) -> Result<PreparedStep, Box<Conflict>> {
        let [from, to] = self.reversal.ends();
        self.check_foreign_writes(from, to)?;
        let mut claims = None;
        let document = if self.current.is_same(from) {
            to.clone()
        } else {
            let sides = Sides {
                base: from,
                ours: &self.current,
                theirs: to,
            };
            let merged = sides.merge(&self.knowledge);
            let document = merged.map_err(|disputes| {
                let contested = disputes.iter().map(|dispute| {
                    let written = self.who_wrote(dispute.ours);
                    Contested::of(dispute, written)
                });
                self.conflict(from, to, contested.collect())
            })?;
            // Отменённое занимают и там, где видно прежнее: своё у вида убрали, а основа тем временем стала такой же.
            let intended = to.claims_since(from);
            claims = Some(intended.joined(document.claims_since(&self.current)));
            document
        };
        Ok(PreparedStep {
            author: self.author,
            document,
            claims,
            revision: self.revision,
            reversal: self.reversal,
        })
    }

    /// Не писал ли после правки кто-то другой туда же.
    fn check_foreign_writes(&self, from: &Project, to: &Project) -> Result<(), Box<Conflict>> {
        let Some(records) = &self.foreign else {
            return Ok(());
        };
        let own = to.claims_since(from);
        // Записи помнят не с начала: чужих могло быть больше, чем осталось. О забытом отвечают отказом, а не удачей.
        let contested = if records.since() > self.reversal.published {
            forgotten(&own)
        } else {
            contested_by(
                &own,
                records,
                self.reversal.published,
                self.author,
                &Cause::Written,
            )
        };
        if contested.is_empty() {
            Ok(())
        } else {
            Err(self.conflict(from, to, contested))
        }
    }

    fn who_wrote(&self, unit: Unit) -> Option<super::versions::Write> {
        use super::versions::LastWrite;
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

/// Части, о которых уже не узнать, писал ли их кто-то.
fn forgotten(own: &Claims) -> Vec<Contested> {
    let contested = own.iter().map(|claim| Contested {
        proposed: claim.unit,
        current: claim.unit,
        cause: Cause::Written,
        written: None,
    });
    contested.collect()
}

/// Что из `own` заняли другие после версии `since`. О каждой своей части — самый поздний спор.
pub(super) fn contested_by(
    own: &Claims,
    records: &Records,
    since: DocumentRevision,
    author: Author,
    cause: &Cause,
) -> Vec<Contested> {
    let mut contested: Vec<Contested> = Vec::new();
    for version in records.foreign(since, author) {
        for (claim, other) in own.disputed_by(version.claims()) {
            let next = Contested {
                proposed: claim.unit,
                current: other.unit,
                cause: cause.clone(),
                written: Some(version.write()),
            };
            match contested.iter_mut().find(|one| one.proposed == claim.unit) {
                Some(known) => *known = next,
                None => contested.push(next),
            }
        }
    }
    contested.sort_by_key(|one| one.proposed);
    contested
}
