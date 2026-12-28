//! Работа из ветки входит в документ: вся или выбранная часть.
//!
//! Ветка помнит, от чего она выросла, — своё начало. Выбранную часть её работы сводят с документом обычным трёхсторонним
//! слиянием: начало, нынешний документ и начало с выбранной частью. Поменял то же самое кто-то ещё — это спор, и документ
//! остаётся прежним: чужая правка молча не затирается никогда. Уступает она, только если человек назвал этот спор и решил его.
//!
//! Принятое становится частью начала ветки: дальше ветка отличается от документа только тем, чего ещё не приняли.
use super::{
    CommandError,
    aside::{Ready, Standpoint},
    batch::ensure_sound,
    conflict::{Conflict, Contested},
    foreseen::Foreseen,
    outcome::DocumentChange,
    publish::Prepared,
    versions::LastWrite,
};
use crate::model::{
    difference::DocumentObject,
    dispute::Unit,
    labour,
    project::{CannotChoose, Choice, Chosen, Pick, Place, Project, Pulled, Sides, Yielded},
};

/// Чужая работа: откуда она выросла, к чему пришла и какую её часть берут.
#[derive(Debug, Clone)]
pub struct Work {
    pub base: Project,
    pub head: Project,
    pub choice: Choice,
    /// Споры, решённые в пользу этой работы: части, как их назвало сравнение. Сам документ споров не решает.
    pub prevails: Vec<Pick>,
}

/// Работа, которую осталось выпустить.
#[derive(Debug, Clone)]
pub struct Acceptance {
    pub ready: Ready,
    /// От чего работа отсчитывается, когда её часть уже принята.
    pub base: Project,
    pub taken: Vec<Unit>,
    /// Взято сверх названного: без этого названное не живёт.
    pub pulled: Vec<Pulled>,
    /// Брать это разрешали, но таким, как в работе, оно не стало: без оставленного не живёт или документ поправил его сам.
    pub left: Vec<Pulled>,
    /// Что в документе уступило, потому что спор решили в пользу работы.
    pub overruled: Vec<Unit>,
}

/// Почему работу не принять.
#[derive(Debug, Clone, PartialEq)]
pub enum NotAccepted {
    /// Такую часть отдельно не взять.
    Cannot(CannotChoose),
    /// Туда же писал кто-то ещё, или вместе обе работы ломают документ.
    Conflict(Box<Conflict>),
    /// Документ вышел неверным.
    Refused(CommandError),
}

/// Дорожка ушла в работе вместе с последним клипом, а документ её оставил: тем временем её настроили. Взять уход не вышло, и
/// об этом говорят.
fn with_kept_tracks(chosen: Chosen, document: &Project) -> Chosen {
    let is_kept = |unit: &Unit| match unit.object {
        DocumentObject::Track(track) => {
            chosen.document.track_anywhere(track).is_none()
                && document.track_anywhere(track).is_some()
        }
        _ => false,
    };
    let kept: Vec<Unit> = chosen.taken.iter().copied().filter(is_kept).collect();
    if kept.is_empty() {
        return chosen;
    }
    let mut chosen = chosen;
    chosen.taken.retain(|unit| !kept.contains(unit));
    chosen.pulled.retain(|own| !kept.contains(&own.unit));
    let left = kept.into_iter().map(|unit| Pulled { unit, with: None });
    chosen.left.extend(left);
    chosen.left.sort_unstable();
    chosen
}

impl Standpoint {
    /// Сводит работу с документом. Подписи и версии у итога ещё нет: их даст выпуск.
    pub fn accept(&self, work: &Work) -> Result<Acceptance, NotAccepted> {
        labour::note();
        let knowledge = &self.knowledge;
        let sides = Sides {
            base: &work.base,
            ours: &self.current,
            theirs: &work.head,
        };
        let base = sides.agreed_base(knowledge);
        let base = base.unwrap_or_else(|| work.base.clone());
        let chosen = base.choose(&work.head, &work.choice, knowledge);
        let chosen = chosen.map_err(NotAccepted::Cannot)?;
        let sides = Sides {
            base: &base,
            ours: &self.current,
            theirs: &chosen.document,
        };
        let merged = sides.merge_yielding(&work.prevails, knowledge);
        let Yielded {
            document,
            overruled,
        } = merged.map_err(|disputes| {
            let contested = disputes.iter().map(|dispute| {
                let written = match self.records.last_write(dispute.ours) {
                    LastWrite::Known(write) => Some(write),
                    LastWrite::NotSince(_) => None,
                };
                Contested::of(dispute, written)
            });
            NotAccepted::Conflict(Box::new(Conflict {
                base: base.clone(),
                current: self.current.clone(),
                proposed: chosen.document.clone(),
                contested: contested.collect(),
            }))
        })?;
        ensure_sound(&document, &self.current).map_err(NotAccepted::Refused)?;
        let chosen = with_kept_tracks(chosen, &document);
        let prepared = Prepared::joined(document, DocumentChange::WorkAccepted);
        Ok(Acceptance {
            ready: self.joined(prepared, Place::MAIN),
            base: chosen.document,
            taken: chosen.taken,
            pulled: chosen.pulled,
            left: chosen.left,
            overruled,
        })
    }

    /// Готовая правка, итог которой собрали сведением документов, а не командами.
    pub(super) fn joined(&self, prepared: Prepared, place: Place) -> Ready {
        Ready {
            claims: prepared.document().claims_since(&self.current),
            foreseen: Foreseen {
                claims: None,
                measured: self.edge.measure(&self.current, prepared.document()),
                is_saved: Some(self.saved.compare(prepared.document())),
            },
            leans_on_answers: false,
            prepared,
            place,
            revision: self.revision,
            knowledge: self.knowledge.revision(),
        }
    }
}
