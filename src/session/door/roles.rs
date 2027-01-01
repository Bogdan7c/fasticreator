//! Роль — именованный набор прав, который надевают на несколько коннекторов и правят в одном месте.
//!
//! Здесь только то, что записывает владелец. Что из этого выходит программе, складывает ядро ([`Charter`]): второй раз это
//! нигде не считают.
use super::connectors::Connector;
use kernel::{Charter, DiskFiles, RealPath};
use protocol::{Decision, Grant, Right, Scope};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

pub use kernel::names_a_place as needs_folders;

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

/// Роль, которую носит коннектор. `None` — не носит или такой больше нет: тогда от неё ничего и не достаётся.
pub fn worn<'a>(connector: &Connector, roles: &'a [Role]) -> Option<&'a Role> {
    let worn = connector.role.as_ref()?;
    roles.iter().find(|role| role.id == *worn)
}

/// Права коннектора, как их получает ядро: своё слово, выдачи роли, общий срок и папки.
pub fn charter(connector: &Connector, roles: &[Role]) -> Charter {
    let role = worn(connector, roles).map(|role| role.grants.clone());
    Charter {
        own: connector.grants.clone(),
        role: role.unwrap_or_default(),
        until: connector.until,
        folders: Some(connector.folders.clone()),
    }
}

/// Свои выдачи коннектора в его сроке, без роли: по ним узнают ступень и папки, которые выбрал человек.
pub fn own(connector: &Connector) -> Vec<Grant> {
    let own = connector.grants.iter().cloned();
    own.map(|grant| bounded(connector, grant)).collect()
}

/// Накладывает на выдачу срок коннектора: по такой ступень и срок узнают обратно.
fn bounded(connector: &Connector, mut grant: Grant) -> Grant {
    if grant.decision != Decision::Deny {
        let ends = [grant.scope.until, connector.until].into_iter().flatten();
        grant.scope.until = ends.min();
    }
    grant
}

/// Записывает на сам коннектор срок и папки из его выдач: тогда они действуют и на то, что придёт из роли, и переживают
/// смену своих ответов.
pub fn remember_bounds(connector: &mut Connector) {
    remember_term(connector);
    remember_folders(connector);
}

/// Общий срок переезжает на коннектор целиком; разный у разных строк составили руками, и он остаётся на строках.
pub fn remember_term(connector: &mut Connector) {
    // Заимствование выдач кончается вместе с этим блоком: дальше их меняют.
    let (term, is_common) = {
        let mut terms = allowing(&connector.grants);
        let term = terms.next().and_then(|grant| grant.scope.until);
        let is_common = terms.all(|grant| grant.scope.until == term);
        (term, is_common)
    };
    connector.until = term.filter(|_| is_common);
    for grant in &mut connector.grants {
        if connector.until.is_some() && grant.scope.until == connector.until {
            grant.scope.until = None;
        }
    }
}

/// Папки программы — все, что названы на её файловых выдачах. На самих строках они остаются: у чтения и записи они
/// могут быть разными.
pub fn remember_folders(connector: &mut Connector) {
    let file_grants = allowing(&connector.grants);
    let file_grants = file_grants.filter(|grant| needs_folders(grant.right));
    let mut folders: Vec<String> = Vec::new();
    for folder in file_grants.flat_map(|grant| &grant.scope.folders) {
        if !folders.contains(folder) {
            folders.push(folder.clone());
        }
    }
    connector.folders = folders;
}

fn allowing(grants: &[Grant]) -> impl Iterator<Item = &Grant> {
    grants
        .iter()
        .filter(|grant| grant.decision != Decision::Deny)
}

/// Меняет папки программы: добавленную получают все свои разрешения на файлы, убранную теряют все, а разные списки у чтения и
/// записи так и остаются разными. Разрешения, которому больше негде действовать, не остаётся: пустой список открыл бы весь диск.
///
/// Сужение никогда не расширяет. У программы с ролью за исчезнувшим своим разрешением встало бы слово роли — в папках, где сама
/// программа этого права не имела. Поэтому на его месте остаётся запрет. Такие строки запоминают: новая папка возвращает их, и
/// только в неё.
pub fn move_to(connector: &mut Connector, folders: Vec<String>) {
    let added: Vec<String> = folders
        .iter()
        .filter(|folder| !connector.folders.contains(folder))
        .cloned()
        .collect();
    let mut emptied = Vec::new();
    connector.grants.retain_mut(|grant| {
        if !is_placed(grant) {
            return true;
        }
        let own = &mut grant.scope.folders;
        own.retain(|folder| folders.contains(folder));
        for folder in &added {
            if !own.contains(folder) {
                own.push(folder.clone());
            }
        }
        let is_left = !own.is_empty();
        if !is_left {
            emptied.push(grant.clone());
        }
        is_left
    });
    remember_lost(connector, emptied);
    give_back(connector, &added);
    connector.folders = folders;
}

/// Разрешение на файлы, называющее свои папки.
fn is_placed(grant: &Grant) -> bool {
    grant.decision != Decision::Deny
        && needs_folders(grant.right)
        && !grant.scope.folders.is_empty()
}

/// Прочитанное из файла: своё разрешение на файлы действует только внутри папок программы, а папки вне их человек на карточке не видит. Их убирают при чтении: иначе следующая правка прав
/// списала бы список папок с выдач и открыла их. Что после этого осталось без единой папки, выключают насовсем: это не уборка папки человеком, и возвращать с новой папкой нечего.
pub fn drop_unseen_folders(connector: &mut Connector) {
    let shown = &connector.folders;
    let mut emptied = Vec::new();
    connector.grants.retain_mut(|grant| {
        if !is_placed(grant) {
            return true;
        }
        let seen = seen_part(&grant.scope.folders, shown);
        if seen.is_empty() {
            emptied.push(grant.clone());
            return false;
        }
        grant.scope.folders = seen;
        true
    });
    switch_off_gone(connector, &emptied);
}

/// Общее у двух списков папок, как его складывает ядро: из вложенных одна в другую остаётся внутренняя.
fn seen_part(own: &[String], shown: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for folder in own {
        for bound in shown {
            let inner = if lies_inside(folder, bound) {
                folder
            } else if lies_inside(bound, folder) {
                bound
            } else {
                continue;
            };
            if !seen.contains(inner) {
                seen.push(inner.clone());
            }
        }
    }
    seen
}

/// Лежит ли папка внутри другой по настоящим путям: ссылка внутри списка, ведущая наружу, внутри не лежит. Диск не ответил — судят по записанному, чтобы отключённый на время диск не стёр
/// выдачи.
fn lies_inside(folder: &str, bound: &str) -> bool {
    let real = |path: &str| RealPath::find(&DiskFiles, Path::new(path)).ok();
    match (real(folder), real(bound)) {
        (Some(folder), Some(bound)) => folder.is_inside(&bound),
        _ => Path::new(folder).starts_with(bound),
    }
}

/// Запрет, который встаёт на место разрешения без папок.
fn off(right: Right) -> Grant {
    Grant {
        right,
        decision: Decision::Deny,
        scope: Scope::default(),
    }
}

/// Запоминает ответы о правах, от которых после удаления папки не осталось ни одной строки. Осталась другая своя строка об
/// этом праве — право решает она, и возвращать нечего.
fn remember_lost(connector: &mut Connector, emptied: Vec<Grant>) {
    let gone = switch_off_gone(connector, &emptied);
    connector
        .lost_with_folder
        .retain(|lost| !gone.contains(&lost.right));
    let lost = emptied.into_iter();
    connector
        .lost_with_folder
        .extend(lost.filter(|grant| gone.contains(&grant.right)));
}

/// Права, о которых своих строк не осталось. У программы с ролью на их место встаёт запрет: иначе заговорила бы роль — там, где у самой программы права не было.
fn switch_off_gone(connector: &mut Connector, emptied: &[Grant]) -> BTreeSet<Right> {
    let gone: BTreeSet<Right> = emptied
        .iter()
        .map(|grant| grant.right)
        .filter(|right| !connector.grants.iter().any(|own| own.right == *right))
        .collect();
    if connector.role.is_some() {
        connector.grants.extend(gone.iter().copied().map(off));
    }
    gone
}

/// Человек добавил папку: то, что выключило удаление последней, возвращается с прежним ответом и пределами, но только в
/// добавленное. Сказанное о праве после удаления сильнее памяти: где стоит уже не тот запрет, ничего не возвращают.
fn give_back(connector: &mut Connector, added: &[String]) {
    if added.is_empty() {
        return;
    }
    let mut lost = std::mem::take(&mut connector.lost_with_folder);
    lost.retain(|lost| {
        let mut own = connector.grants.iter();
        own.all(|own| own.right != lost.right || *own == off(lost.right))
    });
    connector
        .grants
        .retain(|own| !lost.iter().any(|back| back.right == own.right));
    for mut grant in lost {
        grant.scope.folders = added.to_vec();
        connector.grants.push(grant);
    }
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
