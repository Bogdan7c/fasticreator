//! Роль — именованный набор прав, который надевают на несколько коннекторов и правят в одном месте.
//!
//! Итог по коннектору — его свои выдачи, а по правам, о которых он сам не сказал ничего, — выдачи роли. Своё слово о праве
//! заменяет слово роли целиком, вместе с пределом, местом и сроком: иначе, исчерпав свой предел, программа перешла бы на
//! ролевую выдачу без него. Срок и папки принадлежат коннектору и накладываются на всё, что он получает.
use super::connectors::Connector;
use protocol::{Decision, Grant, Right, Scope};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Имя роли для программы. Человек видит [`Role::name`], и переименование ссылок не рвёт.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RoleId(pub String);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub id: RoleId,
    pub name: String,
    pub grants: Vec<Grant>,
}

/// Что выбирает владелец об одном праве.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightChoice {
    /// Не говорить своего: решает роль, а без роли права нет.
    Usual,
    Deny,
    Ask,
    Allow,
}

impl RightChoice {
    pub const fn decision(self) -> Option<Decision> {
        match self {
            Self::Usual => None,
            Self::Deny => Some(Decision::Deny),
            Self::Ask => Some(Decision::Ask),
            Self::Allow => Some(Decision::Allow),
        }
    }
}

/// Откуда взялось решение о праве.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Сказал владелец об этом коннекторе.
    Own,
    Role(String),
    /// Право на файлы разрешено, но у программы нет ни одной папки, поэтому не действует.
    NeedsFolder,
    /// Никто не называл: права нет.
    NotGiven,
}

/// Решение по одному праву и его причина.
#[derive(Debug, Clone, PartialEq)]
pub struct RightStanding {
    pub right: Right,
    pub decision: Decision,
    pub source: Source,
    /// Выдача, которая решила, с её пределами.
    pub grant: Option<Grant>,
}

/// Роль, которую носит коннектор. `None` — не носит или такой больше нет: тогда от неё ничего и не достаётся.
pub fn worn<'a>(connector: &Connector, roles: &'a [Role]) -> Option<&'a Role> {
    let worn = connector.role.as_ref()?;
    roles.iter().find(|role| role.id == *worn)
}

/// Выдачи, которые получает ядро: свои, а за ними ролевые о том, о чём своих нет. Всё — в сроке коннектора.
pub fn effective(connector: &Connector, roles: &[Role]) -> Vec<Grant> {
    let spoken: BTreeSet<Right> = connector.grants.iter().map(|own| own.right).collect();
    let worn = worn(connector, roles).into_iter();
    let of_role = worn.flat_map(|role| role.grants.iter());
    let of_role = of_role.filter(|grant| !spoken.contains(&grant.right));
    let of_role = of_role.filter_map(|grant| placed(connector, grant));
    let all = own(connector).into_iter();
    all.chain(of_role.map(|grant| bounded(connector, grant)))
        .collect()
}

/// Свои выдачи коннектора в его сроке, без роли: по ним узнают ступень и папки, которые выбрал человек.
pub fn own(connector: &Connector) -> Vec<Grant> {
    let own = connector.grants.iter().cloned();
    own.map(|grant| bounded(connector, grant)).collect()
}

/// Накладывает на выдачу срок коннектора. Запрет не сужают: вышедший срок снял бы его.
fn bounded(connector: &Connector, mut grant: Grant) -> Grant {
    if grant.decision != Decision::Deny {
        let ends = [grant.scope.until, connector.until].into_iter().flatten();
        grant.scope.until = ends.min();
    }
    grant
}

/// Выдача роли на месте того, кто её носит: файлы по ней открыты в его папках. Без единой папки такой выдачи нет вовсе:
/// пустой список значил бы весь диск.
fn placed(connector: &Connector, grant: &Grant) -> Option<Grant> {
    let mut grant = grant.clone();
    let is_unplaced = grant.decision != Decision::Deny
        && needs_folders(grant.right)
        && grant.scope.folders.is_empty();
    if is_unplaced {
        if connector.folders.is_empty() {
            return None;
        }
        grant.scope.folders.clone_from(&connector.folders);
    }
    Some(grant)
}

/// Записывает на сам коннектор срок и папки из его выдач: тогда они действуют и на то, что придёт из роли, и переживают
/// смену своих ответов. Общий срок переезжает целиком; разный у разных строк составили руками, и он остаётся на строках.
/// Папки остаются и на своих строках: пустой список у своей выдачи значит «где угодно», и стирать его там нельзя.
pub fn remember_bounds(connector: &mut Connector) {
    let allowing = |grant: &&Grant| grant.decision != Decision::Deny;
    let mut terms = connector.grants.iter().filter(allowing);
    let term = terms.next().and_then(|grant| grant.scope.until);
    connector.until = term.filter(|_| terms.all(|grant| grant.scope.until == term));
    let file_grants = connector.grants.iter().filter(allowing);
    let file_grants = file_grants.filter(|grant| needs_folders(grant.right));
    let mut folders: Vec<String> = Vec::new();
    for folder in file_grants.flat_map(|grant| &grant.scope.folders) {
        if !folders.contains(folder) {
            folders.push(folder.clone());
        }
    }
    connector.folders = folders;
    for grant in &mut connector.grants {
        if connector.until.is_some() && grant.scope.until == connector.until {
            grant.scope.until = None;
        }
    }
}

/// Меняет папки программы. Свои разрешения на файлы идут за ними, и без единой папки их не остаётся: пустой список
/// открыл бы весь диск.
pub fn move_to(connector: &mut Connector, folders: Vec<String>) {
    connector.grants.retain_mut(|grant| {
        let is_placed = grant.decision != Decision::Deny
            && needs_folders(grant.right)
            && !grant.scope.folders.is_empty();
        if !is_placed {
            return true;
        }
        grant.scope.folders.clone_from(&folders);
        !folders.is_empty()
    });
    connector.folders = folders;
}

/// Что выходит по каждому праву и почему. Вышедшие выдачи не считаются, как и в ядре. Выдачи с пределом по месту здесь
/// названы первыми: что выйдет для конкретного файла или ветки, решает ядро.
pub fn standing(connector: &Connector, roles: &[Role], unix_seconds: u64) -> Vec<RightStanding> {
    let role = worn(connector, roles);
    let composed = effective(connector, roles);
    let is_over = |grant: &Grant| grant.scope.until.is_some_and(|until| unix_seconds >= until);
    let of_right = |right: &Right| {
        let right = *right;
        let named = |grants: &[Grant]| grants.iter().any(|grant| grant.right == right);
        let source = match role {
            _ if named(&connector.grants) => Source::Own,
            Some(role) if named(&role.grants) => Source::Role(role.name.clone()),
            _ => Source::NotGiven,
        };
        let mut of_right = composed.iter().filter(|grant| grant.right == right);
        let first = of_right.clone().next();
        let alive = of_right.find(|grant| !is_over(grant));
        // Названо, но не дошло даже до выдачи — значит, это право на файлы без папки.
        let source = match first {
            None if source != Source::NotGiven => Source::NeedsFolder,
            _ => source,
        };
        RightStanding {
            right,
            decision: alive.map_or(Decision::Deny, |grant| grant.decision),
            source,
            // Вышедшая выдача тоже названа: по ней человеку говорят, что срок кончился.
            grant: alive.or(first).cloned(),
        }
    };
    Right::ALL.iter().map(of_right).collect()
}

/// Права, которые выдают только на папки: без них такое разрешение открыло бы весь диск.
pub const fn needs_folders(right: Right) -> bool {
    matches!(right, Right::ReadFiles | Right::WriteFiles)
}

/// Где открыть файлы тому, кому их разрешают.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Places<'a> {
    /// В этих папках программы. Пусто — разрешить файлы негде.
    Folders(&'a [String]),
    /// Папок не называют: право не о файлах или выдаётся роли, а папки у того, кто её носит.
    NotNamed,
}

/// Меняет в списке выдач то, что сказано об одном праве. «No» запрещает всё и без оговорок, `Usual` убирает своё слово.
/// «Ask» и «Yes» меняют ответ в разрешающих строках и оставляют их пределы и строки-запреты: их владелец выбирал отдельно.
/// Разрешить файлы, когда папок взять негде, нельзя: вернёт `false`.
pub fn choose(
    grants: &mut Vec<Grant>,
    right: Right,
    choice: RightChoice,
    places: Places<'_>,
) -> bool {
    let Some(decision) = choice.decision() else {
        grants.retain(|grant| grant.right != right);
        return true;
    };
    let allows = |grant: &Grant| grant.right == right && grant.decision != Decision::Deny;
    let mut scope = Scope::default();
    if decision != Decision::Deny {
        if grants.iter().any(allows) {
            for grant in grants.iter_mut().filter(|grant| allows(grant)) {
                grant.decision = decision;
            }
            return true;
        }
        if let Places::Folders(folders) = places
            && needs_folders(right)
        {
            if folders.is_empty() {
                return false;
            }
            scope.folders = folders.to_vec();
        }
    }
    let place = grants.iter().position(|grant| grant.right == right);
    grants.retain(|grant| grant.right != right);
    let place = place.unwrap_or(grants.len()).min(grants.len());
    let grant = Grant {
        right,
        decision,
        scope,
    };
    grants.insert(place, grant);
    true
}

/// Права, у которых есть предел по количеству отданных байт.
pub const fn counts_bytes(right: Right) -> bool {
    matches!(
        right,
        Right::ReadFrames | Right::ReadSound | Right::ReadSources
    )
}
