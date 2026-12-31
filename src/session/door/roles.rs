//! Роль — именованный набор прав, который надевают на несколько коннекторов и правят в одном месте.
//!
//! Итог по коннектору — его свои выдачи, а за ними выдачи роли. Ядро читает их сверху вниз и берёт первую подошедшую,
//! поэтому своё решение владельца о коннекторе перекрывает роль, а о чём он не сказал, решает она.
use super::connectors::Connector;
use protocol::{Decision, Grant, Right, Scope};
use serde::{Deserialize, Serialize};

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

/// Выдачи, которые получает ядро: свои, а за ними ролевые.
pub fn effective(connector: &Connector, roles: &[Role]) -> Vec<Grant> {
    let worn = worn(connector, roles).into_iter();
    let of_role = worn.flat_map(|role| role.grants.iter());
    connector.grants.iter().chain(of_role).cloned().collect()
}

/// Что выходит по каждому праву и почему. Вышедшие выдачи не считаются, как и в ядре. Выдачи с пределом по месту здесь
/// названы первыми: что выйдет для конкретного файла или ветки, решает ядро.
pub fn standing(connector: &Connector, roles: &[Role], unix_seconds: u64) -> Vec<RightStanding> {
    let role = worn(connector, roles);
    let first_of = |grants: &[Grant], right: Right| {
        let alive = |grant: &&Grant| {
            let is_over = grant.scope.until.is_some_and(|until| unix_seconds >= until);
            grant.right == right && !is_over
        };
        grants.iter().find(alive).cloned()
    };
    let of_right = |right: &Right| {
        let right = *right;
        let own = first_of(&connector.grants, right).map(|grant| (grant, Source::Own));
        let of_role = || {
            let role = role?;
            let grant = first_of(&role.grants, right)?;
            Some((grant, Source::Role(role.name.clone())))
        };
        let (grant, source) = match own.or_else(of_role) {
            Some((grant, source)) => (Some(grant), source),
            None => (None, Source::NotGiven),
        };
        RightStanding {
            right,
            decision: grant
                .as_ref()
                .map_or(Decision::Deny, |grant| grant.decision),
            source,
            grant,
        }
    };
    Right::ALL.iter().map(of_right).collect()
}

/// Права, которые выдают только на папки: без них такое разрешение открыло бы весь диск.
pub const fn needs_folders(right: Right) -> bool {
    matches!(right, Right::ReadFiles | Right::WriteFiles)
}

/// Меняет в списке выдач то, что сказано об одном праве. Пределы прежней выдачи остаются при нём: срок, папки, ветки и
/// байты владелец выбирал отдельно. `Usual` убирает своё слово. Разрешить файлы без папок нельзя: вернёт `false`.
pub fn choose(
    grants: &mut Vec<Grant>,
    right: Right,
    choice: RightChoice,
    until: Option<u64>,
) -> bool {
    let former = grants.iter().find(|grant| grant.right == right);
    let mut scope = former.map_or_else(
        || Scope {
            until,
            ..Scope::default()
        },
        |grant| grant.scope.clone(),
    );
    let Some(decision) = choice.decision() else {
        grants.retain(|grant| grant.right != right);
        return true;
    };
    if decision == Decision::Deny {
        // Запрет не сужают: сказано «нельзя» — нельзя нигде и без срока.
        scope = Scope::default();
    } else if needs_folders(right) && scope.folders.is_empty() {
        return false;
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
