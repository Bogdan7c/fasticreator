//! Что просьба отнимает — и только это. Пока она не легла в файл, отнятое накладывают поверх записанного, каким бы оно ни
//! стало. Держать вместо этого весь прежний снимок прав нельзя: вторая просьба вернула бы отнятое первой, а одна неудачная
//! запись стала бы потолком для всего, чего она не касалась.
use super::{
    DoorAction, EngineeringAnswer, RightChoice,
    access::Access,
    connectors::{Connector, Listing, as_a_browser_names_it},
    meet, roles,
};
use kernel::Charter;
use protocol::{ConnectorId, Decision, Grant, Right};
use std::collections::BTreeSet;

/// Предмет перемены. По нему следующая удачная запись снимает держание, и по нему же карточка метит строку, которая
/// действует, но не записана.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Subject {
    /// Включена ли программа и есть ли она в списке.
    Program,
    Secret,
    Right(Right),
    /// Сколько байт по праву можно отдать.
    Bytes(Right),
    Folder(String),
    Term,
    Page(String),
    /// Ряд ступеней и выбор роли. Отнятым они не бывают: это только строки, о которых есть незаписанная просьба.
    Step,
    Role,
}

/// Что с отнятым и ещё не записанным.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Действует, файл пишут.
    Writing,
    /// Действует, а записать не вышло: после перезапуска отнятое вернётся.
    NotSaved,
}

/// Одна отнятая вещь.
#[derive(Debug, Clone)]
pub(super) enum Taken {
    Program,
    Secret,
    /// Строки, которыми о праве решала бы новая запись. Пределы байт тут не считают — их отнимают порознь.
    Right(Right, Vec<Grant>),
    Bytes(Right, u64),
    /// Папки больше нет в списке программы.
    ProgramFolder(String),
    Term(u64),
    Page(String),
}

impl Taken {
    pub fn subject(&self) -> Subject {
        match self {
            Self::Program => Subject::Program,
            Self::Secret => Subject::Secret,
            Self::Right(right, _) => Subject::Right(*right),
            Self::Bytes(right, _) => Subject::Bytes(*right),
            Self::ProgramFolder(folder) => Subject::Folder(folder.clone()),
            Self::Term(_) => Subject::Term,
            Self::Page(page) => Subject::Page(page.clone()),
        }
    }
}

/// Что просьба отнимает у каждой программы: `before` — список до неё, `after` — после. Добавленного здесь нет: оно ждёт
/// записи.
pub(super) fn taken(
    action: &DoorAction,
    before: &Listing,
    after: &Listing,
) -> Vec<(ConnectorId, Taken)> {
    match action {
        // Убранная папка — это только она: что в соседних, просьба не называла, и права на них не держат.
        DoorAction::RemoveFolder { connector, folder } => {
            return vec![(connector.clone(), Taken::ProgramFolder(folder.clone()))];
        }
        // Добавление ничего не отнимает: оно ждёт записи.
        DoorAction::AddFolder { .. } | DoorAction::AddPage { .. } => return Vec::new(),
        _ => {}
    }
    let mut all = Vec::new();
    for former in &before.connectors {
        let mut take = |what| all.push((former.id.clone(), what));
        let Some(now) = after.connectors.iter().find(|one| one.id == former.id) else {
            take(Taken::Program);
            continue;
        };
        if former.is_on && !now.is_on {
            take(Taken::Program);
        }
        if !now.has_the_secret_of(former) {
            take(Taken::Secret);
        }
        let pages = former.pages.iter();
        for page in pages.filter(|page| !now.pages.contains(page)) {
            take(Taken::Page(page.clone()));
        }
        let folders = former.folders.iter();
        for folder in folders.filter(|folder| !now.folders.contains(folder)) {
            take(Taken::ProgramFolder(folder.clone()));
        }
        let was = roles::acting(roles::charter(former, &before.roles));
        let is = roles::acting(roles::charter(now, &after.roles));
        if let Some(until) = is.until
            && was.until.is_none_or(|former| until < former)
        {
            take(Taken::Term(until));
        }
        for right in Right::ALL.iter().copied() {
            taken_of_right(right, &was, &is)
                .into_iter()
                .for_each(&mut take);
        }
    }
    all
}

/// Что отнято по одному праву: его строки и предел байт — порознь.
fn taken_of_right(right: Right, was: &Charter, is: &Charter) -> Vec<Taken> {
    let Some(former) = meet::rows(was, right).filter(|rows| rows.iter().any(is_open)) else {
        // Права и не было: отнимать нечего.
        return Vec::new();
    };
    let now = meet::rows(is, right).filter(|rows| !rows.is_empty());
    let now = now.unwrap_or_else(|| vec![roles::off(right)]);
    let mut all = Vec::new();
    let (former_bare, now_bare) = (without_bytes(&former), without_bytes(&now));
    if meet::takes(right, &former_bare, &now_bare) {
        all.push(Taken::Right(right, now_bare));
    }
    if let Some(most) = most_bytes(&now)
        && most_bytes(&former).is_none_or(|before| most < before)
    {
        all.push(Taken::Bytes(right, most));
    }
    all
}

fn without_bytes(rows: &[Grant]) -> Vec<Grant> {
    let rows = rows.iter().map(|grant| {
        let mut grant = grant.clone();
        grant.scope.most_bytes = None;
        grant
    });
    rows.collect()
}

fn is_open(grant: &Grant) -> bool {
    grant.decision != Decision::Deny
}

/// Наименьший предел байт среди разрешающих строк; `None` — без предела.
fn most_bytes(rows: &[Grant]) -> Option<u64> {
    let open = rows.iter().filter(|grant| is_open(grant));
    open.filter_map(|grant| grant.scope.most_bytes).min()
}

/// Записанное без отнятого. Нигде не шире записанного.
pub(super) fn narrow(mut charter: Charter, taken: &[&Taken]) -> Charter {
    for what in taken {
        match what {
            Taken::ProgramFolder(folder) => {
                if let Some(folders) = &mut charter.folders {
                    folders.retain(|own| own != folder);
                }
            }
            Taken::Term(until) => {
                charter.until = Some(charter.until.map_or(*until, |own| own.min(*until)));
            }
            _ => {}
        }
    }
    let mut charter = roles::acting(charter);
    for right in Right::ALL.iter().copied() {
        let of_right = |what: &&&Taken| matches!(what, Taken::Right(named, _) | Taken::Bytes(named, _) if *named == right);
        let mut own = taken.iter().filter(of_right).peekable();
        if own.peek().is_none() {
            continue;
        }
        let Some(mut rows) = meet::rows(&charter, right) else {
            continue;
        };
        for what in own {
            match what {
                Taken::Right(_, held) => rows = meet::meet_rows(right, &rows, held),
                Taken::Bytes(_, most) => limit(&mut rows, *most),
                _ => {}
            }
        }
        charter.own.retain(|grant| grant.right != right);
        charter.own.extend(rows);
    }
    charter
}

/// Накладывает предел на разрешающие строки, не расширяя прежнего.
fn limit(rows: &mut [Grant], most: u64) {
    for grant in rows.iter_mut().filter(|grant| is_open(grant)) {
        grant.scope.most_bytes = Some(grant.scope.most_bytes.map_or(most, |own| own.min(most)));
    }
}

/// Коннектор, каким его показывают: отнятое уже отнято. Строки папок и адресов остаются — о незаписанном говорят у них.
pub(super) fn shown(connector: &mut Connector, roles: &[roles::Role], taken: &[&Taken]) {
    let rights: BTreeSet<Right> = taken
        .iter()
        .filter_map(|what| match what {
            Taken::Right(right, _) | Taken::Bytes(right, _) => Some(*right),
            _ => None,
        })
        .collect();
    if !rights.is_empty() {
        let narrowed = narrow(roles::charter(connector, roles), taken);
        for right in rights {
            connector.grants.retain(|grant| grant.right != right);
            let own = narrowed.own.iter().filter(|grant| grant.right == right);
            connector.grants.extend(own.cloned());
        }
    }
    for what in taken {
        match what {
            Taken::Program => connector.is_on = false,
            Taken::Term(until) => {
                connector.until = Some(connector.until.map_or(*until, |own| own.min(*until)));
            }
            _ => {}
        }
    }
}

/// Решает ли записавшаяся просьба `action` заново то, что отняла у программы не записавшаяся `former`: тогда прежнее
/// держание снимают. `before` — список, к которому `action` применили.
pub(super) fn speaks_about(
    action: &DoorAction,
    former: &DoorAction,
    before: &Listing,
    id: &ConnectorId,
    subject: &Subject,
) -> bool {
    use Subject::{Bytes, Folder, Page, Program, Right as Said, Secret, Term};
    let wears = |role: &roles::RoleId| {
        let mut connectors = before.connectors.iter();
        connectors.any(|one| one.id == *id && one.role.as_ref() == Some(role))
    };
    match (action, subject) {
        (DoorAction::Remove(named), _) => named == id,
        (DoorAction::Disconnect(named) | DoorAction::LetIn(named), Program)
        | (DoorAction::ReplaceSecret(named), Secret) => named == id,
        (
            DoorAction::SetRight {
                connector, right, ..
            },
            Said(own),
        ) => connector == id && right == own,
        (DoorAction::SetRights { connector, choices }, Said(own)) => {
            connector == id && choices.iter().any(|(right, _)| right == own)
        }
        // Ступень решает свои права и права папок; у кого свой переключатель, она не трогает.
        (DoorAction::ChooseStep { connector, .. }, Said(own)) => {
            connector == id && !Access::has_own_switch(*own)
        }
        (DoorAction::SetGrants { connector, .. }, Said(_) | Folder(_) | Term) => connector == id,
        (DoorAction::Wear { connector, role }, Said(_) | Bytes(_)) => {
            let mut connectors = before.connectors.iter();
            let is_same = connectors.any(|one| one.id == *id && one.role == *role);
            let lifted = match (is_same, role) {
                // Та же роль ещё раз ничего не переписывает: отменяет только незаписанное о роли.
                (true, _) => is_of_a_role(former) || matches!(former, DoorAction::Wear { .. }),
                // Надетая роль убирает свои разрешения и вопросы, а прямое «нет» переживает и её.
                (false, Some(_)) => {
                    matches!(subject, Said(own) if !is_a_direct_no(former, *own))
                }
                // Снятая роль своих строк не трогает, как и удалённая: решает заново только отнятое правкой роли.
                (false, None) => is_of_a_role(former),
            };
            connector == id && lifted
        }
        (
            DoorAction::SettleEngineering {
                connector,
                answer: EngineeringAnswer::Allow,
            },
            Said(own),
        ) => connector == id && *own == Right::Engineering,
        (
            DoorAction::LimitBytes {
                connector, right, ..
            },
            Bytes(own),
        ) => connector == id && right == own,
        (DoorAction::SetUntil { connector, .. }, Term) => connector == id,
        (
            DoorAction::AddFolder { connector, folder }
            | DoorAction::RemoveFolder { connector, folder },
            Folder(own),
        ) => connector == id && folder == own,
        (
            DoorAction::AddPage { connector, page } | DoorAction::RemovePage { connector, page },
            Page(own),
        ) => connector == id && as_a_browser_names_it(page).is_ok_and(|named| named == *own),
        (DoorAction::SetPages { connector, .. }, Page(_)) => connector == id,
        // Роль не заслоняет своих строк программы: её правка решает заново только то, что отняла другая правка роли.
        (DoorAction::SetRoleRight { role, right, .. }, Said(own)) => {
            right == own && is_of_a_role(former) && wears(role)
        }
        (DoorAction::LimitRoleBytes { role, right, .. }, Bytes(own)) => {
            right == own && is_of_a_role(former) && wears(role)
        }
        (DoorAction::RemoveRole(role), Said(_) | Bytes(_)) => is_of_a_role(former) && wears(role),
        _ => false,
    }
}

/// Строки карточки одной программы, с которыми спорит ещё не записанная просьба. Показанное по такой строке — не последнее,
/// что о ней просили, поэтому щелчок по ней уходит всегда, даже совпавший с показанным.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unwritten {
    /// Щелчок по этим строкам уходит всегда: о них есть просьба, которую пишут или записать не вышло.
    pub rows: BTreeSet<Subject>,
    /// Из них те, что просьба называет сама и сейчас пишет: карточка говорит об этом у строки.
    pub saving: BTreeSet<Subject>,
}

impl Unwritten {
    /// Учитывает одну незаписанную просьбу среди строк `rows`.
    pub fn add(
        &mut self,
        action: &DoorAction,
        state: Held,
        rows: impl Iterator<Item = Subject>,
        asks: impl Fn(&Subject) -> bool,
    ) {
        for row in rows.filter(|row| asks(row)) {
            if state == Held::Writing && names(action, &row) {
                self.saving.insert(row.clone());
            }
            self.rows.insert(row);
        }
    }
}

/// Все строки, о которых может говорить эта просьба: постоянные и названная ею папка или адрес.
pub(super) fn rows(action: &DoorAction) -> impl Iterator<Item = Subject> {
    use Subject::{Bytes, Folder, Page, Program, Right as Said, Role, Secret, Step, Term};
    let named = match action {
        DoorAction::AddFolder { folder, .. } | DoorAction::RemoveFolder { folder, .. } => {
            Some(Folder(folder.clone()))
        }
        DoorAction::AddPage { page, .. } | DoorAction::RemovePage { page, .. } => {
            as_a_browser_names_it(page).ok().map(Page)
        }
        _ => None,
    };
    let of_rights = Right::ALL
        .iter()
        .flat_map(|right| [Said(*right), Bytes(*right)]);
    [Program, Secret, Term, Step, Role]
        .into_iter()
        .chain(of_rights)
        .chain(named)
}

/// Спорит ли просьба со строкой программы `id`. Ступень и роль переписывают строки под собой, поэтому касаются всех прав.
pub(super) fn asks_about(
    action: &DoorAction,
    list: &Listing,
    id: &ConnectorId,
    row: &Subject,
) -> bool {
    use Subject::{Bytes, Right as Said, Role, Step};
    let wears = |role: &roles::RoleId| {
        let mut connectors = list.connectors.iter();
        connectors.any(|one| one.id == *id && one.role.as_ref() == Some(role))
    };
    match (action, row) {
        (DoorAction::ChooseStep { connector, .. }, Step | Said(_) | Bytes(_))
        | (DoorAction::Wear { connector, .. }, Role | Said(_) | Bytes(_))
        | (DoorAction::SetGrants { connector, .. }, Step | Bytes(_)) => connector == id,
        (DoorAction::RemoveRole(role), Role) => wears(role),
        (
            DoorAction::SetRight {
                connector, right, ..
            },
            Bytes(own),
        ) => connector == id && right == own,
        (DoorAction::SetRights { connector, choices }, Bytes(own)) => {
            connector == id && choices.iter().any(|(right, _)| right == own)
        }
        (DoorAction::SetRoleRight { role, right, .. }, Said(own) | Bytes(own))
        | (DoorAction::LimitRoleBytes { role, right, .. }, Said(own) | Bytes(own)) => {
            right == own && wears(role)
        }
        (DoorAction::RemoveRole(role), Said(_) | Bytes(_)) => wears(role),
        // Остальное — ровно то, что просьба решает заново, когда записывается.
        _ => speaks_about(action, action, list, id, row),
    }
}

/// То же о строках самой роли.
pub(super) fn asks_about_role(action: &DoorAction, id: &roles::RoleId, row: &Subject) -> bool {
    use Subject::{Bytes, Right as Said};
    match (action, row) {
        (DoorAction::SetRoleRight { role, right, .. }, Said(own) | Bytes(own))
        | (DoorAction::LimitRoleBytes { role, right, .. }, Said(own) | Bytes(own)) => {
            role == id && right == own
        }
        (DoorAction::RemoveRole(role), Said(_) | Bytes(_)) => role == id,
        _ => false,
    }
}

/// Называет ли просьба эту строку сама: только такую помечают как записываемую, иначе ступень пометила бы всю карточку.
fn names(action: &DoorAction, row: &Subject) -> bool {
    match action {
        DoorAction::ChooseStep { .. } => *row == Subject::Step,
        DoorAction::Wear { .. } => *row == Subject::Role,
        _ => true,
    }
}

fn is_of_a_role(action: &DoorAction) -> bool {
    matches!(
        action,
        DoorAction::SetRoleRight { .. }
            | DoorAction::LimitRoleBytes { .. }
            | DoorAction::RemoveRole(_)
    )
}

/// Сказала ли просьба «нет» этому праву самой программы.
fn is_a_direct_no(action: &DoorAction, right: Right) -> bool {
    match action {
        DoorAction::SetRight {
            right: named,
            choice,
            ..
        } => *named == right && *choice == RightChoice::Deny,
        DoorAction::SetRights { choices, .. } => choices.contains(&(right, RightChoice::Deny)),
        _ => false,
    }
}
