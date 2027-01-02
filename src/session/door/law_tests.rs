//! Закон правок прав (`docs/core/contracts.md`): правка меняет решение ядра только для того, что она называет, и ни одна
//! правка не расширяет того, чего не назвала.
//!
//! Проверка берёт случайную запись прав — и такую, какую заводит страница, и составленную руками, — и подряд правит её тем,
//! что умеют страница и командная строка. До и после каждой правки спрашивают **ядро** по сетке «права × пути × времена».
//! Ожидание строится только из слов самой правки («убрана папка X», «срок теперь U», «тронут переключатель сетей») и ни
//! разу не из кода, который её исполняет.
//!
//! Кроме нынешних ответов смотрят и скрытую память: после правки в обе записи добавляют новую папку, которой правка не
//! называла, — ответы в ней обязаны совпасть. И отдельно: убранная папка потом никакой правкой, которая её не называет,
//! не получает больше, чем любая папка из списка.
use super::{
    super::{
        DoorAction,
        access::{Access, Level, SettingsAccess},
        holds::{self, Taken},
        profiles::Profile,
        reading::{self, CardRights},
        roles::{self, RightChoice, Role, RoleId},
    },
    *,
};
use crate::test_support::TempDir;
use kernel::{Charter, DiskFiles, RealPath, Rights};
use std::collections::BTreeMap;

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

/// Сколько случайных записей и правок подряд над каждой. Зёрна постоянные: проверка не мигает.
const LIVES: u64 = 1500;
const STEPS: usize = 8;

/// Права, о которых спрашивают: два файловых и по одному от каждой ручки карточки.
const ASKED: [Right; 10] = [
    Right::ReadFiles,
    Right::WriteFiles,
    Right::ReadProject,
    Right::Export,
    Right::ReadSettings,
    Right::ChangeSettings,
    Right::ChangeShelves,
    Right::CompileShaders,
    Right::Network,
    Right::Engineering,
];

/// Папки, какие бывают в списке и в строках: вложенные, соседняя с общим началом имени, родитель и пропавшая с диска.
const FOLDERS: [&str; 7] = ["g/a", "g/a/x", "g/a/x/y", "g/a2", "g/b", "g", "g/gone"];
/// Эту не называет ни одна запись и ни одна правка: в ней видно то, что запись помнит про себя.
const UNTOUCHED: &str = "g/z";

struct World {
    root: TempDir,
    /// Миг, с которого считают сроки.
    now: u64,
}

impl World {
    fn new() -> Self {
        let root = TempDir::new("rights-law");
        for folder in FOLDERS.iter().chain([&UNTOUCHED, &"out"]) {
            if *folder != "g/gone" {
                std::fs::create_dir_all(root.path().join(folder)).unwrap();
            }
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        Self {
            root,
            now: now.as_secs(),
        }
    }

    fn folder(&self, name: &str) -> String {
        self.root.path().join(name).display().to_string()
    }

    /// Файл прямо в каждой папке и один снаружи всех.
    fn files(&self) -> Vec<String> {
        let folders = FOLDERS.iter().filter(|folder| **folder != "g/gone");
        let folders = folders.chain([&UNTOUCHED, &"out"]);
        folders
            .map(|folder| self.folder(&format!("{folder}/f")))
            .collect()
    }

    /// Сейчас, после срока строки, после нового срока, после общего и после всех.
    fn times(&self) -> [u64; 5] {
        let after = [0, 2 * HOUR, 2 * DAY, 10 * DAY, 40 * DAY];
        after.map(|later| self.now + later)
    }
}

/// Случай без внешних крейтов: xorshift с постоянным зерном.
struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % count as u64).unwrap()
    }

    fn of<T: Copy>(&mut self, among: &[T]) -> T {
        among[self.below(among.len())]
    }

    fn once_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    fn folders(&mut self, world: &World, most: usize) -> Vec<String> {
        let mut folders = Vec::new();
        for _ in 0..self.below(most + 1) {
            let folder = world.folder(self.of(&FOLDERS));
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    fn grant(&mut self, world: &World, is_of_role: bool) -> Grant {
        // Файловые права чаще остальных: вся сложность в них.
        let right = match self.below(3) {
            0 => self.of(&ASKED),
            _ => self.of(&[Right::ReadFiles, Right::WriteFiles]),
        };
        let mut scope = Scope::default();
        // Роль с папками со страницы не составить, и она называет свои места сама: здесь роли без них.
        if roles::needs_folders(right) && !is_of_role {
            scope.folders = self.folders(world, 2);
        }
        if !is_of_role && self.once_in(4) {
            scope.until = Some(world.now + HOUR);
        }
        let decision = self.of(&[Decision::Allow, Decision::Ask, Decision::Deny]);
        Grant {
            right,
            decision,
            scope,
        }
    }
}

const ROLE: &str = "r";

fn role(dice: &mut Dice, world: &World) -> Role {
    let grants = (0..dice.below(4)).map(|_| dice.grant(world, true));
    Role {
        id: RoleId(ROLE.to_owned()),
        name: ROLE.to_owned(),
        grants: grants.collect(),
    }
}

/// Запись, как она лежала бы в файле: прочитанная тем же кодом, что и настоящая.
fn written(dice: &mut Dice, world: &World) -> Connectors {
    let mut connectors = Connectors::default();
    let (id, _) = connectors
        .add(
            "probe",
            Profile::LocalProgram,
            Access::usual(Level::Edit).grants(),
        )
        .unwrap();
    connectors.listing.roles.push(role(dice, world));
    let is_made_by_page = dice.once_in(3);
    let connector = connectors.listing.connector(&id).unwrap();
    connector.folders = dice.folders(world, 3);
    connector.until = dice.once_in(3).then_some(world.now + 7 * DAY);
    if is_made_by_page {
        let level = dice.of(&[Level::Suggest, Level::Edit]);
        let access = Access::stepped(None, level, connector);
        connector.grants = access.grants();
        roles::remember_term(connector);
    } else {
        connector.grants = (0..dice.below(7))
            .map(|_| dice.grant(world, false))
            .collect();
        connector.role = dice.once_in(3).then(|| RoleId(ROLE.to_owned()));
    }
    reread(&connectors)
}

/// Записать и прочесть заново.
fn reread(connectors: &Connectors) -> Connectors {
    let file = File {
        version: VERSION,
        roles: connectors.listing.roles.clone(),
        connectors: connectors.listing.connectors.clone(),
    };
    let listing = read_list(&serde_json::to_vec(&file).unwrap()).unwrap();
    Connectors {
        listing,
        ..Connectors::default()
    }
}

fn copy(connectors: &Connectors) -> Connectors {
    Connectors {
        listing: connectors.listing.clone(),
        ..Connectors::default()
    }
}

/// Ручка под ступенью.
#[derive(Debug, Clone, Copy)]
enum Switch {
    Export(Decision),
    Settings(SettingsAccess),
    Shelves,
    Effects,
    Models,
}

impl Switch {
    fn rights(self) -> &'static [Right] {
        match self {
            Self::Export(_) => &[Right::Export],
            Self::Settings(_) => &[Right::ReadSettings, Right::ChangeSettings],
            Self::Shelves => &[Right::ChangeShelves],
            Self::Effects => &[Right::CompileShaders],
            Self::Models => &[Right::Network],
        }
    }

    fn turn(self, access: &mut Access) {
        match self {
            Self::Export(decision) => access.export = decision,
            Self::Settings(settings) => access.settings = settings,
            Self::Shelves => access.shelves = access.shelves.reversed(),
            Self::Effects => access.own_effects = access.own_effects.reversed(),
            Self::Models => access.models = access.models.reversed(),
        }
    }
}

#[derive(Debug, Clone)]
enum Edit {
    AddFolder(String),
    RemoveFolder(String),
    SetUntil(Option<u64>),
    Step(Level),
    Switch(Switch),
    SetRight(Right, RightChoice),
    Limit(Right),
    Wear,
    TakeOff,
    RoleRight(Right, RightChoice),
    RoleLimit(Right),
    RemoveRole,
    MakeRole,
    Engineering(EngineeringAnswer),
    Rename,
    Pages,
    Power(bool),
    Reload,
}

fn edit(dice: &mut Dice, world: &World, connector: &Connector) -> Edit {
    let choice = [
        RightChoice::Usual,
        RightChoice::Deny,
        RightChoice::Ask,
        RightChoice::Allow,
    ];
    let folder = world.folder(dice.of(&FOLDERS[..6]));
    match dice.below(24) {
        0..=3 => Edit::AddFolder(folder),
        4..=7 if !connector.folders.is_empty() => {
            let at = dice.below(connector.folders.len());
            Edit::RemoveFolder(connector.folders[at].clone())
        }
        4..=7 => Edit::AddFolder(folder),
        8 => {
            let until = [None, Some(world.now + DAY), Some(world.now + 30 * DAY)];
            Edit::SetUntil(dice.of(&until))
        }
        9 => Edit::Step(dice.of(&Level::ALL)),
        10..=12 => {
            let decision = dice.of(&[Decision::Allow, Decision::Ask, Decision::Deny]);
            let settings = [
                SettingsAccess::Closed,
                SettingsAccess::See,
                SettingsAccess::Change,
            ];
            let switch = match dice.below(5) {
                0 => Switch::Export(decision),
                1 => Switch::Settings(dice.of(&settings)),
                2 => Switch::Shelves,
                3 => Switch::Effects,
                _ => Switch::Models,
            };
            Edit::Switch(switch)
        }
        13 => Edit::SetRight(dice.of(&ASKED), dice.of(&choice)),
        14 => Edit::Limit(dice.of(&ASKED)),
        15 => Edit::Wear,
        16 => Edit::TakeOff,
        17 => Edit::RoleRight(dice.of(&ASKED), dice.of(&choice)),
        18 => Edit::RoleLimit(dice.of(&ASKED)),
        19 => match dice.of(&[0, 1, 1, 1]) {
            0 => Edit::RemoveRole,
            _ => Edit::MakeRole,
        },
        20 => Edit::Engineering(dice.of(&[EngineeringAnswer::Allow, EngineeringAnswer::KeepAsIs])),
        21 => match dice.of(&[0, 1]) {
            0 => Edit::Rename,
            _ => Edit::Pages,
        },
        22 => Edit::Power(dice.once_in(2)),
        _ => Edit::Reload,
    }
}

/// Правит так, как это делают страница и командная строка. `false` — такого сейчас не предлагают или список отказал.
fn apply(connectors: &mut Connectors, id: &ConnectorId, edit: &Edit) -> bool {
    let connector = connectors.listing.connector(id).unwrap().clone();
    let role_id = RoleId(ROLE.to_owned());
    let done = match edit {
        Edit::AddFolder(folder) => connectors.add_folder(id, folder),
        Edit::RemoveFolder(folder) => connectors.remove_folder(id, folder),
        Edit::SetUntil(until) => connectors.set_until(id, *until),
        Edit::Step(_) | Edit::Switch(_) => return from_the_card(connectors, &connector, edit),
        Edit::SetRight(right, choice) => connectors.choose_right(id, *right, *choice),
        Edit::Limit(right) => connectors.limit_bytes(id, *right, Some(1 << 20)),
        Edit::Wear => connectors.wear(id, Some(role_id)),
        Edit::TakeOff => connectors.wear(id, None),
        Edit::RoleRight(right, choice) => connectors.choose_role_right(&role_id, *right, *choice),
        Edit::RoleLimit(right) => connectors.limit_role_bytes(&role_id, *right, Some(1 << 20)),
        Edit::RemoveRole => connectors.remove_role(&role_id),
        Edit::MakeRole => connectors.make_role("made", id).map(drop),
        Edit::Engineering(answer) => connectors.settle_engineering(id, *answer),
        Edit::Rename => connectors.rename(id, "other"),
        Edit::Pages => connectors.set_pages(id, &["https://example.com".to_owned()]),
        Edit::Power(is_on) => connectors.edit(id, |connector| connector.is_on = *is_on),
        Edit::Reload => {
            *connectors = reread(connectors);
            Ok(())
        }
    };
    done.is_ok()
}

/// Ступень и ручки под ней есть только у программы без роли; ручки — пока ступень узнаётся и что-то даёт. Здесь то, о чём
/// карточка просит; `None` — такого она сейчас не предлагает.
fn card_asks(
    connectors: &Connectors,
    connector: &Connector,
    edit: &Edit,
) -> Option<Vec<DoorAction>> {
    if roles::worn(connector, connectors.roles()).is_some() {
        return None;
    }
    let before = Access::read(&roles::own(connector));
    let after = match edit {
        Edit::Step(level) if before.as_ref().map(|own| own.level) != Some(*level) => {
            Access::stepped(before.as_ref(), *level, connector)
        }
        Edit::Switch(switch) => {
            let mut after = before.clone().filter(|own| own.level > Level::NoAccess)?;
            switch.turn(&mut after);
            after
        }
        _ => return None,
    };
    Some(after.page_edits(before.as_ref(), connector))
}

fn from_the_card(connectors: &mut Connectors, connector: &Connector, edit: &Edit) -> bool {
    let mut done = false;
    for action in card_asks(connectors, connector, edit).unwrap_or_default() {
        done = match action {
            DoorAction::ChooseStep { connector, level } => connectors
                .choose_step(&connector, level, |grants| grants)
                .is_ok(),
            DoorAction::SetRights { connector, choices } => {
                connectors.choose_rights(&connector, &choices).is_ok()
            }
            other => panic!("карточка просит неизвестное этой проверке: {other:?}"),
        };
    }
    done
}

/// Ответы ядра по сетке. Путь есть только у файловых прав.
struct Answers(BTreeMap<(Right, Option<usize>, u64), Decision>);

fn answers(world: &World, connectors: &Connectors, id: &ConnectorId) -> Answers {
    answers_of(world, charter_of(connectors, id))
}

fn charter_of(connectors: &Connectors, id: &ConnectorId) -> Charter {
    let listing = &connectors.listing;
    let connector = listing.connectors.iter().find(|one| one.id == *id).unwrap();
    roles::charter(connector, &listing.roles)
}

/// Права по записи тем же путём, что и в программе: папки спрашивают у диска, а складывают по его ответам.
fn read_rights(charter: &Charter) -> Rights {
    let folders = reading::folders_of(charter).into_iter();
    let known = folders.map(|folder| {
        let answers = reading::ask(&DiskFiles, &folder);
        (folder, answers)
    });
    CardRights::from_known(&known.collect(), charter).rights
}

fn answers_of(world: &World, charter: Charter) -> Answers {
    let rights = read_rights(&charter);
    let files: Vec<RealPath> = world
        .files()
        .iter()
        .map(|file| RealPath::find(&DiskFiles, Path::new(file)).unwrap())
        .collect();
    let mut answers = BTreeMap::new();
    for right in ASKED {
        for time in world.times() {
            if roles::needs_folders(right) {
                for (at, file) in files.iter().enumerate() {
                    let decision = rights.decision_at(right, Some(file), time);
                    answers.insert((right, Some(at), time), decision);
                }
            } else {
                let decision = rights.decision_at(right, None, time);
                answers.insert((right, None, time), decision);
            }
        }
    }
    Answers(answers)
}

/// Чем больше, тем больше позволено.
fn rank(decision: Decision) -> u8 {
    match decision {
        Decision::Deny => 0,
        Decision::Ask => 1,
        Decision::Allow => 2,
    }
}

fn is_inside(path: &str, folder: &str) -> bool {
    Path::new(path).starts_with(folder)
}

fn is_listed(path: &str, folders: &[String]) -> bool {
    folders.iter().any(|folder| is_inside(path, folder))
}

/// Права, которые называет правка: только их решения она и вправе менять (папки и срок считаются отдельно).
fn named(edit: &Edit, before: &Connectors, id: &ConnectorId) -> Vec<Right> {
    let connector = before.list().iter().find(|one| one.id == *id).unwrap();
    let worn = roles::worn(connector, before.roles());
    let of_role: Vec<Right> = before
        .roles()
        .iter()
        .flat_map(|role| role.grants.iter().map(|grant| grant.right))
        .collect();
    let of_worn: Vec<Right> = match worn {
        Some(_) => of_role.clone(),
        None => Vec::new(),
    };
    let is_own = |right| connector.grants.iter().any(|own| own.right == right);
    match edit {
        Edit::SetRight(right, _) => vec![*right],
        Edit::Engineering(EngineeringAnswer::Allow) => vec![Right::Engineering],
        Edit::Step(_) => ASKED.to_vec(),
        Edit::Switch(switch) => switch.rights().to_vec(),
        // Своё слово о праве заслоняет роль: правка роли такого права не касается.
        Edit::RoleRight(right, _) if worn.is_some() && !is_own(*right) => vec![*right],
        Edit::RemoveRole | Edit::TakeOff => of_worn,
        // Надетая роль заменяет свои разрешения без запрета: это страница и говорит до нажатия.
        Edit::Wear => {
            let is_other = connector.role.as_ref().is_none_or(|own| own.0 != ROLE);
            let own = connector.grants.iter();
            let own = own.filter(|grant| is_other && grant.decision != Decision::Deny);
            let own = own.map(|grant| grant.right);
            of_role.iter().copied().chain(own).collect()
        }
        _ => Vec::new(),
    }
}

/// Что правка сама говорит о правах: щелчок в «All rights» или ручка карточки.
fn said(edit: &Edit, before: &Connectors, id: &ConnectorId) -> Vec<(Right, RightChoice)> {
    let connector = before.list().iter().find(|one| one.id == *id).unwrap();
    match edit {
        Edit::SetRight(right, choice) => vec![(*right, *choice)],
        Edit::Switch(_) => {
            let asked = card_asks(before, connector, edit).unwrap_or_default();
            let choices = asked.into_iter().flat_map(|action| match action {
                DoorAction::SetRights { choices, .. } => choices,
                _ => Vec::new(),
            });
            choices.collect()
        }
        _ => Vec::new(),
    }
}

/// Названному праву сверяют сам ответ. Выбранного не превышают нигде; а где право уже было (или своих строк о нём не было
/// вовсе), ядро отвечает ровно выбранное.
fn judge_said(
    world: &World,
    (choices, record): (&[(Right, RightChoice)], &Connector),
    (before, after): (&Answers, &Answers),
) -> Option<String> {
    let files = world.files();
    for (key @ (right, at, time), was) in &before.0 {
        let chosen = choices.iter().find(|(named, _)| named == right);
        // Чего ждут, называют здесь сами: взятое у проверяемого кода повторило бы его ошибку.
        let wanted = match chosen.map(|(_, choice)| *choice) {
            Some(RightChoice::Deny) => Decision::Deny,
            Some(RightChoice::Ask) => Decision::Ask,
            Some(RightChoice::Allow) => Decision::Allow,
            Some(RightChoice::Usual) | None => continue,
        };
        let file = at.map(|at| files[at].as_str());
        let is_outside = file.is_some_and(|file| !is_listed(file, &record.folders));
        let is_over = record.until.is_some_and(|until| *time >= until);
        if is_outside || is_over {
            continue;
        }
        let mut own = record.grants.iter().filter(|own| own.right == *right);
        let is_fresh = own.all(|own| own.decision == Decision::Deny);
        let now = after.0[key];
        let is_owed = *was != Decision::Deny || is_fresh;
        if rank(now) > rank(wanted) || (is_owed && now != wanted) {
            let later = (time - world.now) / HOUR;
            let file = file.map(|file| file.replace(&world.folder(""), ""));
            return Some(format!(
                "ответ не тот, что выбран: {right:?} {file:?} через {later} ч выбрали {wanted:?}, стало {now:?}"
            ));
        }
    }
    None
}

/// Отнятое правкой, наложенное на прежнюю запись, даёт то, что действует, пока правка не в файле: нигде не шире ни прежней
/// записи, ни новой, а где правка ничего не отнимала — ровно прежнее.
fn judge_held(
    world: &World,
    edit: &Edit,
    (before, after): (&Connectors, &Connectors),
    id: &ConnectorId,
    (was, now): (&Answers, &Answers),
) -> Option<String> {
    // Что именно просили, держание различает только у папки.
    let action = match edit {
        Edit::RemoveFolder(folder) => DoorAction::RemoveFolder {
            connector: id.clone(),
            folder: folder.clone(),
        },
        Edit::AddFolder(folder) => DoorAction::AddFolder {
            connector: id.clone(),
            folder: folder.clone(),
        },
        _ => DoorAction::ForgetTurnedAway,
    };
    let taken = holds::taken(&action, &before.listing, &after.listing);
    let taken: Vec<&Taken> = taken.iter().map(|(_, taken)| taken).collect();
    // У отключённого прав нет вовсе: это держат не записью.
    if taken.iter().any(|taken| matches!(taken, Taken::Program)) {
        return None;
    }
    let held = answers_of(world, holds::narrow(charter_of(before, id), &taken));
    let files = world.files();
    for (key @ (right, at, time), held) in &held.0 {
        let (former, latter) = (was.0[key], now.0[key]);
        // Добавление ждёт записи: что оно потом сузит в соседней строке, человек не отнимал.
        let most = match edit {
            Edit::AddFolder(_) => rank(former),
            _ => rank(former).min(rank(latter)),
        };
        let is_wider = rank(*held) > most;
        let is_lost = rank(latter) >= rank(former) && *held != former;
        if is_wider || is_lost {
            let file = at.map(|at| files[at].replace(&world.folder(""), ""));
            let later = (time - world.now) / HOUR;
            let why = match is_wider {
                true => "держание шире",
                false => "держит не отнятое",
            };
            return Some(format!(
                "{why}: {right:?} {file:?} через {later} ч было {former:?}, стало {latter:?}, а держит {held:?}; {taken:?}"
            ));
        }
    }
    None
}

/// Что правке можно: `None` — расхождение, названное её словами; иначе — почему нельзя.
fn judge(
    world: &World,
    edit: &Edit,
    (before, unbounded): (&Answers, &Answers),
    after: &Answers,
    (names, record): (&[Right], &Connector),
) -> Option<String> {
    let files = world.files();
    for (key @ (right, at, time), was) in &before.0 {
        let now = after.0[key];
        let file = at.map(|at| files[at].as_str());
        let is_outside = file.is_some_and(|file| !is_listed(file, &record.folders));
        let is_over = record.until.is_some_and(|until| *time >= until);
        let wanted = match edit {
            Edit::SetUntil(until) if until.is_some_and(|until| *time >= until) => {
                (now == Decision::Deny).then_some(()).ok_or("пережило срок")
            }
            Edit::SetUntil(_) => (now == unbounded.0[key])
                .then_some(())
                .ok_or("срок тронул не только срок"),
            // Добавленная названа: в ней решения меняются, как скажут строки записи, но не дальше общего срока.
            Edit::AddFolder(folder) if file.is_some_and(|file| is_inside(file, folder)) => {
                (!is_over || now == Decision::Deny)
                    .then_some(())
                    .ok_or("добавленная папка пережила срок")
            }
            Edit::RemoveFolder(folder)
                if file.is_some_and(|file| {
                    let rest = record.folders.iter().filter(|own| *own != folder);
                    let rest: Vec<String> = rest.cloned().collect();
                    is_inside(file, folder) && !is_listed(file, &rest)
                }) =>
            {
                (now == Decision::Deny)
                    .then_some(())
                    .ok_or("убранная папка открыта")
            }
            _ if !names.contains(right) => (now == *was).then_some(()).ok_or("тронуто неназванное"),
            _ if is_over => (now == Decision::Deny)
                .then_some(())
                .ok_or("названное пережило общий срок"),
            _ if is_outside => (now == Decision::Deny)
                .then_some(())
                .ok_or("названное открылось вне папок"),
            _ => Ok(()),
        };
        if let Err(why) = wanted {
            let later = (time - world.now) / HOUR;
            let file = file.map(|file| file.replace(&world.folder(""), ""));
            return Some(format!(
                "{why}: {right:?} {file:?} через {later} ч было {was:?}, стало {now:?}"
            ));
        }
    }
    None
}

/// Поля записи, которых правка не называла, остаются теми же.
fn judge_record(edit: &Edit, before: &Connector, after: &Connector) -> Option<&'static str> {
    let is_of_folders = matches!(edit, Edit::AddFolder(_) | Edit::RemoveFolder(_));
    if !is_of_folders && before.folders != after.folders {
        return Some("список папок изменила правка, которая папок не называет");
    }
    match edit {
        Edit::SetUntil(until) if after.until != *until => return Some("срок записан не тот"),
        Edit::SetUntil(_) => {}
        // Ступень берёт срок с карточки и только укорачивает его.
        Edit::Step(_) => {
            let is_longer = before
                .until
                .is_some_and(|former| after.until.is_none_or(|now| now > former));
            if is_longer {
                return Some("ступень продлила срок");
            }
        }
        _ if before.until != after.until => {
            return Some("срок изменила правка, которая срока не называет");
        }
        _ => {}
    }
    let is_of_role = matches!(
        edit,
        Edit::Wear | Edit::TakeOff | Edit::RemoveRole | Edit::MakeRole
    );
    (!is_of_role && before.role != after.role).then_some("роль изменила не названная роль")
}

/// Те же записи с добавленной папкой, которой ничего не называло.
fn with_untouched(world: &World, connectors: &Connectors, id: &ConnectorId) -> Connectors {
    let mut connectors = copy(connectors);
    let folder = Edit::AddFolder(world.folder(UNTOUCHED));
    assert!(apply(&mut connectors, id, &folder));
    connectors
}

/// Что помнит запись: в новой папке «спрашивать» и «нет» после правки те же, что дала бы она без правки, — кроме названного.
/// Забыть «да» можно: это только сужает.
fn judge_memory(
    world: &World,
    edit: &Edit,
    (before, after): (&Connectors, &Connectors),
    (id, names): (&ConnectorId, &[Right]),
) -> Option<String> {
    // «Убрана роль» и «надета» называют права, а не память о папках: их смотрит сетка выше.
    let probed = answers(world, &with_untouched(world, before, id), id);
    let after_probed = answers(world, &with_untouched(world, after, id), id);
    let mut unbounded = copy(before);
    unbounded.listing.connector(id).unwrap().until = None;
    let unbounded = answers(world, &with_untouched(world, &unbounded, id), id);
    let untouched = world.folder(UNTOUCHED);
    let files = world.files();
    for (key @ (right, at, time), was) in &probed.0 {
        let Some(file) = at.map(|at| files[at].as_str()) else {
            continue;
        };
        if !is_inside(file, &untouched) || names.contains(right) {
            continue;
        }
        let wanted = match edit {
            Edit::SetUntil(Some(until)) if time >= until => Decision::Deny,
            Edit::SetUntil(_) => unbounded.0[key],
            _ => *was,
        };
        let now = after_probed.0[key];
        if now != wanted && wanted != Decision::Allow {
            let later = (time - world.now) / HOUR;
            return Some(format!(
                "запись помнит другое: {right:?} в новой папке через {later} ч вышло бы {wanted:?}, а выйдет {now:?}"
            ));
        }
    }
    None
}

/// Убранная папка не получает больше, чем любая из списка.
fn judge_removed(
    world: &World,
    gone: &[String],
    record: &Connector,
    after: &Answers,
) -> Option<String> {
    let files = world.files();
    for folder in gone {
        let file = format!("{folder}/f");
        let Some(at) = files.iter().position(|own| *own == file) else {
            continue;
        };
        for right in [Right::ReadFiles, Right::WriteFiles] {
            for time in world.times() {
                let here = after.0[&(right, Some(at), time)];
                let elsewhere = files
                    .iter()
                    .enumerate()
                    .filter(|(_, own)| is_listed(own, &record.folders) && !is_inside(own, folder));
                let most = elsewhere
                    .map(|(at, _)| rank(after.0[&(right, Some(at), time)]))
                    .max();
                if rank(here) > most.unwrap_or(0) {
                    let file = file.replace(&world.folder(""), "");
                    return Some(format!(
                        "убранная папка ожила: {right:?} {file} {here:?}, а в папках списка меньше"
                    ));
                }
            }
        }
    }
    None
}

/// Одна жизнь записи: до восьми правок подряд, после каждой — все проверки. Возвращает первое расхождение.
fn life(world: &World, seed: u64) -> Option<(String, String)> {
    let mut dice = Dice::new(seed);
    let mut connectors = written(&mut dice, world);
    let id = connectors.list()[0].id.clone();
    // Роль могли переименовать правками: она одна и с постоянным номером.
    let mut gone: Vec<String> = Vec::new();
    let mut history = Vec::new();
    for _ in 0..STEPS {
        let record = connectors.list()[0].clone();
        let edit = edit(&mut dice, world, &record);
        let before = copy(&connectors);
        if !apply(&mut connectors, &id, &edit) {
            continue;
        }
        history.push(edit.clone());
        let failed = |why: String| {
            let short = format!("{history:?}").replace(&world.folder(""), "");
            let roles = serde_json::to_string(before.roles()).unwrap();
            let record = serde_json::to_string(&record).unwrap();
            let story =
                format!("зерно {seed}: {short}\n{record}\n{roles}").replace(&world.folder(""), "");
            let kind = format!("{edit:?}");
            let kind = kind.split(['(', ' ']).next().unwrap_or_default().to_owned();
            let class = why.split(':').next().unwrap_or_default().to_owned();
            Some((format!("{kind} / {class}"), format!("{why}\n{story}")))
        };
        let names = named(&edit, &before, &id);
        if let Some(why) = judge_record(&edit, &record, &connectors.list()[0]) {
            return failed(why.to_owned());
        }
        let was = answers(world, &before, &id);
        let mut unbounded = copy(&before);
        unbounded.listing.connector(&id).unwrap().until = None;
        let unbounded = answers(world, &unbounded, &id);
        let now = answers(world, &connectors, &id);
        let grid = (&was, &unbounded);
        if let Some(why) = judge(world, &edit, grid, &now, (&names, &record)) {
            return failed(why);
        }
        let choices = said(&edit, &before, &id);
        if let Some(why) = judge_said(world, (&choices, &record), (&was, &now)) {
            return failed(why);
        }
        if let Some(why) = judge_held(world, &edit, (&before, &connectors), &id, (&was, &now)) {
            return failed(why);
        }
        if let Some(why) = judge_memory(world, &edit, (&before, &connectors), (&id, &names)) {
            return failed(why);
        }
        match &edit {
            Edit::RemoveFolder(folder) if !is_listed(folder, &connectors.list()[0].folders) => {
                gone.push(folder.clone());
            }
            // Названная снова перестаёт быть убранной: и сама, и её вложенная.
            Edit::AddFolder(added) => {
                gone.retain(|folder| !is_inside(added, folder));
            }
            _ => {}
        }
        if let Some(why) = judge_removed(world, &gone, &connectors.list()[0], &now) {
            return failed(why);
        }
    }
    None
}

#[test]
fn an_edit_changes_only_what_it_names() {
    let world = World::new();
    let mut broken: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for seed in 0..LIVES {
        if let Some((kind, why)) = life(&world, seed) {
            // Из каждого рода оставляют самый короткий рассказ.
            let known = broken.entry(kind).or_insert((0, why.clone()));
            known.0 += 1;
            if why.len() < known.1.len() {
                known.1 = why;
            }
        }
    }
    let told: Vec<String> = broken
        .into_iter()
        .map(|(kind, (count, why))| format!("--- {kind}: {count}\n{why}"))
        .collect();
    assert!(told.is_empty(), "закон нарушен:\n{}", told.join("\n"));
}
