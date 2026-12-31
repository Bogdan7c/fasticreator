//! Связь с помощником. Там, где видеокарта не нужна, вместо него сценарии оболочки.
use super::super::helper;
use super::*;
use crate::{
    effect_trial::fake::FakeJudge,
    helpers::{Alone, Running},
    journal::{HELPER, HELPER_FAILED, heard},
    test_support::{DirectEdits, sample_effect},
};
use effect_catalog::{EffectFiles, Fingerprint};
use media_engine::effect_cost::EffectCost;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use trace::Phase;

fn flare() -> Arc<Effect> {
    let kind = sample_effect();
    Arc::clone(kind.settings().unwrap().effect())
}

/// Проба, которую никто не остановит.
fn judged(judge: &HelperJudge, effect: &Effect) -> Outcome {
    judge.judge(effect, &Alone::default()).unwrap()
}

/// Папка итогов на время одного теста.
struct Desk {
    folder: PathBuf,
    records: Records,
}

impl Desk {
    fn new(name: &str) -> Self {
        let name = format!("fasticreator-trial-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self {
            records: Records::new(folder.clone(), "Test card (RADV) 1/2"),
            folder,
        }
    }

    /// Помощник, который прочитал задание и дальше ведёт себя по сценарию.
    fn judge(&self, script: &str) -> HelperJudge {
        HelperJudge::by_script(&self.folder, &flare(), script)
    }

    fn runs(&self) -> usize {
        let runs = std::fs::read_to_string(self.folder.join("runs"));
        runs.map_or(0, |runs| runs.lines().count())
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap();
    }
}

const PASS: &str = r#"echo '{"finished":{"passed":{"usual":2.0,"worst":3.0}}}' > "$record""#;

#[test]
fn a_verdict_is_remembered_and_the_trial_is_not_repeated() {
    let desk = Desk::new("pass");
    let judge = desk.judge(PASS);
    let Outcome::Passed(cost) = judged(&judge, &flare()) else {
        panic!("исправный эффект не прошёл");
    };
    assert_ne!(cost, EffectCost::BUILT_IN);
    assert_eq!(judged(&judge, &flare()), Outcome::Passed(cost));
    assert_eq!(desk.runs(), 1);
}

/// Помощник погиб посреди пробы: эффект выключен и сам больше не запустится.
#[test]
fn an_effect_that_kills_the_helper_stays_off_until_asked() {
    let desk = Desk::new("crash");
    let refused = Outcome::Refused(Refusal::Interrupted);
    let judge = desk.judge(r#"echo '"started"' > "$record"; kill -9 $$"#);
    assert_eq!(judged(&judge, &flare()), refused);
    assert_eq!(judged(&judge, &flare()), refused);
    assert_eq!(desk.runs(), 1);
    // Человек попросил проверить снова, и теперь всё обошлось.
    judge.forget(&flare());
    let judge = desk.judge(PASS);
    assert!(matches!(judged(&judge, &flare()), Outcome::Passed(_)));
}

/// Помощник не запустился вовсе. В журнале это сбой с названным итогом, а не рассказ, оборванный на полуслове.
#[test]
fn a_helper_that_did_not_start_is_told_as_a_failure() {
    let desk = Desk::new("absent");
    let mut judge = desk.judge(PASS);
    judge.program = "/nonexistent/helper".into();
    let (outcome, told) = heard::while_doing(|| judged(&judge, &flare()));
    assert!(matches!(outcome, Outcome::Refused(Refusal::NotStarted(_))));
    let is_end = |record: &&trace::Record| record.is(&HELPER) && record.phase == Phase::End;
    let ends: Vec<_> = told.iter().filter(is_end).collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(heard::whole(ends[0], "result"), HelperIs::Failed as i64);
    assert!(told.iter().any(|record| record.is(&HELPER_FAILED)));
}

#[test]
fn a_hanging_helper_is_stopped() {
    let desk = Desk::new("hang");
    let mut judge = desk.judge(r#"echo '"started"' > "$record"; exec sleep 60"#);
    judge.patience = Duration::from_millis(300);
    let started = Instant::now();
    assert_eq!(
        judged(&judge, &flare()),
        Outcome::Refused(Refusal::Interrupted)
    );
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Пробу остановил человек, или закрылась программа. Помощник уже поставил метку, но эффект в этом не виноват: метки не остаётся, и в другой раз проба идёт с начала.
#[test]
fn a_stopped_trial_leaves_no_mark() {
    let desk = Desk::new("stopped");
    let judge = desk.judge(r#"echo '"started"' > "$record"; exec sleep 60"#);
    let effect = flare();
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while desk.records.read(effect.fingerprint()).unwrap_or(None) != Some(Record::Started) {
                assert!(Instant::now() < deadline, "помощник так и не начал");
                std::thread::sleep(Duration::from_millis(1));
            }
            cancel.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let (outcome, told) = heard::while_doing(|| judge.judge(&effect, &Alone::until(&cancel)));
        assert_eq!(outcome, Err(Stopped));
        assert!(started.elapsed() < Duration::from_secs(10));
        // И в журнале это не сбой: иначе остановленную пробу искали бы среди поломок.
        let is_end = |record: &&trace::Record| record.is(&HELPER) && record.phase == Phase::End;
        let ends: Vec<_> = told.iter().filter(is_end).collect();
        assert_eq!(heard::whole(ends[0], "result"), HelperIs::Cancelled as i64);
    });
    assert_eq!(desk.records.read(effect.fingerprint()).unwrap(), None);
    let judge = desk.judge(PASS);
    assert!(matches!(judged(&judge, &effect), Outcome::Passed(_)));
}

/// Остановили, а помощник уже дописал итог: итог честный, и пробовать снова незачем.
#[test]
fn a_verdict_written_before_the_stop_is_kept() {
    /// Останавливает пробу, как только итог лёг на диск: процесс к этому мигу мог ещё и не выйти.
    struct UntilWritten<'a>(&'a Records, Fingerprint);

    impl Nurse for UntilWritten<'_> {
        fn start(&self, command: &mut Command) -> io::Result<Box<dyn Running>> {
            Alone::default().start(command)
        }

        fn keeps_waiting(&self) -> bool {
            !matches!(self.0.read(self.1), Ok(Some(Record::Finished(_))))
        }
    }

    let desk = Desk::new("late-stop");
    let judge = desk.judge(&format!("{PASS}; exec sleep 60"));
    let effect = flare();
    let nurse = UntilWritten(&desk.records, effect.fingerprint());
    let judged = judge.judge(&effect, &nurse);
    assert!(matches!(judged, Ok(Outcome::Passed(_))), "{judged:?}");
}

/// Компьютер выключился посреди пробы: метка осталась, и эффект не запускается вовсе.
#[test]
fn a_mark_left_from_the_last_time_is_enough() {
    let desk = Desk::new("mark");
    let judge = desk.judge(PASS);
    let effect = flare();
    desk.records
        .write(effect.fingerprint(), &Record::Started)
        .unwrap();
    assert_eq!(
        judged(&judge, &effect),
        Outcome::Refused(Refusal::Interrupted)
    );
    assert_eq!(desk.runs(), 0);
}

/// Метку поставил живой помощник второго окна: это не срыв, его итога надо дождаться.
#[test]
fn a_trial_in_another_window_is_not_a_failure() {
    let desk = Desk::new("busy");
    let judge = desk.judge(PASS);
    let effect = flare();
    desk.records
        .write(effect.fingerprint(), &Record::Started)
        .unwrap();
    let lock = desk.records.lock().unwrap();
    assert!(matches!(judged(&judge, &effect), Outcome::Passed(_)));
    drop(lock);
    // Соседний тест мог как раз запускать программу: до её старта система держит копию замка.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while desk.records.is_busy().unwrap() {
        assert!(std::time::Instant::now() < deadline, "замок не отпущен");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Помощник не запустился: эффект не виноват, и на диске о нём ничего плохого нет.
#[test]
fn a_missing_helper_does_not_blame_the_effect() {
    let desk = Desk::new("missing");
    let mut judge = desk.judge("");
    assert!(matches!(
        judged(&judge, &flare()),
        Outcome::Refused(Refusal::NotStarted(_))
    ));
    judge.program = "/nonexistent/fasticreator".into();
    assert!(matches!(
        judged(&judge, &flare()),
        Outcome::Refused(Refusal::NotStarted(_))
    ));
    assert_eq!(desk.records.read(flare().fingerprint()).unwrap(), None);
}

/// Настоящая проба: эффект из файлов рисуется, цена измерена, негодный отклонён словами.
#[test]
fn the_helper_draws_the_effect_and_writes_the_verdict() {
    let desk = Desk::new("real");
    let flare = flare();
    let read = |effect: &Effect| desk.records.read(effect.fingerprint()).unwrap();
    // Задание проходит тот же путь, что и между процессами.
    let perform = |effect: &Effect| {
        let task = serde_json::to_vec(&TrialTask::new(effect, desk.records.clone())).unwrap();
        helper::perform(&serde_json::from_slice(&task).unwrap()).unwrap();
    };
    perform(&flare);
    let Some(Record::Finished(Outcome::Passed(cost))) = read(&flare) else {
        panic!("{:?}", read(&flare));
    };
    assert_ne!(cost, EffectCost::BUILT_IN);

    let files = flare.files();
    let shaders = files
        .shaders
        .iter()
        .map(|(name, text)| match name.as_str() {
            "compose.wgsl" => (name.as_str(), "fn pixel("),
            _ => (name.as_str(), text.as_ref()),
        });
    let broken = Effect::from_files(EffectFiles::new(&files.description, shaders)).unwrap();
    perform(&broken);
    let Some(Record::Finished(Outcome::Refused(Refusal::Broken { file, .. }))) = read(&broken)
    else {
        panic!("{:?}", read(&broken));
    };
    assert!(file.ends_with("compose.wgsl"), "{file}");
}

/// Экспорту некуда откладывать пробу: он ждёт итога и рисует только проверенное.
#[test]
fn an_export_gets_permits_for_the_whole_project() {
    use crate::effect_trial::permits_now;
    let mut project = crate::test_support::fixture_project(crate::model::fixtures::FixtureId::Demo);
    let clip = project.tracks()[2].clips()[0].id();
    project.add_clip_effect(clip, sample_effect()).unwrap();
    let cost = EffectCost::BUILT_IN;
    let judge = FakeJudge::answering(Outcome::Passed(cost));
    let permits = permits_now(&judge, &project, &Alone::default());
    assert_eq!(permits.cost(&flare()), Some(cost));
    assert_eq!(judge.state().judged.len(), 1);
    let judge = FakeJudge::answering(Outcome::Refused(Refusal::Interrupted));
    assert_eq!(
        permits_now(&judge, &project, &Alone::default()).cost(&flare()),
        None
    );
}
