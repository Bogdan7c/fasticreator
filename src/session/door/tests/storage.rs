//! Запись о программах на диске: что записали, то и прочитали, и разные списки папок не сливаются.
use super::*;
use crate::session::door::{connectors::Connectors, profiles::Profile};
use protocol::{ConnectorId, Grant, Scope};

/// Простой генератор случайных чисел с зерном: сбой повторяется.
struct Dice(u64);

impl Dice {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % bound
    }

    fn folders(&mut self) -> Vec<String> {
        let all = ["/a", "/b", "/c"];
        let mask = self.below(8);
        let chosen = all.iter().enumerate();
        let chosen = chosen.filter(|(at, _)| mask & (1 << at) != 0);
        chosen.map(|(_, folder)| (*folder).to_owned()).collect()
    }

    fn until(&mut self) -> Option<u64> {
        let pick = self.below(3);
        (pick > 0).then(|| 4_000_000_000 + pick)
    }

    fn grants(&mut self) -> Vec<Grant> {
        let rights = [
            Right::ReadFiles,
            Right::WriteFiles,
            Right::ReadContent,
            Right::ReadFrames,
            Right::Export,
        ];
        let decisions = [Decision::Allow, Decision::Ask, Decision::Deny];
        let count = self.below(5);
        let grants = (0..count).map(|_| {
            let right = rights[self.below(5) as usize];
            let folders = match right {
                Right::ReadFiles | Right::WriteFiles => self.folders(),
                _ => Vec::new(),
            };
            Grant {
                right,
                decision: decisions[self.below(3) as usize],
                scope: Scope {
                    folders,
                    until: self.until(),
                    most_bytes: (self.below(3) == 0).then_some(1000),
                    ..Scope::default()
                },
            }
        });
        grants.collect()
    }
}

/// Приводит папки программы к названным — по одной, как это делает карточка.
fn set_folders(list: &mut Connectors, id: &ConnectorId, wanted: &[String]) {
    let mut own = list.list().iter();
    let known = own.find(|own| own.id == *id).unwrap().folders.clone();
    for folder in known.iter().filter(|own| !wanted.contains(own)) {
        list.remove_folder(id, folder).unwrap();
    }
    for folder in wanted.iter().filter(|own| !known.contains(own)) {
        list.add_folder(id, folder).unwrap();
    }
}

/// Случайные правки списка: прочитанное с диска заново — тот же список, до каждого срока и каждой папки.
#[test]
fn what_is_written_is_what_is_read_back() {
    for seed in 1..=20 {
        let mut dice = Dice(seed);
        let folder = TempDir::new("door-storage");
        let mut written = Connectors::load(Some(folder.path()));
        let (id, _) = written
            .add("One", Profile::CodingAgent, dice.grants())
            .unwrap();
        for step in 0..30 {
            match dice.below(5) {
                0 => written.set_grants(&id, dice.grants()).unwrap(),
                1 => written.set_until(&id, dice.until()).unwrap(),
                2 => set_folders(&mut written, &id, &dice.folders()),
                3 => {
                    let name = format!("Role {step}");
                    let role = written.make_role(&name, &id);
                    // Не всякие права становятся ролью: такой отказ список не меняет.
                    if let Ok(role) = role {
                        written.wear(&id, Some(role)).unwrap();
                    }
                }
                _ => written.wear(&id, None).unwrap(),
            }
            let read = Connectors::load(Some(folder.path()));
            assert_eq!(read.problem(), None, "seed {seed} step {step}");
            assert_eq!(read.list(), written.list(), "seed {seed} step {step}");
            assert_eq!(read.roles(), written.roles(), "seed {seed} step {step}");
        }
    }
}

/// Чтение открыто в одной папке, запись в другой. Новую папку получают оба списка, а чужую друг у друга — нет.
#[test]
fn folders_of_reading_and_writing_stay_apart() {
    let folder = TempDir::new("door-apart");
    let mut list = Connectors::load(Some(folder.path()));
    let placed = |right, folder: &str| Grant {
        right,
        decision: Decision::Allow,
        scope: Scope {
            folders: vec![folder.to_owned()],
            ..Scope::default()
        },
    };
    let grants = vec![
        placed(Right::ReadFiles, "/a"),
        placed(Right::WriteFiles, "/b"),
    ];
    let (id, _) = list.add("One", Profile::CodingAgent, grants).unwrap();
    let of = |list: &Connectors, id: &ConnectorId, right| {
        let own = list.list().iter().find(|own| own.id == *id).unwrap();
        let grant = own.grants.iter().find(|grant| grant.right == right);
        grant.map(|grant| grant.scope.folders.clone())
    };
    let folders =
        |names: &[&str]| -> Vec<String> { names.iter().map(|own| (*own).to_owned()).collect() };
    set_folders(&mut list, &id, &folders(&["/a", "/b", "/c"]));
    assert_eq!(
        of(&list, &id, Right::ReadFiles),
        Some(folders(&["/a", "/c"]))
    );
    assert_eq!(
        of(&list, &id, Right::WriteFiles),
        Some(folders(&["/b", "/c"]))
    );
    set_folders(&mut list, &id, &folders(&["/a"]));
    assert_eq!(of(&list, &id, Right::ReadFiles), Some(folders(&["/a"])));
    // Писать больше негде: разрешения без папок, открывающего весь диск, не остаётся.
    assert_eq!(of(&list, &id, Right::WriteFiles), None);
}
