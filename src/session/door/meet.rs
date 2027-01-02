//! Самое узкое из двух решений об одном праве. Им смотрят, отнимает ли что-нибудь новая запись, и накладывают отнятое на
//! записанное (`holds.rs`).
use super::roles;
use kernel::Charter;
use protocol::{Decision, Grant, Right};

/// Строки, которыми ядро решает об этом праве: свои, а без своих — роли. Разрешение и вопрос о файлах названы сразу с теми
/// папками, где они действуют; действовать негде — строки нет. `None` — о праве не сказано ничего.
pub(super) fn rows(charter: &Charter, right: Right) -> Option<Vec<Grant>> {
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

/// Пересечение двух списков строк одного права: где угодно отвечает самым узким из их ответов. Ядро решает первой подошедшей
/// строкой, поэтому строка пересечения — пара строк, а пары идут по порядку первой, потом второй: первой подойдёт пара из тех
/// самых строк, что решали бы порознь. Где обе стороны говорят одно, это и остаётся.
pub(super) fn meet_rows(right: Right, one: &[Grant], other: &[Grant]) -> Vec<Grant> {
    let mut rows: Vec<Grant> = Vec::new();
    for first in one {
        let pairs = other.iter().filter_map(|second| meet_row(first, second));
        for row in pairs {
            // Повтор никогда не окажется первым подошедшим.
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
    }
    // Строк не осталось — сказано «нет», а не ничего: иначе заговорила бы роль.
    if rows.is_empty() {
        rows.push(roles::off(right));
    }
    rows
}

/// `None` — просьбы, подходящей обеим строкам, не бывает.
fn meet_row(one: &Grant, other: &Grant) -> Option<Grant> {
    let decision = match rank(one.decision) <= rank(other.decision) {
        true => one.decision,
        false => other.decision,
    };
    let mut scope = one.scope.clone();
    scope.project = match (&one.scope.project, &other.scope.project) {
        (Some(own), Some(its)) if own != its => return None,
        (own, its) => own.clone().or_else(|| its.clone()),
    };
    let variants = &other.scope.variants;
    if scope.variants.is_empty() {
        scope.variants = variants.clone();
    } else if !variants.is_empty() {
        scope.variants.retain(|variant| variants.contains(variant));
        if scope.variants.is_empty() {
            return None;
        }
    }
    // Строка без папок (это запрет) говорит обо всех местах: тогда место называет другая.
    if scope.folders.is_empty() {
        scope.folders = other.scope.folders.clone();
    } else if !other.scope.folders.is_empty() {
        scope.folders = roles::seen_part(&one.scope.folders, &other.scope.folders);
        if scope.folders.is_empty() {
            return None;
        }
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

/// Отвечает ли пересечение `before` с `after` где-нибудь и когда-нибудь уже, чем `before`: отнимает ли новая запись хоть что-то.
pub(super) fn takes(right: Right, before: &[Grant], after: &[Grant]) -> bool {
    let met = meet_rows(right, before, after);
    let grants = || before.iter().chain(after);
    // Ответ меняется только на названных границах, поэтому по ним и смотрят: каждая папка и «нигде из названных», каждый
    // срок и «до всех сроков», каждая ветка и «никакая».
    let folders = grants().flat_map(|grant| grant.scope.folders.iter().map(Some));
    let folders: Vec<_> = folders.chain([None]).collect();
    let times = grants().filter_map(|grant| grant.scope.until);
    let times: Vec<u64> = times.chain([0]).collect();
    let variants = grants().flat_map(|grant| grant.scope.variants.iter().map(Some));
    let variants: Vec<_> = variants.chain([None]).collect();
    folders.iter().any(|folder| {
        times.iter().any(|time| {
            variants.iter().any(|variant| {
                let answers = |rows: &[Grant]| {
                    let fits = rows.iter().find(|grant| {
                        let scope = &grant.scope;
                        let is_over = scope.until.is_some_and(|until| *time >= until);
                        let is_of_variant = scope.variants.is_empty()
                            || variant.is_some_and(|variant| scope.variants.contains(variant));
                        let is_of_folder = scope.folders.is_empty()
                            || folder.is_some_and(|folder| {
                                let here = std::slice::from_ref(folder);
                                roles::seen_part(here, &scope.folders) == here
                            });
                        !is_over && is_of_variant && is_of_folder
                    });
                    fits.map_or(0, |grant| rank(grant.decision))
                };
                answers(&met) < answers(before)
            })
        })
    })
}

/// Чем больше, тем больше позволено. Нет подошедшей строки — то же «нет».
fn rank(decision: Decision) -> u8 {
    match decision {
        Decision::Deny => 0,
        Decision::Ask => 1,
        Decision::Allow => 2,
    }
}
