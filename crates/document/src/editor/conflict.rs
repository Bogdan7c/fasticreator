//! Спор: правку не приняли, потому что документ тем временем изменил кто-то другой.
use super::versions::Write;
use crate::model::{
    dispute::Unit,
    project::{Dispute, Project, Reason},
};
use std::fmt;

/// Правка, которая задела чужую работу. Документ остался прежним.
///
/// Значений здесь нет: каким объект был, каким стал и каким его хотели сделать, читают по имени части в трёх снимках. Снимки
/// держат неизменённое вместе и стоят нескольких указателей.
#[derive(Clone, PartialEq)]
pub struct Conflict {
    /// Документ, от которого правку делали.
    pub base: Project,
    /// Нынешний.
    pub current: Project,
    /// Каким его хотели сделать.
    pub proposed: Project,
    /// Споры по порядку объектов. Пустым список не бывает.
    pub contested: Vec<Contested>,
}

/// Снимки в сообщение не печатают: каждый — целый проект.
impl fmt::Debug for Conflict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.contested.fmt(formatter)
    }
}

/// Один спор.
#[derive(Debug, Clone, PartialEq)]
pub struct Contested {
    /// Что занимает правка.
    pub proposed: Unit,
    /// Из-за чего она не проходит: чаще всего то же самое, а бывает, и хозяин объекта или его сосед.
    pub current: Unit,
    pub cause: Cause,
    /// Кто и в какой версии это записал. `None` — виновата не одна запись, а то, что из неё вышло.
    pub written: Option<Write>,
}

/// Почему правка не проходит.
#[derive(Debug, Clone, PartialEq)]
pub enum Cause {
    /// Другой писал туда же, даже если вернул прежнее.
    Written,
    /// Другой изменил то, на чём клиент построил своё решение.
    Read,
    /// На нынешнем документе та же правка сделала бы не то, что на прежнем.
    Differs,
    /// На нынешнем документе её не выполнить. Причина — у того, кто готовил правку.
    Refused,
    /// Сошлись бы обе, но вместе нарушили бы правило или заняли одно место.
    Together(Reason),
}

impl Contested {
    pub(super) fn of(dispute: &Dispute, written: Option<Write>) -> Self {
        Self {
            proposed: dispute.theirs,
            current: dispute.ours,
            cause: match dispute.reason {
                Reason::SamePart => Cause::Written,
                together => Cause::Together(together),
            },
            written,
        }
    }
}

/// Дописывает спор. О каждой своей части помнят самый поздний.
pub(super) fn note_latest(contested: &mut Vec<Contested>, next: Contested) {
    let mut known = contested.iter_mut();
    match known.find(|one| one.proposed == next.proposed) {
        Some(known) => *known = next,
        None => contested.push(next),
    }
}
