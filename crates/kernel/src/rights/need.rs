//! Что нужно для действия и чем ядро отвечает.
use super::{Questions, RealPath, names::Names};
use crate::{events::Cause, operations::Fingerprint, reasons};
use protocol::{
    ClientId, Decision, OperationId, QuestionId, Refusal, RefusalCode, Right, VariantId,
};
use serde::Serialize;
use std::{hash::Hash, path::Path, sync::Arc, time::Duration};

/// Дело, ради которого спрашивают право: что делают и с чем. Согласие «один раз» достаётся только ему.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deed {
    name: Arc<str>,
    input: Fingerprint,
}

impl Deed {
    /// `name` — действие или чтение по имени, `input` — всё, от чего зависит, что именно сделают.
    pub fn new(name: &str, input: &impl Hash) -> Self {
        Self {
            name: name.into(),
            input: Fingerprint::of_typed(input),
        }
    }

    /// То же, когда вход не умеет в отпечаток сам. В текст он переводится всегда: это слова протокола.
    pub(crate) fn of(name: &str, input: &impl Serialize) -> Self {
        Self::new(name, &serde_json::to_value(input).unwrap_or_default())
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

/// Право вместе с местом, где оно нужно. Неназванное место на ограниченное право не проходит.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub(crate) right: Right,
    pub(crate) variant: Option<VariantId>,
    pub(crate) path: Option<RealPath>,
    pub(crate) bytes: u64,
    pub(crate) operation: Option<OperationId>,
    /// `None` — дело никак не названо: его согласие достаётся только такому же безымянному.
    pub(crate) deed: Option<Deed>,
}

impl Need {
    pub fn new(right: Right) -> Self {
        Self {
            right,
            variant: None,
            path: None,
            bytes: 0,
            operation: None,
            deed: None,
        }
    }

    /// Ради какого дела: владельцу называют его, а не только право.
    pub fn for_deed(mut self, deed: &Deed) -> Self {
        self.deed = Some(deed.clone());
        self
    }

    pub(crate) fn has_same_deed(&self, other: &Self) -> bool {
        self.deed == other.deed
    }

    pub fn in_variant(mut self, variant: VariantId) -> Self {
        self.variant = Some(variant);
        self
    }

    pub fn at(mut self, path: RealPath) -> Self {
        self.path = Some(path);
        self
    }

    /// Назовут ли потом файл: пока права спрашивают вообще, его ещё нет.
    pub(crate) const fn may_name_a_file(&self) -> bool {
        self.variant.is_some() || names_a_place(self.right)
    }

    /// Сколько байт уйдёт клиенту.
    pub fn sending(mut self, bytes: u64) -> Self {
        self.bytes = bytes;
        self
    }

    /// Ради какой операции: её назовут события и журнал.
    pub fn for_operation(mut self, operation: OperationId) -> Self {
        self.operation = Some(operation);
        self
    }

    pub(crate) fn cause(&self, client: ClientId) -> Cause {
        Cause {
            client: Some(client),
            operation: self.operation.clone(),
        }
    }

    /// То же самое действие, когда байты уже посчитаны.
    pub(crate) fn already_sent(&self) -> Self {
        Self {
            bytes: 0,
            ..self.clone()
        }
    }

    /// Годится ли ответ на такой вопрос для этого действия.
    pub(crate) fn is_answered_by(&self, asked: &Self) -> bool {
        self.right == asked.right
            && self.variant == asked.variant
            && self.path == asked.path
            && self.bytes <= asked.bytes
    }
}

/// Право, которое всегда выдают на место: на папки.
pub const fn names_a_place(right: Right) -> bool {
    matches!(right, Right::ReadFiles | Right::WriteFiles)
}

/// Почему решено именно так. Среди неподошедших выдач называется самая близкая: она подскажет, чего не
/// хватило.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Because {
    /// Такого права не выдавали.
    NotGranted,
    OtherVariant,
    /// Номер ветки тот же, а проект другой.
    OtherProject,
    OutsideFolders,
    /// Право на файлы, а у программы нет ни одной папки.
    NeedsFolder,
    /// Право ограничено местом, а место в запросе не названо.
    PlaceNotNamed,
    /// Папку выдачи не прочесть: что ею прикрыто, неизвестно.
    FolderUnreadable,
    Expired,
    BytesSpent,
    /// Владелец запретил прямо.
    Denied,
    /// Владелец просил спрашивать.
    MustAsk,
    /// Владелец ответил на вопрос.
    OwnerAnswered,
    /// Владелец разрешил этому подключению, пока оно не отключится.
    AllowedWhileHere,
    /// Владелец урезал это самое подключение.
    ClientLimited,
    Granted,
}

impl Because {
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotGranted => reasons::NOT_GRANTED,
            Self::OtherVariant => reasons::OTHER_VARIANT,
            Self::OtherProject => reasons::OTHER_PROJECT,
            Self::OutsideFolders => reasons::OUTSIDE_FOLDERS,
            Self::NeedsFolder => reasons::NEEDS_FOLDER,
            Self::PlaceNotNamed => reasons::PLACE_NOT_NAMED,
            Self::FolderUnreadable => reasons::FOLDER_UNREADABLE,
            Self::Expired => reasons::EXPIRED,
            Self::BytesSpent => reasons::BYTES_SPENT,
            Self::Denied => reasons::DENIED,
            Self::MustAsk => reasons::OWNER_ASKED,
            Self::OwnerAnswered => "right.owner_answered",
            Self::AllowedWhileHere => "right.allowed_while_here",
            Self::ClientLimited => reasons::CLIENT_LIMITED,
            Self::Granted => "right.granted",
        }
    }
}

/// Решение и его причина: то же самое показывают в настройках.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub decision: Decision,
    pub because: Because,
    /// Которая выдача решила, с нуля. `None` — ни одна не подошла.
    pub grant: Option<usize>,
}

impl Verdict {
    pub(crate) fn refusal(self, need: &Need) -> Refusal {
        forbidden(need, self.because.name())
    }
}

pub(crate) fn forbidden(need: &Need, reason: &str) -> Refusal {
    Refusal {
        missing_right: Some(need.right),
        ..Refusal::new(RefusalCode::Forbidden).because(reason)
    }
}

/// Действие проверено. При публикации его показывают ядру ещё раз: права могли отозвать.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "при публикации право сверяют ещё раз: Hub::confirm"]
pub struct Permit {
    pub(crate) client: ClientId,
    pub(crate) need: Need,
    pub(crate) basis: Basis,
    /// В каком проекте: видео выводят по своему снимку и тогда, когда открыт уже другой.
    pub(crate) given_in: Names,
    /// Разрешения, без которых это ничего не стоит: вывести фильм мало, нужно ещё право на папку.
    pub(crate) also: Vec<Self>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Basis {
    Grant,
    /// Ответ «один раз»: дело получило его целиком и держится, пока о таком спрашивают, но не после запрета.
    Answer,
    /// Ответ на срок: вышел срок или ответ забыт — дело кончается, как от отобранного права.
    Lasting(QuestionId),
}

impl Permit {
    /// Одно разрешение из нескольких: отозвали любое — кончились все. `None` — прав дело не требовало.
    pub(crate) fn of_all(permits: Vec<Self>) -> Option<Self> {
        let mut permits = permits.into_iter();
        let mut first = permits.next()?;
        first.also.extend(permits);
        Some(first)
    }

    pub fn client(&self) -> ClientId {
        self.client
    }

    /// Право, которое держалось на ответе владельца, а ответа больше нет.
    pub(crate) fn lapsed(&self, answers: &Questions, now: Duration) -> Option<&Need> {
        let is_gone = matches!(self.basis, Basis::Lasting(id) if !answers.stands(id, now));
        let also = || self.also.iter().find_map(|also| also.lapsed(answers, now));
        is_gone.then_some(&self.need).or_else(also)
    }

    /// Всё, на что оно выдано.
    pub(crate) fn needs(&self) -> Vec<Need> {
        let also = self.also.iter().flat_map(Self::needs);
        std::iter::once(self.need.clone()).chain(also).collect()
    }

    /// Выдано ли оно на этот самый файл. Сравнивают буквы: куда путь ведёт, узнали, когда разрешение выдавали.
    pub(crate) fn is_for_file(&self, right: Right, path: &Path) -> bool {
        let own = &self.need;
        let is_own =
            own.right == right && own.path.as_ref().is_some_and(|own| own.as_path() == path);
        is_own || self.also.iter().any(|also| also.is_for_file(right, path))
    }

    /// То ли это право, какая бы операция его ни просила.
    pub(crate) fn is_for(&self, need: &Need) -> bool {
        need.is_answered_by(&self.need) || self.also.iter().any(|also| also.is_for(need))
    }
}
