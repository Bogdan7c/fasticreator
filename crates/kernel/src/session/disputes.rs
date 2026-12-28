//! Спор словами клиента: о какой части речь, какой она была, какая сейчас и какой её хотели сделать.
use crate::detail::{Detail, Shown, ToldRefusal, author_for};
use document::{
    editor::{Author, Cause, Conflict, Contested},
    model::project::{Project, Reason},
};
use operations::{Content, Unborn, object_name, place_name, unit_name, value_of_unit};
use protocol::{ClientId, Dispute, OperationId, Refusal, RefusalCode, Value, VariantId, Written};
use std::collections::BTreeMap;

/// Глазами кого рассказывают.
#[derive(Clone, Debug)]
pub(super) struct Sight {
    /// Ветка, в которой спорят.
    pub variant: VariantId,
    /// Сколько показать и из чьих документов спор собран.
    pub shown: Shown,
    pub people: BTreeMap<Author, ClientId>,
    /// О скольких частях рассказывать подробно.
    pub most: usize,
}

/// Отказ-спор. Слов `because` хватает, чтобы понять причину, а части рассказывают подробности.
pub(super) fn refusal_of(conflict: &Conflict, sight: &Sight) -> ToldRefusal {
    told_with(Refusal::new(RefusalCode::Conflict), conflict, sight)
}

/// На нынешней версии правку не выполнить. Причина — у неё самой, а спор говорит, что раньше она проходила.
pub(super) fn overtaken(refusal: Refusal, conflict: &Conflict, sight: &Sight) -> ToldRefusal {
    let refusal = Refusal {
        code: RefusalCode::Conflict,
        ..refusal
    };
    told_with(refusal, conflict, sight)
}

fn told_with(refusal: Refusal, conflict: &Conflict, sight: &Sight) -> ToldRefusal {
    // Номера того, что предложенная правка создала, ещё ничьи.
    let unborn = Unborn::beyond(&conflict.current);
    let told = conflict.contested.iter().take(sight.most);
    let conflicts = told.map(|one| describe(one, conflict, sight, &unborn));
    let mut refusal = Refusal {
        conflicts: conflicts.collect(),
        ..refusal
    };
    let untold = conflict.contested.len().saturating_sub(sight.most);
    if untold > 0 {
        refusal = refusal.with("more_conflicts", untold);
    }
    ToldRefusal::showing(unborn.refusal(refusal), sight.shown.clone())
}

fn describe(
    contested: &Contested,
    conflict: &Conflict,
    sight: &Sight,
    unborn: &Unborn,
) -> protocol::Conflict {
    let own = contested.proposed;
    let (why, rule) = match &contested.cause {
        Cause::Written => (Dispute::Written, None),
        Cause::Read => (Dispute::Read, None),
        Cause::Differs => (Dispute::Differs, None),
        Cause::Refused => (Dispute::Impossible, None),
        Cause::Together(Reason::Broken(rule)) => (Dispute::Together, Some(rule.code().to_owned())),
        Cause::Together(Reason::SamePart | Reason::SameSpot) => (Dispute::Together, None),
    };
    let detail = sight.shown.detail();
    let value = |project: &Project| -> Option<Value> {
        let content = match detail {
            // Отказ «не выполнить» говорит обо всём проекте: пересказывать его целиком незачем.
            _ if why == Dispute::Impossible => return None,
            Detail::Nothing => return Some(detail.hidden()),
            Detail::Project => Content::Hidden,
            Detail::Content => Content::Shown,
        };
        value_of_unit(project, own, content, unborn)
    };
    let because_of =
        (contested.current != own).then(|| unit_name(contested.current, sight.variant));
    let changed = contested.written.as_ref().map(|write| {
        let operation = write.operation.as_ref();
        let written = Written {
            at: super::state::told(write.revision),
            by: sight.people.get(&write.author).copied(),
            operation: operation.and_then(|own| OperationId::new(own.as_str()).ok()),
        };
        author_for(&written, detail)
    });
    protocol::Conflict {
        object: object_name(own.object),
        place: place_name(own.place, sight.variant),
        part: unit_name(own, sight.variant).part,
        why,
        rule,
        because_of,
        base: value(&conflict.base),
        current: value(&conflict.current),
        proposed: value(&conflict.proposed),
        changed,
    }
}
