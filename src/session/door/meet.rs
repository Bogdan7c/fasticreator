//! Самое узкое из двух записей о правах одной программы. Им живёт сужение, пока новая запись ещё не легла в файл: человек уже
//! отнял, и ядро обязано отнять сразу; человек добавил — добавленное ждёт записи и чтения папок. Поэтому то, что обе записи
//! говорят одинаково, остаётся, а где их не сравнить, права нет: «не знаю» — не «да».
use super::roles;
use kernel::Charter;
use protocol::{Decision, Grant, Right};

/// Пересечение двух записей. Оно нигде не шире ни первой, ни второй; две одинаковые дают те же права.
pub(super) fn meet(one: &Charter, other: &Charter) -> Charter {
    let (one, other) = (roles::acting(one.clone()), roles::acting(other.clone()));
    let folders = match (&one.folders, &other.folders) {
        (Some(one), Some(other)) => Some(roles::seen_part(one, other)),
        (named, None) | (None, named) => named.clone(),
    };
    let rights = Right::ALL.iter().copied();
    let own = rights.flat_map(|right| {
        let (of_one, of_other) = (rows(&one, right), rows(&other, right));
        match (of_one, of_other) {
            (None, None) => Vec::new(),
            (of_one, of_other) => meet_rows(right, of_one, of_other),
        }
    });
    Charter {
        own: own.collect(),
        role: Vec::new(),
        until: earlier(one.until, other.until),
        folders,
    }
}

/// Строки, которыми ядро решает об этом праве: свои, а без своих — роли. Разрешение и вопрос о файлах названы сразу с теми
/// папками, где они действуют; действовать негде — строки нет. `None` — о праве не сказано ничего.
fn rows(charter: &Charter, right: Right) -> Option<Vec<Grant>> {
    let own = charter.own.iter().filter(|grant| grant.right == right);
    let mut said: Vec<&Grant> = own.collect();
    if said.is_empty() {
        said = charter
            .role
            .iter()
            .filter(|grant| grant.right == right)
            .collect();
    }
    if said.is_empty() {
        return None;
    }
    let placed = said.into_iter().filter_map(|grant| {
        let mut grant = grant.clone();
        if roles::needs_folders(right) && grant.decision != Decision::Deny {
            let row = &grant.scope.folders;
            grant.scope.folders = match &charter.folders {
                Some(program) if row.is_empty() => program.clone(),
                Some(program) => roles::seen_part(row, program),
                None => row.clone(),
            };
            if grant.scope.folders.is_empty() {
                return None;
            }
        }
        Some(grant)
    });
    Some(placed.collect())
}

/// Сводят то, что сводится без потерь: одинаковое и пару из одной разрешающей строки при одних и тех же запретах. Остальное —
/// «нет».
fn meet_rows(right: Right, one: Option<Vec<Grant>>, other: Option<Vec<Grant>>) -> Vec<Grant> {
    let (Some(one), Some(other)) = (one, other) else {
        return vec![roles::off(right)];
    };
    if one == other {
        // Строк не осталось — сказано «нет», а не ничего: иначе заговорила бы роль.
        return match one.is_empty() {
            true => vec![roles::off(right)],
            false => one,
        };
    }
    let is_open = |grant: &Grant| grant.decision != Decision::Deny;
    let only_open = |rows: &[Grant]| {
        let mut open = rows.iter().enumerate().filter(|(_, grant)| is_open(grant));
        let first = open.next();
        first.filter(|_| open.next().is_none()).map(|(at, _)| at)
    };
    let denies = |rows: &[Grant]| -> Vec<Grant> {
        rows.iter()
            .filter(|grant| !is_open(grant))
            .cloned()
            .collect()
    };
    if let (Some(at), Some(its)) = (only_open(&one), only_open(&other))
        && at == its
        && denies(&one) == denies(&other)
        && let Some(row) = meet_row(&one[at], &other[its])
    {
        let mut rows = one;
        rows[at] = row;
        return rows;
    }
    vec![roles::off(right)]
}

/// `None` — общего у двух разрешений нет.
fn meet_row(one: &Grant, other: &Grant) -> Option<Grant> {
    let decision = match (one.decision, other.decision) {
        (Decision::Allow, Decision::Allow) => Decision::Allow,
        _ => Decision::Ask,
    };
    let mut scope = one.scope.clone();
    if one.scope.project != other.scope.project {
        return None;
    }
    let variants = &other.scope.variants;
    if scope.variants.is_empty() {
        scope.variants = variants.clone();
    } else if !variants.is_empty() {
        scope.variants.retain(|variant| variants.contains(variant));
        if scope.variants.is_empty() {
            return None;
        }
    }
    if roles::needs_folders(one.right) {
        scope.folders = roles::seen_part(&one.scope.folders, &other.scope.folders);
        if scope.folders.is_empty() {
            return None;
        }
    } else if one.scope.folders != other.scope.folders {
        return None;
    }
    scope.until = earlier(one.scope.until, other.scope.until);
    scope.most_bytes = earlier(one.scope.most_bytes, other.scope.most_bytes);
    Some(Grant {
        right: one.right,
        decision,
        scope,
    })
}

/// Меньший из двух пределов; `None` — без предела.
fn earlier(one: Option<u64>, other: Option<u64>) -> Option<u64> {
    one.into_iter().chain(other).min()
}
