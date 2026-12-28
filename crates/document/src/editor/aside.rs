//! Правка от версии, которую клиент видел: готовят её в стороне, пока документ идёт дальше.
//!
//! Под замком берут [`Standpoint`] — несколько указателей, снаружи готовят [`Ready`], снова под замком выпускают. Вышла за
//! это время другая версия или пришли другие ответы служб — готовят заново.
//!
//! Прежняя версия годится, только если верно всё:
//! 1. после неё в те же части документа никто другой не писал;
//! 2. пакет делает на ней и на нынешней одно и то же: те же части с теми же значениями. Так ловится чтение соседей, которых
//!    команда не называет;
//! 3. то, что клиент сам назвал основанием решения, другие не меняли;
//! 4. ответы служб, на которых стоит правка, те же, что при подготовке.
use super::{
    Basis, CommandError,
    author::Author,
    batch::Batch,
    conflict::{Cause, Conflict, Contested},
    foreseen::{Foreseen, Saved},
    history::Edge,
    history_step::note_contested,
    outcome::{DocumentChange, DocumentRevision},
    publish::{Halt, Prepared},
    versions::Records,
};
use crate::model::{
    difference::DocumentObject,
    dispute::{Claim, Claims, Part, Unit},
    ids::NumbersTaken,
    knowledge::{Knowledge, KnowledgeRevision},
    project::{Place, Project, Reason, SequenceId},
};
use std::collections::BTreeSet;

/// Откуда правят: версия, которую видел клиент, нынешняя и записи между ними.
#[derive(Debug, Clone)]
pub struct Standpoint {
    pub(super) author: Author,
    pub(super) expected: Project,
    pub(super) expected_revision: DocumentRevision,
    /// Нынешний документ. Нумерация правки в нём уже начата.
    pub(super) current: Project,
    pub(super) revision: DocumentRevision,
    pub(super) records: Records,
    pub(super) knowledge: Knowledge,
    pub(super) certainty: Certainty,
    pub(super) saved: Saved,
    pub(super) edge: Edge,
}

/// По каким ответам служб исполняют правку на нынешней версии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Certainty {
    Final,
    AsShown,
}

/// Почему правку не подготовить.
#[derive(Debug, Clone, PartialEq)]
pub enum Unprepared<E = CommandError> {
    /// Её не выполнить и на той версии, которую клиент видел.
    Refused(E),
    /// Задела чужую работу.
    Conflict(Box<Conflict>),
    /// На той версии она выполнима, а на нынешней уже нет.
    Overtaken { conflict: Box<Conflict>, refusal: E },
}

/// Готовая правка. Документом она станет, только если тот всё ещё в той же версии.
#[derive(Debug, Clone)]
pub struct Ready {
    pub(super) prepared: Prepared,
    pub(super) place: Place,
    pub(super) revision: DocumentRevision,
    pub(super) claims: Claims,
    pub(super) foreseen: Foreseen,
    /// Набор ответов, по которому готовили, и нужен ли он был.
    pub(super) knowledge: KnowledgeRevision,
    pub(super) leans_on_answers: bool,
}

impl Ready {
    /// Каким документ станет. Номера созданного ещё ничьи: по этому документу отвечают на пробный прогон.
    pub const fn document(&self) -> &Project {
        self.prepared.document()
    }

    pub const fn change(&self) -> &DocumentChange {
        self.prepared.change()
    }

    /// Версия, поверх которой правка ляжет.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Какие части документа правка занимает.
    pub const fn claims(&self) -> &Claims {
        &self.claims
    }
}

impl Standpoint {
    /// Документ, который видел клиент.
    pub const fn document(&self) -> &Project {
        &self.expected
    }

    pub const fn current(&self) -> &Project {
        &self.current
    }

    pub const fn records(&self) -> &Records {
        &self.records
    }

    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Правит окно: оно видит, на что соглашается, поэтому ему годятся и прошлые ответы служб.
    #[must_use]
    pub fn as_shown(self) -> Self {
        Self {
            certainty: Certainty::AsShown,
            ..self
        }
    }

    fn basis(&self) -> Basis<'_> {
        match self.certainty {
            Certainty::Final => Basis::Final(&self.knowledge),
            Certainty::AsShown => Basis::AsShown(&self.knowledge),
        }
    }

    /// Готовит пакет: `commands` зовёт [`Batch::run`] столько раз, сколько у него команд. На прежней версии пакет исполняют
    /// дважды, поэтому собирать его надо по тому, что в пакете, а не по памяти о прошлом разе. Рассказ о пакете, который
    /// вернулся вместе с правкой, — о той пробе, что ляжет на нынешнюю версию.
    ///
    /// `reads` — на чём клиент построил решение, хотя сама правка этого не трогает: «выключаю X, потому что Y включён».
    pub fn prepare<T, E: From<CommandError>>(
        &self,
        place: Place,
        reads: &[Unit],
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<(Ready, T), Unprepared<E>> {
        let is_fresh = self.expected_revision == self.revision;
        // Обе пробы нумеруют созданное одинаково: иначе их не сравнить, а зерно случайной формулы зависит и от номера.
        let current = &self.current;
        let run = |document: &Project, basis: Basis<'_>| {
            Prepared::numbered(document, place, basis, &commands)
        };
        // Прежнему документу окончательных ответов уже никто не даст, а сравнить его итог всё равно надо.
        let expected = if is_fresh {
            None
        } else {
            let expected = self.expected.numbered_like(current);
            let run = run(&expected, Basis::AsShown(&self.knowledge));
            Some(run.map_err(|halt| Unprepared::Refused(halt.into_cause()))?)
        };
        let proposed = expected.as_ref().map(|(proposed, _)| proposed.document());
        if let Some(proposed) = proposed {
            let claims = proposed.claims_since(&self.expected);
            self.check_writes(proposed, &claims, reads)
                .map_err(Unprepared::Conflict)?;
        }
        let ready = run(current, self.basis());
        let (prepared, told) = match (ready, proposed) {
            (Ok(prepared), _) => prepared,
            // Ответа ещё нет: спор тут ни при чём, и повторить можно той же правкой.
            (Err(Halt::Waits(cause)), _) | (Err(Halt::Refused(cause)), None) => {
                return Err(Unprepared::Refused(cause));
            }
            (Err(Halt::Refused(refusal)), Some(proposed)) => {
                let unit = Unit::of_whole(DocumentObject::Project, place);
                let contested = vec![plain(unit, Cause::Refused)];
                let conflict = self.conflict(proposed, contested);
                return Err(Unprepared::Overtaken { conflict, refusal });
            }
        };
        let claims = prepared.document().claims_since(&self.current);
        if let Some(proposed) = proposed {
            self.check_writes(proposed, &claims, reads)
                .map_err(Unprepared::Conflict)?;
            let now = (prepared.document(), &claims);
            if let Err(conflict) = self.check_same_result((&self.expected, proposed), now) {
                let again = |seen: &Project| {
                    let seen = seen.numbered_like(current);
                    let run = run(&seen, Basis::AsShown(&self.knowledge)).ok();
                    run.map(|(prepared, _)| prepared)
                };
                if !self.is_same_on_new_rows(place.sequence, proposed, now, again) {
                    return Err(Unprepared::Conflict(conflict));
                }
            }
        }
        let foreseen = Foreseen {
            claims: None,
            measured: self.edge.measure(&self.current, prepared.document()),
            is_saved: Some(self.saved.compare(prepared.document())),
        };
        let ready = Ready {
            leans_on_answers: prepared.leans_on_answers(),
            prepared,
            foreseen,
            place,
            revision: self.revision,
            claims,
            knowledge: self.knowledge.revision(),
        };
        Ok((ready, told))
    }

    /// Вышло бы у клиента то же самое, если бы дорожки, которые тем временем завёл другой, у него уже были. Место клипу на
    /// новой дорожке программа выбрала сама, поэтому правка от этого не другая.
    fn is_same_on_new_rows(
        &self,
        sequence: SequenceId,
        proposed: &Project,
        now: (&Project, &Claims),
        again: impl FnOnce(&Project) -> Option<Prepared>,
    ) -> bool {
        let seen = self.expected.with_new_rows_of(sequence, &self.current);
        seen.is_some_and(|seen| {
            again(&seen).is_some_and(|again| {
                proposed.is_laid_like(again.document(), &self.expected, sequence)
                    && self
                        .check_same_result((&seen, again.document()), now)
                        .is_ok()
            })
        })
    }

    /// Условия 1 и 3: ни в занятое, ни в прочитанное никто другой не писал.
    fn check_writes(
        &self,
        proposed: &Project,
        claims: &Claims,
        reads: &[Unit],
    ) -> Result<(), Box<Conflict>> {
        let written = |claims: &Claims| {
            let mut contested = Vec::new();
            for version in self.records.foreign(self.expected_revision, self.author) {
                let written = version.claims().by_object();
                note_contested(&mut contested, claims, (version, &written));
            }
            contested.sort_by_key(|one| one.proposed);
            contested
        };
        let mut contested = written(claims);
        let reads = written(&Claims::reading(reads.iter().copied()));
        contested.extend(reads.into_iter().map(|one| Contested {
            cause: Cause::Read,
            ..one
        }));
        if contested.is_empty() {
            Ok(())
        } else {
            Err(self.conflict(proposed, contested))
        }
    }

    /// Условие 2: на обеих версиях заняты одни и те же части, и значения в них одинаковые. `seen` — версия, которую клиент
    /// видел, и какой её делает правка.
    fn check_same_result(
        &self,
        (seen, proposed): (&Project, &Project),
        (document, claims): (&Project, &Claims),
    ) -> Result<(), Box<Conflict>> {
        let written = |claims: &Claims| -> BTreeSet<Unit> {
            let written = claims.iter().filter(|claim| claim.hold.is_write());
            written.map(|claim| claim.unit).collect()
        };
        let wanted = proposed.claims_since(seen);
        let units = [&wanted, claims].map(written);
        let mut differ: BTreeSet<Unit> = &units[0] ^ &units[1];
        // Разница между итогами — это и чужие правки тоже. Важно только, не задевает ли она написанного.
        let apart = document.claims_since(proposed);
        let is_written = |claim: &&Claim| claim.hold.is_write();
        let touched = claims.disputed_by(&apart).into_iter();
        let touched = touched.filter(|(own, other)| is_written(own) && is_written(other));
        differ.extend(touched.map(|(own, _)| own.unit));
        let mut contested: Vec<Contested> = differ
            .into_iter()
            .map(|unit| plain(unit, Cause::Differs))
            .collect();
        contested.extend(self.newly_crowded((seen, proposed), document));
        if contested.is_empty() {
            Ok(())
        } else {
            Err(self.conflict(proposed, contested))
        }
    }

    /// Клипы, которые правка положила бы на чужие, поставленные туда уже после: своими глазами клиент видел место
    /// свободным.
    fn newly_crowded(
        &self,
        (seen, proposed): (&Project, &Project),
        document: &Project,
    ) -> Vec<Contested> {
        let known = proposed.crowded_since(seen);
        let crowded = document.crowded_since(&self.current).into_iter();
        let crowded = crowded.filter(|pair| !known.contains(pair));
        let contested = crowded.map(|pair| {
            let place = Place::of(pair.sequence);
            let [proposed, current] = pair
                .clips
                .map(|clip| Unit::of_whole(DocumentObject::Clip(clip), place));
            Contested {
                proposed,
                current,
                cause: Cause::Together(Reason::SameSpot),
                written: None,
            }
        });
        contested.collect()
    }

    fn conflict(&self, proposed: &Project, contested: Vec<Contested>) -> Box<Conflict> {
        Box::new(Conflict {
            base: self.expected.clone(),
            current: self.current.clone(),
            proposed: proposed.clone(),
            contested,
        })
    }
}

fn plain(unit: Unit, cause: Cause) -> Contested {
    Contested {
        proposed: unit,
        current: unit,
        cause,
        written: None,
    }
}

impl Unit {
    /// Объект целиком.
    pub const fn of_whole(object: DocumentObject, place: Place) -> Self {
        Self {
            object,
            place,
            part: Part::Whole,
        }
    }
}

/// Готовили к документу, которого больше нет: вышла другая версия, пришли другие ответы или номера созданного заняли.
/// Готовят заново.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outdated;

impl From<NumbersTaken> for Outdated {
    fn from(_: NumbersTaken) -> Self {
        Self
    }
}
