//! Прогон на карте без карты: тестовые программы поддельные, но настоящие процессы с выводом, как у libtest, а карта и
//! журнал ядра — подставные. Подделка — скрипт оболочки, поэтому только Unix.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::card::{
    CARD_REASONS,
    machine::{complaints, lock},
    plan::{Binary, Lists, make},
};
use std::{collections::BTreeSet, path::PathBuf};

/// Своя папка проверки, убирается за собой.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("fasticreator-card-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }

    /// Поддельная программа: `body` решает по имени теста в `$2`, чем кончить.
    fn program(&self, body: &str) -> PathBuf {
        let journal = self.0.join("runs");
        let busy = self.0.join("busy");
        // Каждый запуск пишет, что ему велели, и замечает, если идёт не один.
        let script = format!(
            "#!/bin/sh\necho \"$$ $*\" >> {journal}\n\
             if ! mkdir {busy} 2>/dev/null; then echo overlapped >> {journal}; fi\n\
             pass() {{ rmdir {busy}; echo 'test result: ok. 1 passed; 0 failed;'; exit 0; }}\n\
             case \"$2\" in\n{body}\n*) pass ;;\nesac\n",
            journal = journal.display(),
            busy = busy.display(),
        );
        let source = self.0.join("source.sh");
        let executable = self.0.join("program");
        fs::write(&source, script).unwrap();
        // Исполняемый файл пишет посторонний процесс: открытый у нас на запись файл мог бы унаследовать соседний тест.
        let installed = Command::new("install")
            .args(["-m", "755"])
            .args([&source, &executable])
            .status()
            .unwrap();
        assert!(installed.success());
        executable
    }

    fn plan(&self, body: &str, tests: &[&str]) -> Plan {
        let executable = self.program(body);
        let checks = tests.iter().map(|test| Check {
            name: format!("pack::{test}"),
            executable: executable.clone(),
            folder: self.0.clone(),
            test: (*test).to_owned(),
            is_ignored: test.starts_with("encode"),
        });
        Plan {
            checks: checks.collect(),
            skipped: vec![("pack::measured".to_owned(), "замер".to_owned())],
        }
    }

    /// Прогоняет план и возвращает, чем кончилось, и файл итога.
    fn run(&self, plan: &Plan, card: &mut FakeCard) -> (Result<(), String>, String) {
        let report = self.0.join("report.txt");
        let done = all(plan, card, &report, Duration::from_secs(5));
        (
            done.map_err(|error| error.to_string()),
            self.read("report.txt"),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Папка временная: не убралась — проверке это не мешает.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Карта, которая занята начиная с проверки `busy_from`, и ядро, которое жалуется после проверки `complains_after`.
#[derive(Default)]
struct FakeCard {
    busy_from: Option<usize>,
    complains_after: Option<usize>,
    looked: usize,
}

impl Machine for FakeCard {
    fn wait_until_free(&mut self) -> Result<()> {
        self.looked += 1;
        if self.busy_from.is_some_and(|from| self.looked >= from) {
            bail!("карта занята кем-то ещё");
        }
        Ok(())
    }

    fn mark(&mut self) -> Result<String> {
        Ok(self.looked.to_string())
    }

    fn complaints_since(&mut self, mark: &str) -> Result<Vec<String>> {
        let is_now = self.complains_after == mark.parse().ok();
        Ok(is_now
            .then(|| "amdgpu: ring vcn timeout".to_owned())
            .into_iter()
            .collect())
    }
}

/// Имена запущенных тестов по порядку.
fn started(runs: &str) -> Vec<&str> {
    runs.lines()
        .filter_map(|line| line.split_whitespace().nth(2))
        .collect()
}

#[test]
fn every_check_is_a_process_of_its_own_and_never_two_at_once() {
    let folder = Folder::new("alone");
    let plan = folder.plan("", &["decode_a", "encode_b", "encode_c"]);
    let (done, report) = folder.run(&plan, &mut FakeCard::default());
    assert_eq!(done, Ok(()), "{report}");
    let runs = folder.read("runs");
    assert!(!runs.contains("overlapped"), "{runs}");
    assert_eq!(started(&runs), ["decode_a", "encode_b", "encode_c"]);
    let lines: Vec<&str> = runs.lines().collect();
    let processes: BTreeSet<&str> = lines
        .iter()
        .filter_map(|line| line.split(' ').next())
        .collect();
    assert_eq!(processes.len(), 3, "{runs}");
    assert!(
        lines[0].ends_with("--exact decode_a --test-threads 1"),
        "{runs}"
    );
    assert!(lines[1].ends_with("--test-threads 1 --ignored"), "{runs}");
    assert!(report.contains("Прошли: 3"), "{report}");
    assert!(report.contains("pack::measured — замер"), "{report}");
}

#[test]
fn the_first_failure_stops_the_run_and_names_what_was_not_reached() {
    let folder = Folder::new("fails");
    let body =
        "b) rmdir \"$(dirname \"$0\")/busy\"; echo 'panicked: not the same picture'; exit 101 ;;";
    let plan = folder.plan(body, &["a", "b", "c"]);
    let (done, report) = folder.run(&plan, &mut FakeCard::default());
    assert!(done.unwrap_err().contains("pack::b"));
    assert_eq!(started(&folder.read("runs")), ["a", "b"]);
    assert!(report.contains("not the same picture"), "{report}");
    assert!(report.contains("Не дошли: 1\n  pack::c"), "{report}");
}

#[test]
fn a_complaint_of_the_kernel_stops_even_a_green_check() {
    let folder = Folder::new("kernel");
    let plan = folder.plan("", &["a", "b", "c"]);
    let mut card = FakeCard {
        complains_after: Some(2),
        ..FakeCard::default()
    };
    let (done, report) = folder.run(&plan, &mut card);
    assert!(done.unwrap_err().contains("ring vcn timeout"));
    assert_eq!(started(&folder.read("runs")), ["a", "b"]);
    assert!(report.contains("Прошли: 1"), "{report}");
}

#[test]
fn nothing_runs_on_a_busy_card() {
    let folder = Folder::new("busy");
    let plan = folder.plan("", &["a", "b"]);
    let mut card = FakeCard {
        busy_from: Some(1),
        ..FakeCard::default()
    };
    let (done, report) = folder.run(&plan, &mut card);
    assert!(done.unwrap_err().contains("карта занята"));
    assert_eq!(folder.read("runs"), "");
    assert!(report.contains("начата: pack::a"), "{report}");
}

#[test]
fn a_hung_check_is_stopped_with_its_helpers() {
    let folder = Folder::new("hung");
    // Помощник проверки пишет файл позже срока: убитая группа до этого не доживает.
    let body = "a) (sleep 2; echo alive > \"$(dirname \"$0\")/helper\") & sleep 30 ;;";
    let plan = folder.plan(body, &["a", "b"]);
    let report = folder.0.join("report.txt");
    let mut card = FakeCard::default();
    let done = all(&plan, &mut card, &report, Duration::from_millis(300));
    assert!(done.unwrap_err().to_string().contains("не кончилась"));
    thread::sleep(Duration::from_secs(3));
    assert_eq!(folder.read("helper"), "", "помощник пережил проверку");
    assert_eq!(started(&folder.read("runs")), ["a"]);
}

#[test]
fn a_test_that_did_not_run_is_not_counted_as_passed() {
    let folder = Folder::new("none");
    let body = "gone) rmdir \"$(dirname \"$0\")/busy\"; echo 'test result: ok. 0 passed; 0 failed;'; exit 0 ;;";
    let plan = folder.plan(body, &["gone"]);
    let (done, _) = folder.run(&plan, &mut FakeCard::default());
    assert!(done.unwrap_err().contains("pack::gone"));
}

#[test]
fn a_check_with_nothing_to_check_with_is_counted_apart() {
    let folder = Folder::new("unverified");
    let body = "font) echo 'НЕ ПРОВЕРЕНО: лигатуры — нет шрифта' >&2; pass ;;";
    let plan = folder.plan(body, &["font", "other"]);
    let (done, report) = folder.run(&plan, &mut FakeCard::default());
    assert_eq!(done, Ok(()));
    assert!(report.contains("Прошли: 1\nНе проверено: 1"), "{report}");
    assert!(
        report.contains("pack::font — лигатуры — нет шрифта"),
        "{report}"
    );
}

#[test]
fn only_complaints_about_the_card_count() {
    let journal = "nvme 0000:01:00.0: AMD-Vi: Event logged [IO_PAGE_FAULT domain=0x0010]\n\
                   amdgpu 0000:c4:00.0: amdgpu: ring vcn_unified_0 timeout, signaled seq=1\n\
                   amdgpu 0000:c4:00.0: amdgpu: GPU reset begin!\n\
                   [drm:amdgpu_job_timedout [amdgpu]] *ERROR* ring gfx timeout\n\
                   amdgpu 0000:c4:00.0: amdgpu: SMU is resumed successfully!\n\
                   usb 1-1: reset high-speed USB device";
    let found = complaints(journal);
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(found.iter().all(|line| line.contains("amdgpu")));
}

#[test]
fn a_second_run_cannot_start_beside_the_first() {
    let folder = Folder::new("lock");
    let path = folder.0.join("card.lock");
    let first = lock(&path).unwrap();
    assert!(
        lock(&path)
            .unwrap_err()
            .to_string()
            .contains("другой прогон")
    );
    drop(first);
    // Соседние проверки запускают программы, и каждая, пока не началась сама, миг держит копию всех открытых файлов: замок уходит вместе с ней.
    let patience = Instant::now() + Duration::from_secs(10);
    while let Err(why) = lock(&path) {
        assert!(Instant::now() < patience, "{why}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn binary(root: &str, folder: &str, target: &str, is_unit_test: bool, tests: &[&str]) -> Binary {
    // Имя с «!» — выключенный тест.
    let folder = PathBuf::from(root).join(folder);
    Binary {
        package: if folder.ends_with("media-engine") {
            "media-engine".to_owned()
        } else {
            "app".to_owned()
        },
        target: target.to_owned(),
        is_unit_test,
        executable: folder.join(target),
        folder,
        tests: tests
            .iter()
            .map(|test| test.trim_start_matches('!').to_owned())
            .collect(),
        ignored: tests
            .iter()
            .filter_map(|test| test.strip_prefix('!'))
            .map(str::to_owned)
            .collect(),
    }
}

fn binaries() -> Vec<Binary> {
    let engine = [
        "playback::tests::seek_shows_the_frame",
        "audio::deep::one",
        "!films::tests::h264_comes_back",
        "!films::tests::a_film_plays",
        "!export::tests::hangs_the_card",
        "!renamed_module::a_copy_is_the_same",
    ];
    vec![
        binary(
            "/repo",
            "crates/media-engine",
            "media_engine",
            true,
            &engine,
        ),
        binary("/repo", "", "export_helper", false, &["!av1_is_written"]),
        binary(
            "/repo",
            "",
            "serve_engine",
            false,
            &["a_film_over_the_door"],
        ),
    ]
}

const IGNORED: &str = "# список\n\
    crates/media-engine/src/films/tests.rs::$name | кодирует на видеокарте: только отдельным процессом\n\
    crates/media-engine/src/films/tests.rs::a_film_plays | кодирует на видеокарте: только отдельным процессом\n\
    crates/media-engine/src/export/tests.rs::hangs_the_card | подвешивает видеоблок\n\
    crates/media-engine/src/proxies/tests.rs::a_copy_is_the_same | рисует кадры в поверхности видеоблока\n\
    tests/export_helper.rs::av1_is_written | нужен кодер видеокарты; запускать отдельно\n";

const UNVERIFIED: &str = "media-engine::playback::tests::seek_shows_the_frame | видеоблок | декодер\n\
    media-engine::audio::* | нагрузка | сроки\n\
    app::a_film_over_the_door | случайность | браузер\n";

fn planned(unverified: &str, ignored: &str) -> Result<Plan> {
    let lists = Lists {
        ignored,
        unverified,
    };
    make(Path::new("/repo"), &binaries(), &lists, &CARD_REASONS)
}

#[test]
fn the_lists_are_turned_into_runs_and_the_encoders_go_last() {
    let plan = planned(UNVERIFIED, IGNORED).unwrap();
    let names: Vec<&str> = plan
        .checks
        .iter()
        .map(|check| check.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "media-engine::playback::tests::seek_shows_the_frame",
            "media-engine::audio::deep::one",
            "app::a_film_over_the_door",
            "media-engine::films::tests::a_film_plays",
            "media-engine::films::tests::h264_comes_back",
            "media-engine::renamed_module::a_copy_is_the_same",
            "app::av1_is_written",
        ]
    );
    let ignored: Vec<bool> = plan.checks.iter().map(|check| check.is_ignored).collect();
    assert_eq!(ignored, [false, false, false, true, true, true, true]);
    assert_eq!(
        plan.skipped,
        [(
            "crates/media-engine/src/export/tests.rs::hangs_the_card".to_owned(),
            "подвешивает видеоблок".to_owned()
        )]
    );
}

#[test]
fn a_line_without_a_test_stops_everything() {
    let gone = "app::gone | видеоблок | декодер";
    assert!(
        planned(gone, "")
            .err()
            .unwrap()
            .to_string()
            .contains("app::gone")
    );
    let gone = "tests/export_helper.rs::gone | нужен кодер видеокарты";
    assert!(
        planned("", gone)
            .err()
            .unwrap()
            .to_string()
            .contains("gone")
    );
}
