//! Одно решение о правах. Всё, что спрашивает «можно ли», спрашивает здесь: просьба, чтение, подписка, аренда, работа, снимок
//! состояния, список выдач, карточка окна и командная строка. Порядок сложения — таблица в `docs/core/contracts.md`, §8; она же
//! проверяется перебором всех сочетаний (`rights/tests.rs`).
use super::{
    Basis, Because, Need, Origin, Permit, Personal, Questions, Rights, Spending, Verdict,
    entry::{Entry, Fit, Folders},
    forbidden,
    names::Names,
    need::names_a_place,
    path::RealPath,
};
use crate::{reasons, time::Now};
use protocol::{ClientRule, Decision, Grant, Refusal, Right, Scope, VariantId};
use std::collections::BTreeSet;

/// Права коннектора вместе с решениями об одном его клиенте: всё, что о клиенте решают, решают по этой паре.
#[derive(Clone, Copy)]
pub(crate) struct Effective<'a> {
    pub rights: &'a Rights,
    pub personal: &'a Personal,
}

/// Действующая строка: то, что человек прочтёт в списке своих прав.
struct Row<'a> {
    grant: Grant,
    because: Because,
    /// `None` — разрешение «пока не отключится» на право, о котором у программы не сказано ничего.
    entry: Option<&'a Entry>,
}

/// Ответ ядра об одном праве целиком: для карточки окна и командной строки.
#[derive(Clone, Debug, PartialEq)]
pub struct Ruling {
    pub right: Right,
    /// Есть ли право хоть где-то. Где именно и где нет, говорят `grants`.
    pub decision: Decision,
    pub because: Because,
    /// Чья строка решила. `None` — о праве не сказано ничего.
    pub origin: Option<Origin>,
    /// Действующие строки по порядку: область (папки, ветки, проект), срок, предел.
    pub grants: Vec<Grant>,
    /// Сколько байт ещё можно отдать по решившей строке. `None` — без предела.
    pub bytes_left: Option<u64>,
    /// Поднимет ли это разрешение «пока не отключится».
    pub can_be_lifted: bool,
}

impl<'a> Effective<'a> {
    /// Ответ на просьбу о названном месте.
    pub fn judge(&self, need: &Need, unix_seconds: u64, spent: &Spending) -> Verdict {
        self.judge_in(&self.rights.here, need, unix_seconds, spent)
    }

    /// `here` — проект, о ветках которого речь.
    fn judge_in(&self, here: &Names, need: &Need, unix_seconds: u64, spent: &Spending) -> Verdict {
        let refused = |because| Verdict {
            decision: Decision::Deny,
            because,
            grant: None,
        };
        // Общий срок коннектора выше всего остального.
        if self.rights.is_over(unix_seconds) {
            return refused(Because::Expired);
        }
        let mut closest = Because::NotGranted;
        let mut is_spoken_of = false;
        for (index, entry) in self.rights.entries.iter().enumerate() {
            if entry.grant.right != need.right {
                continue;
            }
            is_spoken_of = true;
            let written = entry.grant.decision;
            // Поднимают только то, что подошло наверняка: разрешить «пока он здесь» не значит расширить область.
            let may_lift = match entry.fit(need, here, unix_seconds, spent) {
                Fit::Yes => true,
                Fit::Unnamed if written != Decision::Allow => false,
                Fit::Unreadable if written != Decision::Allow => {
                    return refused(Because::FolderUnreadable);
                }
                Fit::Unnamed => {
                    closest = closest.max(Because::PlaceNotNamed);
                    continue;
                }
                Fit::Unreadable => {
                    closest = closest.max(Because::FolderUnreadable);
                    continue;
                }
                Fit::No(why) => {
                    closest = closest.max(why);
                    continue;
                }
            };
            let (decision, because) = self.ruled(need.right, written, may_lift);
            return Verdict {
                decision,
                because,
                grant: (because != Because::ClientLimited).then_some(index),
            };
        }
        if !is_spoken_of && self.gives_what_was_not_given(need.right) {
            return Verdict {
                decision: Decision::Allow,
                because: Because::AllowedWhileHere,
                grant: None,
            };
        }
        refused(closest)
    }

    /// Что выходит из слова коннектора после решения о самом клиенте.
    fn ruled(&self, right: Right, written: Decision, may_lift: bool) -> (Decision, Because) {
        match self.personal.rule(right) {
            ClientRule::Deny if written != Decision::Deny => {
                (Decision::Deny, Because::ClientLimited)
            }
            ClientRule::Ask if written == Decision::Allow => (Decision::Ask, Because::MustAsk),
            // Прав на файлы без папок не бывает: запрещённое на файлы разрешение клиенту не открывает.
            ClientRule::AllowWhileHere
                if may_lift
                    && (written == Decision::Ask
                        || (written == Decision::Deny && !names_a_place(right))) =>
            {
                (Decision::Allow, Because::AllowedWhileHere)
            }
            _ => (written, because_of(written)),
        }
    }

    fn gives_what_was_not_given(&self, right: Right) -> bool {
        self.personal.rule(right) == ClientRule::AllowWhileHere && !names_a_place(right)
    }

    /// Держится ли ещё разрешение дела: права коннектора и те ответы владельца на срок, на которых оно стоит. Это одна проверка
    /// на все дороги, и время в ней нынешнее.
    pub fn holds(&self, permit: &Permit, answers: &Questions, now: Now) -> Result<(), Refusal> {
        self.honours(permit, now.unix_seconds)?;
        let lapsed = permit.lapsed(answers, now.running);
        lapsed.map_or(Ok(()), |need| Err(forbidden(need, reasons::EXPIRED)))
    }

    /// Действует ли ещё выданное разрешение по правам коннектора. Байты посчитаны при выдаче и второй раз не считаются.
    pub fn honours(&self, permit: &Permit, unix_seconds: u64) -> Result<(), Refusal> {
        let need = permit.need.already_sent();
        let verdict = self.judge_in(&permit.given_in, &need, unix_seconds, &Spending::default());
        match (verdict.decision, permit.basis) {
            (Decision::Allow, _) | (Decision::Ask, Basis::Answer | Basis::Lasting(_)) => {}
            _ => return Err(verdict.refusal(&need)),
        }
        let mut also = permit.also.iter();
        also.try_for_each(|permit| self.honours(permit, unix_seconds))
    }

    /// Действующие строки этого права по порядку.
    fn rows(&self, right: Right, unix_seconds: u64) -> Vec<Row<'a>> {
        if self.rights.is_over(unix_seconds) {
            return Vec::new();
        }
        let mut is_spoken_of = false;
        let mut rows = Vec::new();
        for entry in self
            .rights
            .entries
            .iter()
            .filter(|own| own.grant.right == right)
        {
            is_spoken_of = true;
            if let Some(row) = self.row(entry, unix_seconds)
                && !is_hidden(&rows, &row)
            {
                rows.push(row);
            }
        }
        if !is_spoken_of && self.gives_what_was_not_given(right) {
            let scope = Scope {
                until: self.rights.until,
                ..Scope::default()
            };
            rows.push(Row {
                grant: Grant {
                    right,
                    decision: Decision::Allow,
                    scope,
                },
                because: Because::AllowedWhileHere,
                entry: None,
            });
        }
        rows
    }

    fn row(&self, entry: &'a Entry, unix_seconds: u64) -> Option<Row<'a>> {
        if entry.is_expired(unix_seconds) || !self.rights.here.are_meant_somewhere_by(&entry.grant)
        {
            return None;
        }
        let mut grant = entry.grant.clone();
        let mut written = grant.decision;
        match &entry.folders {
            Folders::Anywhere => {}
            Folders::Nowhere => return None,
            Folders::Inside(places) => {
                let folders = places.known.iter().map(|own| own.1.clone());
                grant.scope.folders = folders.collect();
                if places.known.is_empty() {
                    // Ни одной папки не прочесть: разрешение не открывает ничего, а вопрос и запрет закрывают всё.
                    if written == Decision::Allow || !places.some_unreadable {
                        return None;
                    }
                    written = Decision::Deny;
                }
            }
        }
        let (decision, because) = self.ruled(grant.right, written, true);
        // Урезанное подключению не показывают вовсе: это не запрет программы, а отсутствие права у него.
        if because == Because::ClientLimited {
            return None;
        }
        grant.decision = decision;
        if decision != Decision::Deny {
            let ends = [grant.scope.until, self.rights.until].into_iter().flatten();
            grant.scope.until = ends.min();
        }
        Some(Row {
            grant,
            because,
            entry: Some(entry),
        })
    }

    /// Выдачи, какими их видит сам клиент и владелец: уже со сроком, местом и решениями о нём.
    pub fn grants(&self, unix_seconds: u64) -> Vec<Grant> {
        // Права идут в том порядке, в каком их записали: дальше — то, о чём выдач нет.
        let written = self.rights.entries.iter().map(|own| own.grant.right);
        let mut listed = BTreeSet::new();
        let rights = written
            .chain(Right::ALL.iter().copied())
            .filter(move |right| listed.insert(*right));
        let rows = rights.flat_map(|right| self.rows(right, unix_seconds));
        rows.map(|row| row.grant).collect()
    }

    /// Есть ли право хоть где-то. Годится только для вестей без подробностей: место не названо, и к чему они относятся,
    /// неизвестно.
    pub fn allows_somewhere(&self, right: Right, unix_seconds: u64) -> bool {
        let rows = self.rows(right, unix_seconds);
        rows.iter().any(|row| row.grant.decision == Decision::Allow)
    }

    /// Открывает ли право хоть что-нибудь в этой папке или спросит об этом. Решает то же, что и просьба: строки по порядку, первая
    /// подошедшая.
    ///
    /// Всю папку перебирать незачем: где строки начинают или перестают действовать, видно по их папкам. Поэтому смотрят саму папку
    /// и каждую папку строк внутри неё — у любого файла внутри те же строки, что у ближайшей из них над ним.
    pub fn opens_in(&self, right: Right, folder: &RealPath, unix_seconds: u64) -> bool {
        let rows = self.rows(right, unix_seconds);
        let inner = rows.iter().filter_map(places_of).flatten();
        let inner = inner.map(|own| &own.0).filter(|own| own.is_inside(folder));
        let mut places = std::iter::once(folder).chain(inner);
        places.any(|place| is_open_at(&rows, place))
    }

    /// Ответ об одном праве целиком.
    pub fn ruling(&self, right: Right, unix_seconds: u64, spent: &Spending) -> Ruling {
        let rows = self.rows(right, unix_seconds);
        let is_used_up = |row: &&Row<'_>| row.entry.is_some_and(|own| own.is_used_up(spent));
        // Право есть, если его открывает хоть одна строка, до которой доходит очередь; иначе спрашивают, если хоть одна спросит.
        let strongest = [Decision::Allow, Decision::Ask, Decision::Deny];
        let deciding = strongest.iter().find_map(|wanted| {
            let mut live = rows.iter().filter(|row| !is_used_up(row));
            live.find(|row| row.grant.decision == *wanted)
        });
        let (decision, because, entry) = match deciding {
            Some(row) => (row.grant.decision, row.because, row.entry),
            None => match rows.iter().find(is_used_up) {
                Some(row) => (Decision::Deny, Because::BytesSpent, row.entry),
                None => {
                    let why = self.why_nothing(right, unix_seconds);
                    (Decision::Deny, why, None)
                }
            },
        };
        let spoken = || {
            let mut entries = self.rights.entries.iter();
            entries.find(|own| own.grant.right == right)
        };
        let origin = entry.or_else(spoken).map(|own| own.origin);
        let bytes_left = entry.and_then(|own| own.bytes_left(spent));
        let can_be_lifted =
            decision != Decision::Allow && self.would_open(right, unix_seconds, spent);
        Ruling {
            right,
            decision,
            because,
            origin,
            grants: rows.into_iter().map(|row| row.grant).collect(),
            bytes_left,
            can_be_lifted,
        }
    }

    /// Откроет ли право разрешение этому подключению, пока оно не отключится.
    fn would_open(&self, right: Right, unix_seconds: u64, spent: &Spending) -> bool {
        let mut personal = self.personal.clone();
        personal.set(right, ClientRule::AllowWhileHere);
        let lifted = Effective {
            rights: self.rights,
            personal: &personal,
        };
        let rows = lifted.rows(right, unix_seconds);
        rows.iter().any(|row| {
            row.grant.decision == Decision::Allow
                && !row.entry.is_some_and(|own| own.is_used_up(spent))
        })
    }

    /// Почему по праву нет ни одной действующей строки.
    fn why_nothing(&self, right: Right, unix_seconds: u64) -> Because {
        if self.rights.is_over(unix_seconds) {
            return Because::Expired;
        }
        let of_right = self
            .rights
            .entries
            .iter()
            .filter(|own| own.grant.right == right);
        let why = of_right.map(|entry| match &entry.folders {
            _ if entry.is_expired(unix_seconds) => Because::Expired,
            _ if !self.rights.here.are_meant_somewhere_by(&entry.grant) => Because::OtherProject,
            Folders::Nowhere => Because::NeedsFolder,
            Folders::Inside(places) if places.known.is_empty() && places.some_unreadable => {
                Because::FolderUnreadable
            }
            Folders::Inside(places) if places.known.is_empty() => Because::OutsideFolders,
            // Строка на месте, а в списке её нет: убрало урезание подключения.
            _ => Because::ClientLimited,
        });
        why.max().unwrap_or(Because::NotGranted)
    }
}

/// Папки строки. `None` — строка говорит обо всех местах.
fn places_of<'r>(row: &'r Row<'_>) -> Option<&'r [(RealPath, String)]> {
    match row.entry.map(|own| &own.folders) {
        Some(Folders::Inside(places)) => Some(&places.known),
        _ => None,
    }
}

/// Что скажут строки о самом этом месте: разрешено или спросят.
fn is_open_at(rows: &[Row<'_>], place: &RealPath) -> bool {
    for row in rows {
        let covers =
            places_of(row).is_none_or(|known| known.iter().any(|own| place.is_inside(&own.0)));
        if covers {
            return row.grant.decision != Decision::Deny;
        }
        // Вопрос и запрет с непрочитанной папкой закрывают всё, что мимо прочитанных.
        if row.entry.is_some_and(Entry::closes_the_rest) {
            return false;
        }
    }
    false
}

/// Заслонена ли строка теми, что выше: тогда до неё очередь не дойдёт ни при какой просьбе. Заслонять её могут и несколько строк
/// вместе — каждая свою ветку или свою папку.
fn is_hidden(above: &[Row<'_>], row: &Row<'_>) -> bool {
    let variants = &row.grant.scope.variants;
    // Строка о всех ветках или о всяком месте делится на один кусок «всё».
    let variants: Vec<Option<VariantId>> = match variants.as_slice() {
        [] => vec![None],
        named => named.iter().copied().map(Some).collect(),
    };
    let folders: Vec<Option<&RealPath>> = match row.entry.map(|own| &own.folders) {
        Some(Folders::Inside(places)) if !places.known.is_empty() => {
            places.known.iter().map(|own| Some(&own.0)).collect()
        }
        _ => vec![None],
    };
    variants.iter().all(|variant| {
        folders.iter().all(|folder| {
            let piece = Piece {
                variant: *variant,
                folder: *folder,
            };
            above.iter().any(|own| covers(own, row, &piece))
        })
    })
}

/// Часть того, о чём говорит строка: одна ветка и одна папка. `None` — все.
struct Piece<'a> {
    variant: Option<VariantId>,
    folder: Option<&'a RealPath>,
}

/// Заслоняет ли строка выше этот кусок строки ниже.
fn covers(above: &Row<'_>, below: &Row<'_>, piece: &Piece<'_>) -> bool {
    let outer = &above.grant.scope;
    // Кончившиеся байты снимают строку, и тогда решают те, что ниже.
    if outer.most_bytes.is_some() && above.grant.decision != Decision::Deny {
        return false;
    }
    let is_of_variant = outer.variants.is_empty()
        || piece
            .variant
            .is_some_and(|variant| outer.variants.contains(&variant));
    // Без папок строка говорит обо всех местах.
    let is_everywhere = outer.folders.is_empty() || above.entry.is_some_and(Entry::closes_the_rest);
    let holds = || {
        let Some(Folders::Inside(places)) = above.entry.map(|own| &own.folders) else {
            return false;
        };
        match piece.folder {
            Some(folder) => places.known.iter().any(|own| folder.is_inside(&own.0)),
            // У строки ниже прочитанных папок нет вовсе: открыть ей нечего.
            None => matches!(
                below.entry.map(|own| &own.folders),
                Some(Folders::Inside(places)) if places.known.is_empty()
            ),
        }
    };
    is_of_variant && (is_everywhere || holds())
}

const fn because_of(decision: Decision) -> Because {
    match decision {
        Decision::Allow => Because::Granted,
        Decision::Ask => Because::MustAsk,
        Decision::Deny => Because::Denied,
    }
}
