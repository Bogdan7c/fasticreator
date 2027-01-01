use super::*;
use crate::test_support::{TempDir, sample_files, write_effect};
use std::fs;

const FLARE: &str = "anamorphic-flare";

/// Папка эффектов и библиотека, которая за ней следит. Все пробы здесь успешны, если тест не
/// решил иначе.
struct Shelf {
    folder: TempDir,
    watcher: EffectFolder,
    library: EffectLibrary,
}

impl Shelf {
    fn new() -> Self {
        let folder = TempDir::new("effects");
        let watcher = EffectFolder::new(folder.path().to_owned());
        Self {
            folder,
            watcher,
            library: EffectLibrary::default(),
        }
    }

    /// Обходит папку столько раз, сколько нужно, чтобы правка улеглась.
    fn look(&mut self, verdict: Verdict) {
        for _ in 0..2 {
            if let Some(snapshot) = self.watcher.look() {
                self.library.take(snapshot);
            }
        }
        self.library.settle(|_| verdict.clone());
    }

    fn put(&self, folder: &str, change: impl Fn(&str) -> String) {
        let mut files = sample_files();
        files.description = change(&files.description);
        write_effect(&self.folder.file(folder), &files);
    }

    fn version(&self) -> Option<&str> {
        let effect = self.library.effect(Id::new(FLARE).unwrap())?;
        effect.version()
    }

    /// Почему не работает эффект из папки `folder`.
    fn problem(&self, folder: &str) -> &str {
        let own = self.library.own().iter().find(|own| own.folder == folder);
        &own.unwrap().problem().expect("ошибка обязана быть").text
    }
}

fn versioned(number: &'static str) -> impl Fn(&str) -> String {
    move |text| {
        text.replacen(
            "category = ",
            &format!("version = \"{number}\"\ncategory = "),
            1,
        )
    }
}

#[test]
fn an_effect_appears_changes_and_leaves_with_its_folder() {
    let mut shelf = Shelf::new();
    shelf.look(Verdict::Works);
    assert!(shelf.library.own().is_empty() && shelf.library.unreadable().is_none());
    shelf.put("flare", versioned("1"));
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("1"));
    shelf.put("flare", versioned("22"));
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("22"));
    assert!(
        shelf.watcher.look().is_none(),
        "без правок говорить не о чем"
    );
    fs::remove_dir_all(shelf.folder.file("flare")).unwrap();
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), None);
}

#[test]
fn a_file_is_not_read_while_it_is_being_written() {
    let mut shelf = Shelf::new();
    shelf.put("flare", versioned("1"));
    shelf.look(Verdict::Works);
    let whole = fs::read_to_string(shelf.folder.file("flare/effect.toml")).unwrap();
    fs::write(shelf.folder.file("flare/effect.toml"), &whole[..40]).unwrap();
    assert!(shelf.watcher.look().is_none());
    assert!(shelf.watcher.is_restless());
    shelf.put("flare", versioned("333"));
    assert!(shelf.watcher.look().is_none());
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("333"));
}

/// Новую папку застали посреди копирования. Прочитанное — не последнее слово, и тот, кто за ней смотрит, обязан скоро вернуться.
#[test]
fn a_folder_met_half_copied_asks_for_another_look() {
    let mut shelf = Shelf::new();
    shelf.look(Verdict::Works);
    assert!(!shelf.watcher.is_restless());
    shelf.put("flare", |text| text[..40].to_owned());
    shelf.watcher.look();
    assert!(shelf.watcher.is_restless(), "новая");
    shelf.put("flare", versioned("1"));
    shelf.watcher.look();
    assert!(shelf.watcher.is_restless(), "дописывают");
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("1"));
    assert!(!shelf.watcher.is_restless(), "улеглась");
}

#[test]
fn a_bad_edit_leaves_the_working_version() {
    let mut shelf = Shelf::new();
    shelf.put("flare", versioned("1"));
    shelf.look(Verdict::Works);

    shelf.put("flare", |text| text.replacen("name = ", "nane = ", 1));
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("1"));
    assert!(shelf.problem("flare").contains("effect.toml, line"));

    shelf.put("flare", versioned("22"));
    let refusal = EffectProblem {
        text: "compose.wgsl: oops".into(),
        can_check_again: false,
    };
    shelf.look(Verdict::Refused(refusal));
    assert_eq!(shelf.version(), Some("1"));
    assert_eq!(shelf.problem("flare"), "compose.wgsl: oops");

    shelf.library.settle(|_| Verdict::Works);
    assert_eq!(shelf.version(), Some("22"));
    assert!(shelf.library.own()[0].problem().is_none());
}

#[test]
fn an_effect_waits_for_its_trial() {
    let mut shelf = Shelf::new();
    shelf.put("flare", versioned("1"));
    let candidates = shelf.library.take(shelf.watcher.look().unwrap());
    assert_eq!(candidates.len(), 1);
    shelf.library.settle(|_| Verdict::Waiting);
    assert_eq!(shelf.version(), None);
    assert!(shelf.library.own()[0].problem().is_none());
    shelf.library.settle(|_| Verdict::Works);
    assert_eq!(shelf.version(), Some("1"));
}

#[test]
fn a_taken_id_is_refused_with_the_name_of_its_owner() {
    let mut shelf = Shelf::new();
    shelf.put("a", versioned("1"));
    shelf.put("b", versioned("2"));
    shelf.put("c", |text| text.replacen(FLARE, "gaussian_blur", 1));
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("1"));
    assert!(shelf.problem("b").contains("“a”"));
    assert!(shelf.problem("c").contains("built-in"));
    let blur = shelf.library.effect(Id::new("gaussian_blur").unwrap());
    assert_eq!(blur, Some(built_in::gaussian_blur()));

    fs::remove_dir_all(shelf.folder.file("a")).unwrap();
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("2"), "имя освободилось");
}

/// Папку назвали раньше по алфавиту: имя теперь её, и двойника в библиотеке нет.
#[test]
fn an_effect_is_never_in_the_library_twice() {
    let mut shelf = Shelf::new();
    shelf.put("b", versioned("2"));
    shelf.look(Verdict::Works);
    shelf.put("a", versioned("1"));
    shelf.look(Verdict::Works);
    assert_eq!(shelf.version(), Some("1"));
    let working = shelf
        .library
        .own()
        .iter()
        .filter(|own| own.effect().is_some());
    assert_eq!(working.count(), 1);
}

#[test]
fn unfit_folders_are_explained_and_foreign_ones_are_ignored() {
    let mut shelf = Shelf::new();
    let path = |name: &str| shelf.folder.file(name);
    for name in ["no-text", "binary", "huge", "notes", ".git"] {
        fs::create_dir_all(path(name)).unwrap();
    }
    fs::write(path("no-text/a.wgsl"), "").unwrap();
    fs::write(path("binary/effect.toml"), [0xff, 0xfe]).unwrap();
    fs::write(path("huge/effect.toml"), vec![b' '; 300 * 1024]).unwrap();
    fs::write(path("notes/readme.md"), "").unwrap();
    fs::write(path(".git/effect.toml"), "").unwrap();
    let sound = "format_version = 1\nid = \"hum\"\nname = \"Hum\"\nabout = \"Hum\"\n\
                 category = \"Sound\"\napplies_to = \"sound\"\n";
    fs::create_dir_all(path("sound")).unwrap();
    fs::write(path("sound/effect.toml"), sound).unwrap();
    shelf.look(Verdict::Works);
    let folders: Vec<_> = shelf.library.own().iter().map(OwnEffect::folder).collect();
    assert_eq!(folders, ["binary", "huge", "no-text", "sound"]);
    assert!(shelf.problem("no-text").contains("no effect.toml"));
    assert!(shelf.problem("binary").contains("UTF-8"));
    assert!(shelf.problem("huge").contains("256 KB"));
    assert!(shelf.problem("sound").contains("Sound effects"));
}

#[test]
fn an_unreadable_root_is_reported_and_an_absent_one_is_empty() {
    let folder = TempDir::new("effects");
    let absent = EffectFolder::new(folder.file("absent")).look().unwrap();
    assert_eq!(absent, Snapshot::default());
    fs::write(folder.file("file"), "").unwrap();
    let broken = EffectFolder::new(folder.file("file")).look().unwrap();
    assert!(broken.unreadable.is_some());
}
