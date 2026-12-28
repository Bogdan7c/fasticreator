//! Сколько документа видно в отказе.
//!
//! Спор показывает его куски: каким было значение, какое сейчас и какого хотели. А рассказывают о нём не один раз: в ответе, в
//! событии, повтору той же просьбы, в списке отказов. К любому из этих разов право могли забрать, поэтому вместе с отказом
//! лежит, сколько в нём видно, и каждый раз это сверяют заново.
use operations::HIDDEN;
use protocol::{Conflict, Refusal, Right, Value, VariantId, Written};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Detail {
    /// Что с чем спорит, но ни одного значения.
    #[default]
    Nothing,
    /// Значения, но без текстов, названий и путей.
    Project,
    Content,
}

impl Detail {
    pub fn allowed(sees: impl Fn(Right) -> bool) -> Self {
        if !sees(Right::ReadProject) {
            Self::Nothing
        } else if sees(Right::ReadContent) {
            Self::Content
        } else {
            Self::Project
        }
    }

    /// Право, которого не хватает, чтобы увидеть больше.
    const fn missing(self) -> Right {
        match self {
            Self::Nothing => Right::ReadProject,
            Self::Project | Self::Content => Right::ReadContent,
        }
    }

    /// Стоит на месте значения, которого показать нельзя: клиент отличает его от «такого не было».
    pub fn hidden(self) -> Value {
        json!({ HIDDEN: self.missing() })
    }
}

/// Что показывает отказ: сколько и из чьих документов.
///
/// Спор двух веток собран из обеих, а место в нём названо одно. Закрыли от клиента любую — значений он больше не увидит.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shown {
    detail: Detail,
    /// Ветки, из документов которых он собран. Пусто — документа в нём нет.
    sources: Vec<VariantId>,
    /// Ветка, которую он называет сам, хотя о ней не спрашивали, и под каким именем в подробностях.
    named: Option<(&'static str, VariantId)>,
}

impl Shown {
    pub fn of(detail: Detail, sources: impl IntoIterator<Item = VariantId>) -> Self {
        Self {
            detail,
            sources: sources.into_iter().collect(),
            named: None,
        }
    }

    /// Документа в отказе нет, а ветку он называет: о закрытой не говорят и того, что она есть.
    pub fn naming(field: &'static str, variant: VariantId) -> Self {
        Self {
            named: Some((field, variant)),
            ..Self::default()
        }
    }

    pub const fn detail(&self) -> Detail {
        self.detail
    }

    /// Сколько из этого видно тому, кому каждая ветка открыта настолько.
    fn within(&self, allowed: impl Fn(VariantId) -> Detail) -> Detail {
        let allowed = self.sources.iter().map(|variant| allowed(*variant));
        allowed.fold(self.detail, Detail::min)
    }

    /// Имя подробности, о которой тому, кому ветки открыты настолько, говорить нельзя.
    fn unspoken(&self, allowed: impl Fn(VariantId) -> Detail) -> Option<&'static str> {
        let named = self
            .named
            .filter(|(_, variant)| allowed(*variant) == Detail::Nothing);
        named.map(|(field, _)| field)
    }
}

/// Отказ вместе с тем, что в нём видно и сколько места он занимает. Составляют его до замка, а дальше копия стоит указателя.
#[derive(Clone, Debug, PartialEq)]
pub struct ToldRefusal {
    pub(crate) refusal: Arc<Refusal>,
    pub(crate) shown: Shown,
    pub(crate) weight: usize,
}

impl From<Refusal> for ToldRefusal {
    fn from(refusal: Refusal) -> Self {
        Self {
            weight: weight_of(&refusal),
            refusal: Arc::new(refusal),
            shown: Shown::default(),
        }
    }
}

impl From<&Refusal> for ToldRefusal {
    fn from(refusal: &Refusal) -> Self {
        refusal.clone().into()
    }
}

impl ToldRefusal {
    pub(crate) fn showing(refusal: Refusal, shown: Shown) -> Self {
        Self {
            shown,
            ..refusal.into()
        }
    }

    /// Тот же отказ для того, кому сейчас видно столько. Значений не копирует: зовут это и под замком.
    pub(crate) fn within(&self, allowed: impl Fn(VariantId) -> Detail) -> Arc<Refusal> {
        seen_within(&self.refusal, &self.shown, allowed)
    }
}

/// `holds` — сколько документа в отказе, `allowed` — сколько каждой ветки видно сейчас.
pub(crate) fn seen_within(
    refusal: &Arc<Refusal>,
    holds: &Shown,
    allowed: impl Fn(VariantId) -> Detail,
) -> Arc<Refusal> {
    let unspoken = holds.unspoken(&allowed);
    let allowed = holds.within(allowed);
    let is_whole = allowed >= holds.detail;
    if is_whole && unspoken.is_none() {
        return Arc::clone(refusal);
    }
    let Refusal {
        code,
        reason,
        command,
        object,
        field,
        details,
        conflicts: _,
        missing_right,
    } = &**refusal;
    let mut details = details.clone();
    if let Some(field) = unspoken {
        details.remove(field);
    }
    Arc::new(Refusal {
        code: *code,
        reason: reason.clone(),
        command: *command,
        object: object.clone(),
        field: field.clone(),
        details,
        conflicts: refusal
            .conflicts
            .iter()
            .map(|one| {
                if is_whole {
                    one.clone()
                } else {
                    concealed(one, allowed)
                }
            })
            .collect(),
        missing_right: *missing_right,
    })
}

fn concealed(conflict: &Conflict, allowed: Detail) -> Conflict {
    let hide = |value: &Option<Value>| value.as_ref().map(|_| allowed.hidden());
    Conflict {
        object: conflict.object.clone(),
        place: conflict.place.clone(),
        part: conflict.part.clone(),
        why: conflict.why,
        rule: conflict.rule.clone(),
        because_of: conflict.because_of.clone(),
        base: hide(&conflict.base),
        current: hide(&conflict.current),
        proposed: hide(&conflict.proposed),
        changed: conflict
            .changed
            .as_ref()
            .map(|own| author_for(own, allowed)),
    }
}

/// Чьей правкой документ стал другим, видно вместе с самим документом.
pub(crate) fn author_for(written: &Written, allowed: Detail) -> Written {
    if allowed > Detail::Nothing {
        return written.clone();
    }
    Written {
        at: written.at,
        by: None,
        operation: None,
    }
}

/// Столько байт текста весят как один названный объект.
const BYTES_IN_UNIT: usize = 64;

/// Доля предела, которую занимает отказ: единица, по единице на спор и всё, что лежит в значениях.
fn weight_of(refusal: &Refusal) -> usize {
    let values = refusal.conflicts.iter().flat_map(|conflict| {
        let values = [&conflict.base, &conflict.current, &conflict.proposed];
        values.into_iter().flatten()
    });
    let values = values.chain(refusal.details.values());
    1 + refusal.conflicts.len() + values.map(weight_of_value).sum::<usize>()
}

pub(crate) fn weight_of_value(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => 0,
        Value::String(text) => text.len() / BYTES_IN_UNIT,
        Value::Array(items) => items.len() + items.iter().map(weight_of_value).sum::<usize>(),
        Value::Object(fields) => fields.len() + fields.values().map(weight_of_value).sum::<usize>(),
    }
}
