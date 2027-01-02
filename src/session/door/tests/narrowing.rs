//! Сужение никогда не расширяет: после любого «убрать» программе можно не больше прежнего. Что ей можно, спрашивают у ядра, а не у
//! списка коннекторов.
use super::*;
use crate::session::door::{RightChoice, RoleId};
use protocol::{Grant, Scope};
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

fn done(program: &Program, action: DoorAction) {
    assert_eq!(
        program.desk.carry_out(action.clone()),
        Ok(DoorAnswer::Done),
        "{action:?}"
    );
}

fn role_of(program: &Program, name: &str) -> RoleId {
    let roles = program.desk.view().roles;
    let found = roles.into_iter().find(|own| own.role.name == name);
    found.expect("такая роль заведена").role.id
}

/// Настоящие папки проверки: права читают их с диска.
struct Places {
    /// Корень всех проверяемых путей.
    _folder: TempDir,
    /// Папки, которые программе называют.
    named: [String; 2],
    /// Где спрашивают, можно ли: сами папки, вложенные в них и посторонняя.
    probes: Vec<String>,
}

impl Places {
    fn new(folder: TempDir) -> Self {
        let make = |name: &str| {
            let path = folder.path().join(name);
            std::fs::create_dir_all(&path).unwrap();
            path.display().to_string()
        };
        let named = [make("a"), make("b")];
        let probes = vec![
            named[0].clone(),
            make("a/inner"),
            named[1].clone(),
            make("b/inner"),
            make("c"),
        ];
        Self {
            _folder: folder,
            named,
            probes,
        }
    }
}

fn file_grant(right: Right, folders: &[&String]) -> Grant {
    Grant {
        right,
        decision: Decision::Allow,
        scope: Scope {
            folders: folders.iter().map(|own| (*own).clone()).collect(),
            ..Scope::default()
        },
    }
}

/// Насколько открыто право в этом месте: 0 — нет, 1 — спросят, 2 — можно. `place` `None` — право не о файлах.
fn openness(grants: &[Grant], right: Right, place: Option<&str>) -> u8 {
    let here = |grant: &&Grant| {
        let folders = &grant.scope.folders;
        grant.right == right
            && (folders.is_empty()
                || place.is_some_and(|place| {
                    folders.iter().any(|own| Path::new(place).starts_with(own))
                }))
    };
    let rows: Vec<&Grant> = grants.iter().filter(here).collect();
    if rows.iter().any(|own| own.decision == Decision::Deny) {
        return 0;
    }
    let rank = |own: &&Grant| match own.decision {
        Decision::Allow => 2,
        Decision::Ask => 1,
        _ => 0,
    };
    rows.iter().map(rank).max().unwrap_or(0)
}

/// Что стало можно сверх прежнего. Пусто — ничего.
fn widened(before: &[Grant], after: &[Grant], places: &Places) -> Vec<(Right, Option<String>)> {
    let mut more = Vec::new();
    for right in Right::ALL.iter().copied() {
        let asked: Vec<Option<&str>> = match right {
            Right::ReadFiles | Right::WriteFiles => {
                places.probes.iter().map(|own| Some(own.as_str())).collect()
            }
            _ => vec![None],
        };
        for place in asked {
            if openness(after, right, place) > openness(before, right, place) {
                more.push((right, place.map(str::to_owned)));
            }
        }
    }
    more
}

/// Чтение открыто в одной папке, запись — в другой, а роль разрешает запись. Убрали папку записи — писать стало нельзя вовсе, а не
/// «как в роли» в оставшейся.
#[test]
fn removing_the_folder_of_writing_does_not_open_another_through_the_role() {
    let places = Places::new(TempDir::new("door-narrow-files"));
    let storage = TempDir::new("door-narrow");
    let program = Program::over(&storage);
    let [reads, writes] = &places.named;
    let (model, _) = program.add("Model", Level::Edit);
    let access = Access {
        folders: vec![reads.clone()],
        ..Access::usual(Level::Edit)
    };
    program.let_do(&model, access);
    let name = "Writer".to_owned();
    done(&program, DoorAction::MakeRole { name, from: model });

    let (own, _) = program.add("Own", Level::Watch);
    let connector = own.clone();
    let role = Some(role_of(&program, "Writer"));
    done(&program, DoorAction::Wear { connector, role });
    let grants = vec![
        file_grant(Right::ReadFiles, &[reads]),
        file_grant(Right::WriteFiles, &[writes]),
    ];
    let connector = own.clone();
    done(&program, DoorAction::SetGrants { connector, grants });
    let before = program.rights_in_the_core(&own);

    let connector = own.clone();
    let folders = vec![reads.clone()];
    done(&program, DoorAction::SetFolders { connector, folders });
    let after = program.rights_in_the_core(&own);
    assert_eq!(widened(&before, &after, &places), []);
}

/// Программа с ролью «пиши в моих папках», у которой своя строка о записи и единственная папка.
fn writer_of(program: &Program, folder: &String, decision: Decision) -> ConnectorId {
    let (model, _) = program.add("Model", Level::Edit);
    let access = Access {
        folders: vec![folder.clone()],
        ..Access::usual(Level::Edit)
    };
    program.let_do(&model, access);
    let name = "Writer".to_owned();
    done(program, DoorAction::MakeRole { name, from: model });
    let (own, _) = program.add("Own", Level::Watch);
    let connector = own.clone();
    let role = Some(role_of(program, "Writer"));
    done(program, DoorAction::Wear { connector, role });
    let connector = own.clone();
    let grants = vec![Grant {
        decision,
        ..file_grant(Right::WriteFiles, &[folder])
    }];
    done(program, DoorAction::SetGrants { connector, grants });
    own
}

fn set_folders(program: &Program, connector: &ConnectorId, folders: &[&String]) {
    let connector = connector.clone();
    let folders = folders.iter().map(|own| (*own).clone()).collect();
    done(program, DoorAction::SetFolders { connector, folders });
}

/// Насколько открыта запись в первой и во второй из названных папок.
fn writing(program: &Program, connector: &ConnectorId, places: &Places) -> [u8; 2] {
    let rights = program.rights_in_the_core(connector);
    places
        .named
        .each_ref()
        .map(|place| openness(&rights, Right::WriteFiles, Some(place)))
}

/// Убрали последнюю папку разрешения — новая папка возвращает «спрашивать», и ровно в неё: его строка помнит сама, и переживает
/// перезапуск. «Да» убранной папки забывают: запомненное расширение ожило бы другой дорогой.
#[test]
fn a_folder_added_back_returns_only_what_narrows() {
    for (decision, level) in [(Decision::Allow, 0), (Decision::Ask, 1)] {
        let places = Places::new(TempDir::new("door-back-files"));
        let storage = TempDir::new("door-back");
        let [first, second] = &places.named;
        let program = Program::over(&storage);
        let own = writer_of(&program, first, decision);
        set_folders(&program, &own, &[]);
        assert_eq!(writing(&program, &own, &places), [0, 0]);
        drop(program);

        let program = Program::over(&storage);
        set_folders(&program, &own, &[second]);
        assert_eq!(writing(&program, &own, &places), [0, level], "{decision:?}");
    }
}

/// Слово человека о праве сильнее памяти о папке: сказал «No» переключателем — новая папка права не включает.
#[test]
fn a_folder_does_not_lift_the_no_a_person_has_said() {
    let places = Places::new(TempDir::new("door-said-files"));
    let storage = TempDir::new("door-said");
    let [first, second] = &places.named;
    let program = Program::over(&storage);
    let own = writer_of(&program, first, Decision::Allow);
    set_folders(&program, &own, &[]);
    let (connector, right, choice) = (own.clone(), Right::WriteFiles, RightChoice::Deny);
    done(
        &program,
        DoorAction::SetRight {
            connector,
            right,
            choice,
        },
    );
    set_folders(&program, &own, &[second]);
    assert_eq!(writing(&program, &own, &places), [0, 0]);
    // Окно говорит об этом рядом с папкой.
    let view = program.desk.view();
    let known = view.connectors.iter().find(|one| one.connector.id == own);
    let rulings = &known.expect("коннектор на месте").rulings;
    let told: Vec<&str> = rulings
        .iter()
        .filter_map(crate::ui::connections::words::folder_unused)
        .collect();
    assert_eq!(
        told,
        ["Writing files is off. Turn it on to use this folder."]
    );
}

/// Простой повторяемый генератор: цепочку с бедой можно повторить по её номеру.
struct Dice(u64);

impl Dice {
    fn under(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % bound as u64) as usize
    }

    /// Какие-то из названных папок, порой ни одной.
    fn some_of<'a>(&mut self, folders: &'a [String]) -> Vec<&'a String> {
        let mask = self.under(1 << folders.len());
        let chosen = folders.iter().enumerate();
        let chosen = chosen.filter(|(number, _)| mask & (1 << number) != 0);
        chosen.map(|(_, folder)| folder).collect()
    }
}

/// Сколько разных цепочек и сколько шагов в каждой. Не настройка: это объём самой проверки.
const CHAINS: u64 = 40;
const STEPS: usize = 60;

const FILES: [Right; 2] = [Right::ReadFiles, Right::WriteFiles];

struct World<'a> {
    program: &'a Program,
    own: ConnectorId,
    places: &'a Places,
    roles_made: u32,
    /// Сколько было «убрать»: цепочки без них ничего не проверяют.
    removals: u32,
}

impl World<'_> {
    fn connector(&self) -> crate::session::door::Connector {
        let view = self.program.desk.view();
        let mut known = view.connectors.into_iter();
        let own = known.find(|one| one.connector.id == self.own);
        own.expect("коннектор на месте").connector
    }

    /// Действие человека, после которого чего-то может и прибавиться.
    fn add_something(&mut self, dice: &mut Dice) {
        let connector = self.own.clone();
        let action = match dice.under(6) {
            0 => {
                let mut grants = Vec::new();
                for right in FILES {
                    let folders = dice.some_of(&self.places.named);
                    if !folders.is_empty() {
                        grants.push(file_grant(right, &folders));
                    }
                }
                DoorAction::SetGrants { connector, grants }
            }
            1 => {
                let folders = dice.some_of(&self.places.named);
                let folders = folders.into_iter().cloned().collect();
                let access = Access {
                    folders,
                    ..Access::usual(Level::ALL[dice.under(Level::ALL.len())])
                };
                let grants = access.grants();
                DoorAction::SetGrants { connector, grants }
            }
            2 => {
                self.roles_made += 1;
                let name = format!("Role {}", self.roles_made);
                // Роль, списанная с коннектора без единой разрешающей строки, тоже бывает: тогда в ней пусто.
                DoorAction::MakeRole {
                    name,
                    from: connector,
                }
            }
            3 => {
                let roles = self.program.desk.view().roles;
                if roles.is_empty() {
                    return;
                }
                let role = Some(roles[dice.under(roles.len())].role.id.clone());
                DoorAction::Wear { connector, role }
            }
            4 => {
                let folders = dice.some_of(&self.places.named);
                let folders = folders.into_iter().cloned().collect();
                DoorAction::SetFolders { connector, folders }
            }
            _ => {
                let right = FILES[dice.under(FILES.len())];
                let choices = [RightChoice::Allow, RightChoice::Ask, RightChoice::Usual];
                let choice = choices[dice.under(choices.len())];
                DoorAction::SetRight {
                    connector,
                    right,
                    choice,
                }
            }
        };
        // Разрешить файлы, когда папок взять негде, или надеть убранную роль окно не даст — и здесь это не беда.
        let _ = self.program.desk.carry_out(action);
    }

    /// Действие человека со словом «убрать».
    fn removal(&self, dice: &mut Dice) -> Option<DoorAction> {
        let connector = self.own.clone();
        let known = self.connector();
        Some(match dice.under(5) {
            0 | 1 if !known.folders.is_empty() => {
                let mut folders = known.folders.clone();
                folders.remove(dice.under(folders.len()));
                DoorAction::SetFolders { connector, folders }
            }
            2 if known.role.is_some() => DoorAction::Wear {
                connector,
                role: None,
            },
            3 => DoorAction::RemoveRole(known.role?),
            4 if known.until.is_none() => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                let until = Some(now.as_secs() + 3600);
                DoorAction::SetUntil { connector, until }
            }
            _ => return None,
        })
    }

    fn step(&mut self, dice: &mut Dice, chain: u64) {
        if dice.under(3) > 0 {
            self.add_something(dice);
            return;
        }
        let Some(action) = self.removal(dice) else {
            return;
        };
        let before = self.program.rights_in_the_core(&self.own);
        let known = self.connector();
        done(self.program, action.clone());
        let after = self.program.rights_in_the_core(&self.own);
        assert_eq!(
            widened(&before, &after, self.places),
            [],
            "цепочка {chain}: {action:?} поверх {known:?}\nбыло {before:?}\nстало {after:?}"
        );
        self.removals += 1;
    }
}

#[test]
fn no_removal_ever_widens_what_a_program_may() {
    let places = Places::new(TempDir::new("door-narrow-random-files"));
    let mut removals = 0;
    for chain in 0..CHAINS {
        let storage = TempDir::new("door-narrow-random");
        let program = Program::over(&storage);
        let (own, _) = program.add("Own", Level::Edit);
        let mut world = World {
            program: &program,
            own,
            places: &places,
            roles_made: 0,
            removals: 0,
        };
        let mut dice = Dice(chain);
        for _ in 0..STEPS {
            world.step(&mut dice, chain);
        }
        removals += world.removals;
    }
    assert!(removals > 100, "{removals}");
}

/// «All rights» показывает действующее: вопрос, который помнит только убранную папку, не выдаёт себя за нынешний ответ.
#[test]
fn a_question_left_from_a_removed_folder_is_not_shown_as_the_answer() {
    let places = Places::new(TempDir::new("door-spoken-files"));
    let storage = TempDir::new("door-spoken");
    let [first, _] = &places.named;
    let program = Program::over(&storage);
    let own = writer_of(&program, first, Decision::Ask);
    // Свои права, без роли: то, что переключатели называют словом самой программы.
    let connector = own.clone();
    done(
        &program,
        DoorAction::Wear {
            connector,
            role: None,
        },
    );
    let said = |program: &Program| {
        let spoken = program.seen(&own).spoken;
        let writing = spoken
            .iter()
            .filter(|grant| grant.right == Right::WriteFiles);
        writing.map(|grant| grant.decision).collect::<Vec<_>>()
    };
    let grants = vec![Grant {
        decision: Decision::Ask,
        ..file_grant(Right::WriteFiles, &[first])
    }];
    let connector = own.clone();
    done(&program, DoorAction::SetGrants { connector, grants });
    assert_eq!(said(&program), [Decision::Ask]);
    set_folders(&program, &own, &[]);
    assert_eq!(said(&program), [Decision::Deny]);
}
