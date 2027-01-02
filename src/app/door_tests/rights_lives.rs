//! Случайные жизни страницы Connections: человек щёлкает по ней как попало, закрывает редактор, правит файл руками. После
//! каждого шага карточку читают, как читает её человек, и сверяют с тем, что на самом деле даёт ядро.
//!
//! Зерно жизни печатается и повторяется: `FASTICREATOR_RIGHTS_FROM=<зерно> FASTICREATOR_RIGHTS_LIVES=1`. Неудачную цепочку
//! укорачивают, выбрасывая шаги, пока беда того же рода повторяется.

use super::*;
use crate::{
    app::random_edits_tests::{Dice, side_by_side},
    workspace::SettingsHome,
};
use judge::{Finding, Open};
use page::Shown;
use std::collections::BTreeMap;
use steps::{Loss, Step};

mod judge;
mod page;
mod steps;

/// Сколько жизней и шагов проходят без переменных окружения. Не настройка: это объём самой проверки.
const LIVES: u64 = 80;
const STEPS: usize = 40;

/// Две папки, которые программе называют.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Folder {
    A,
    B,
}

impl Folder {
    const ALL: [Self; 2] = [Self::A, Self::B];
}

struct World {
    /// Здесь лежат настройки и рядом с ними `connectors.json`.
    home: TempDir,
    bench: Bench,
    folders: [String; 2],
    programs: Vec<String>,
    /// Чья карточка раскрыта.
    focus: usize,
    roles_made: u32,
    /// Что карточка показывала после прошлого шага.
    seen: Shown,
}

fn window_over(home: &TempDir) -> Bench {
    let window = Window::with_settings(SettingsHome::at(home.file("workspace.toml")));
    let mut bench = Bench::around(window);
    open_page(&mut bench.window);
    bench
}

impl World {
    fn new() -> Self {
        let home = TempDir::new("rights-life");
        let folders = Folder::ALL.map(|folder| {
            let path = home.path().join(format!("{folder:?}"));
            std::fs::create_dir_all(&path).unwrap();
            path.display().to_string()
        });
        let bench = window_over(&home);
        let mut world = Self {
            home,
            bench,
            folders,
            programs: Vec::new(),
            focus: 0,
            roles_made: 0,
            seen: Shown::default(),
        };
        assert!(
            world.add_program(),
            "программа не завелась кнопками страницы"
        );
        world.seen = world.read();
        world
    }

    fn read(&mut self) -> Shown {
        page::read(
            &self.bench.window,
            &self.programs[self.focus],
            &self.folders,
        )
    }

    fn connector(&mut self, program: &str) -> Option<ConnectorId> {
        let view = self.bench.window.app().door_view();
        let mut known = view.connectors.into_iter();
        let found = known.find(|one| one.connector.name == program);
        found.map(|one| one.connector.id)
    }

    fn role_names(&mut self) -> Vec<String> {
        let roles = self.bench.window.app().door_view().roles;
        roles.into_iter().map(|one| one.role.name).collect()
    }

    /// Закрывает редактор и открывает снова; между этим файл могут поправить.
    fn reopen(&mut self, loss: Option<Loss>) {
        let file = self.home.file("connectors.json");
        // Прежнее окно уходит первым: двум редакторам над одним списком тут делать нечего.
        let spare = Window::new();
        drop(std::mem::replace(&mut self.bench.window, spare));
        if let Some(loss) = loss {
            let text = std::fs::read_to_string(&file).unwrap();
            let mut written: Value = serde_json::from_str(&text).unwrap();
            lose(&mut written, loss, self.focus);
            std::fs::write(&file, serde_json::to_vec_pretty(&written).unwrap()).unwrap();
        }
        self.bench = window_over(&self.home);
        self.show_everything();
    }

    fn open_all(&mut self) -> Vec<Open> {
        let view = self.bench.window.app().door_view();
        let programs = self.programs.iter();
        programs
            .map(|program| judge::open_to(&view, program, &self.folders))
            .collect()
    }

    /// Делает шаг и судит его. `None` — шагу не за что было взяться. Беды не обрывают жизнь: иначе самая частая заслонила бы
    /// все остальные.
    fn step(&mut self, step: Step) -> Option<Vec<Finding>> {
        if !self.act(step) {
            return None;
        }
        self.show_everything();
        self.seen = self.read();
        let after = self.open_all();
        let beyond = judge::beyond_the_page(&self.seen, &after[self.focus], step);
        Some(beyond.into_iter().collect())
    }
}

/// Убирает из файла то, чего в нём «не дописали».
fn lose(file: &mut Value, loss: Loss, number: usize) {
    if loss == Loss::RoleList {
        file.as_object_mut().unwrap().remove("roles");
        return;
    }
    if loss == Loss::OldVersion {
        file["version"] = json!(1);
        file.as_object_mut().unwrap().remove("roles");
        for connector in file["connectors"].as_array_mut().unwrap() {
            let connector = connector.as_object_mut().unwrap();
            for field in ["role", "engineering"] {
                connector.remove(field);
            }
        }
        return;
    }
    let Some(connector) = file["connectors"][number].as_object_mut() else {
        return;
    };
    match loss {
        Loss::FolderList => {
            connector.remove("folders");
        }
        Loss::Term => {
            connector.remove("until");
        }
        Loss::TermPassed => {
            connector.insert("until".to_owned(), json!(1));
        }
        Loss::WornRole => {
            connector.remove("role");
        }
        Loss::Grant => {
            if let Some(grants) = connector.get_mut("grants").and_then(Value::as_array_mut) {
                grants.pop();
            }
        }
        Loss::RoleList | Loss::OldVersion => unreachable!("разобраны выше"),
    }
}

/// Род беды вместе с цепочкой: такая же по виду беда после удалённой роли — отдельный разговор и не должна теряться за той,
/// у которой причина другая.
fn kind_in(chain: &[Step], kind: &str) -> String {
    let had_deleted_role = chain.iter().any(|step| matches!(step, Step::DeleteRole(_)));
    match had_deleted_role {
        true => format!("{kind}, после удаления роли"),
        false => kind.to_owned(),
    }
}

/// Беда и шаги, которыми до неё дошли.
struct Failed {
    seed: u64,
    chain: Vec<Step>,
    finding: Finding,
}

/// Одна случайная жизнь: по первой беде каждого рода.
fn live(seed: u64) -> Vec<Failed> {
    let mut world = World::new();
    let mut dice = Dice::of(seed);
    let mix = steps::Mix::of(&mut dice);
    let mut chain = Vec::new();
    let mut found: Vec<Failed> = Vec::new();
    // Не всё, что выпало, делается: шаг, которому не за что взяться, в цепочку не идёт и следом за собой ничего не ведёт.
    while chain.len() < STEPS {
        let follows = mix.follows(&mut dice, chain.last().copied(), &world.seen);
        let step = follows.unwrap_or_else(|| mix.next(&mut dice));
        let Some(findings) = world.step(step) else {
            continue;
        };
        chain.push(step);
        for finding in findings {
            let kind = kind_in(&chain, &finding.kind);
            let mut known = found.iter();
            if known.all(|one| kind_in(&one.chain, &one.finding.kind) != kind) {
                found.push(Failed {
                    seed,
                    chain: chain.clone(),
                    finding,
                });
            }
        }
    }
    found
}

/// Повторяет цепочку и отвечает, на каком шаге случилась беда этого рода.
fn replay(chain: &[Step], kind: &str) -> Option<(usize, Finding)> {
    let mut world = World::new();
    for (number, step) in chain.iter().enumerate() {
        let findings = world.step(*step).unwrap_or_default();
        let mut of_kind = findings.into_iter().filter(|one| one.kind == kind);
        if let Some(finding) = of_kind.next() {
            return Some((number + 1, finding));
        }
    }
    None
}

/// Выбрасывает шаги кусками, всё меньшими, пока беда держится.
fn shorten(mut failed: Failed) -> Failed {
    let mut size = failed.chain.len() / 2;
    while size > 0 {
        let mut start = 0;
        while start < failed.chain.len() {
            let mut shorter = failed.chain.clone();
            shorter.drain(start..(start + size).min(shorter.len()));
            match replay(&shorter, &failed.finding.kind) {
                Some((length, finding)) => {
                    shorter.truncate(length);
                    failed.chain = shorter;
                    failed.finding = finding;
                }
                None => start += size,
            }
        }
        size /= 2;
    }
    failed
}

fn number(name: &str) -> Option<u64> {
    let written = std::env::var(name).ok()?;
    Some(
        written
            .parse()
            .unwrap_or_else(|_| panic!("{name} не число: {written}")),
    )
}

#[test]
fn the_page_never_shows_less_than_a_program_may_do() {
    let from = number("FASTICREATOR_RIGHTS_FROM").unwrap_or(0);
    let lives = number("FASTICREATOR_RIGHTS_LIVES").unwrap_or(LIVES);
    let mut found: Vec<Failed> = Vec::new();
    // Жизни друг от друга не зависят: идут по нескольку разом, а разбирают их по порядку зёрен, поэтому итог тот же.
    for failed in side_by_side((from..from + lives).collect(), live)
        .into_iter()
        .flatten()
    {
        // Беду одного рода разбирают один раз.
        let kind = kind_in(&failed.chain, &failed.finding.kind);
        let mut known = found.iter();
        if known.all(|one| kind_in(&one.chain, &one.finding.kind) != kind) {
            eprintln!("зерно {}: {kind} {:?}", failed.seed, failed.chain);
            found.push(failed);
        }
    }
    let mut told: BTreeMap<String, String> = BTreeMap::new();
    for failed in side_by_side(found, shorten) {
        // Укороченная цепочка могла обойтись без удаления роли: тогда это та же беда, что и без него.
        let kind = kind_in(&failed.chain, &failed.finding.kind);
        let story = format!(
            "— {kind} (FASTICREATOR_RIGHTS_FROM={} FASTICREATOR_RIGHTS_LIVES=1)\n  {}\n  шаги: {:?}",
            failed.seed, failed.finding.told, failed.chain
        );
        told.entry(kind).or_insert(story);
    }
    let told: Vec<String> = told.into_values().collect();
    assert!(
        told.is_empty(),
        "бед разного рода {}:\n{}",
        told.len(),
        told.join("\n")
    );
}
