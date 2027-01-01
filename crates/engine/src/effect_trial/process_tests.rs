//! Связь с помощником. Там, где видеокарта не нужна, вместо него сценарии оболочки.
use super::super::{helper, records::Attempt};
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

    /// Ждёт, пока помощник возьмётся за пробу.
    fn until_marked(&self, effect: &Effect) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let is_marked = || {
            let record = self.records.read(effect.fingerprint());
            matches!(record, Ok(Some(Record::Started(_))))
        };
        while !is_marked() {
            assert!(Instant::now() < deadline, "помощник так и не начал");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Метка попытки, о которой здесь никто не знает.
    fn mark_of_another(&self, effect: &Effect) -> Record {
        let mark = Record::Started(Attempt::new());
        self.records.write(effect.fingerprint(), &mark).unwrap();
        mark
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
/// Начал и дальше ничего не слышит.
const STUCK: &str = "mark; exec sleep 60";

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
    let judge = desk.judge("mark; kill -9 $$");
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
    let mut judge = desk.judge(STUCK);
    // Успеть начать должен и на занятой машине: не начавший — это другой ответ.
    judge.patience = Duration::from_secs(3);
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
    let judge = desk.judge(STUCK);
    let effect = flare();
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            desk.until_marked(&effect);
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

/// Пробу остановили, а видеокарту тут же занял помощник с другим эффектом, и надолго. Свою метку убирают, не дожидаясь его: иначе исправный эффект остался бы под
/// запретом.
#[test]
fn a_stopped_trial_leaves_no_mark_even_when_the_card_is_busy() {
    let desk = Desk::new("busy-stop");
    let effect = flare();
    let cancel = AtomicBool::new(false);
    let _others = std::thread::scope(|scope| {
        let others = scope.spawn(|| {
            desk.until_marked(&effect);
            let others = desk.records.lock().unwrap();
            cancel.store(true, Ordering::Relaxed);
            others
        });
        let started = Instant::now();
        let judged = desk.judge(STUCK).judge(&effect, &Alone::until(&cancel));
        assert_eq!(judged, Err(Stopped));
        assert!(started.elapsed() < Duration::from_secs(10));
        others.join().unwrap()
    });
    assert_eq!(desk.records.read(effect.fingerprint()).unwrap(), None);
    assert!(matches!(
        judged(&desk.judge(PASS), &effect),
        Outcome::Passed(_)
    ));
}

/// Помощника остановленной пробы уже нет, а метка ещё лежит, и ровно в этот миг тот же эффект понадобился другому окну. Оно ждёт, пока первое приберёт за собой, а не
/// называет эффект сорвавшим работу.
#[test]
fn another_window_does_not_blame_the_effect_for_a_trial_that_is_being_stopped() {
    /// Останавливает пробу, как только помощник начал, и мешкает между его смертью и уборкой.
    struct Slow<'a>(&'a Desk, Arc<Effect>);
    struct Dying(Box<dyn Running>);

    impl Nurse for Slow<'_> {
        fn start(&self, command: &mut Command) -> io::Result<Box<dyn Running>> {
            Ok(Box::new(Dying(Alone::default().start(command)?)))
        }

        fn keeps_waiting(&self) -> bool {
            let record = self.0.records.read(self.1.fingerprint());
            !matches!(record, Ok(Some(Record::Started(_))))
        }
    }

    impl Running for Dying {
        fn take_input(&mut self) -> Option<std::process::ChildStdin> {
            self.0.take_input()
        }

        fn take_output(&mut self) -> Option<std::process::ChildStdout> {
            self.0.take_output()
        }

        fn is_over(&mut self) -> io::Result<bool> {
            self.0.is_over()
        }
    }

    impl Drop for Dying {
        fn drop(&mut self) {
            self.0 = Box::new(Gone);
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// Процесса уже нет.
    struct Gone;

    impl Running for Gone {
        fn take_input(&mut self) -> Option<std::process::ChildStdin> {
            None
        }

        fn take_output(&mut self) -> Option<std::process::ChildStdout> {
            None
        }

        fn is_over(&mut self) -> io::Result<bool> {
            Ok(true)
        }
    }

    let desk = Desk::new("two-stops");
    let effect = flare();
    std::thread::scope(|scope| {
        let another = scope.spawn(|| {
            desk.until_marked(&effect);
            judged(&desk.judge(PASS), &effect)
        });
        let nurse = Slow(&desk, Arc::clone(&effect));
        assert_eq!(desk.judge(STUCK).judge(&effect, &nurse), Err(Stopped));
        let another = another.join().unwrap();
        assert!(matches!(another, Outcome::Passed(_)), "{another:?}");
    });
}

/// Компьютер выключился посреди пробы: метка осталась, и эффект не запускается вовсе.
#[test]
fn a_mark_left_from_the_last_time_is_enough() {
    let desk = Desk::new("mark");
    let judge = desk.judge(PASS);
    let effect = flare();
    desk.mark_of_another(&effect);
    assert_eq!(
        judged(&judge, &effect),
        Outcome::Refused(Refusal::Interrupted)
    );
    assert_eq!(desk.runs(), 0);
}

/// Окно убили, а его помощник доводит пробу до конца. Это не срыв: его итога ждут и второй раз не пробуют.
#[test]
fn a_helper_that_outlived_its_window_is_waited_for() {
    let desk = Desk::new("orphan");
    let effect = flare();
    desk.mark_of_another(&effect);
    let card = desk.records.lock().unwrap();
    std::thread::scope(|scope| {
        let judging = scope.spawn(|| judged(&desk.judge("exit 1"), &effect));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!judging.is_finished(), "ждать не стали");
        let passed = Outcome::Passed(EffectCost::BUILT_IN);
        let record = Record::Finished(passed.clone());
        desk.records.write(effect.fingerprint(), &record).unwrap();
        drop(card);
        assert_eq!(judging.join().unwrap(), passed);
    });
    assert_eq!(desk.runs(), 0);
}

/// Терпение вышло, а чужой помощник ещё рисует. Об эффекте это не говорит ничего, и чужую метку не трогают: её хозяин ещё ответит.
#[test]
fn running_out_of_patience_does_not_judge_another_trial() {
    let desk = Desk::new("impatient");
    let effect = flare();
    let mark = desk.mark_of_another(&effect);
    let _card = desk.records.lock().unwrap();
    let mut judge = desk.judge(PASS);
    judge.patience = Duration::from_millis(100);
    let outcome = judged(&judge, &effect);
    assert!(matches!(outcome, Outcome::Refused(Refusal::NotStarted(_))));
    let kept = desk.records.read(effect.fingerprint()).unwrap();
    assert_eq!(kept, Some(mark));
}

/// Право решать об эффекте у одного окна. Просьба забыть итог, пока решает другое, ничего не портит.
#[test]
fn forgetting_leaves_alone_what_another_window_is_deciding() {
    let desk = Desk::new("forget");
    let (judge, effect) = (desk.judge(PASS), flare());
    let mark = desk.mark_of_another(&effect);
    let claim = desk.records.claim(effect.fingerprint()).unwrap().unwrap();
    judge.forget(&effect);
    assert_eq!(claim.read().unwrap(), Some(mark));
    drop(claim);
    judge.forget(&effect);
    assert_eq!(desk.records.read(effect.fingerprint()).unwrap(), None);
}

/// Наш помощник ушёл, не начав: эффект уже пробовал другой, и метка его. Что с той попыткой, наше окно не знает и запрета не пишет.
#[test]
fn a_mark_of_another_attempt_is_not_our_failure() {
    let desk = Desk::new("foreign");
    let (judge, effect) = (
        desk.judge(r#"echo '{"started":7}' > "$record"; exit 1"#),
        flare(),
    );
    let outcome = judged(&judge, &effect);
    assert!(matches!(outcome, Outcome::Refused(Refusal::NotStarted(_))));
    let kept = desk.records.read(effect.fingerprint()).unwrap();
    assert!(matches!(kept, Some(Record::Started(_))), "{kept:?}");
}

/// Снимают только свою метку: чужая говорит о чужой пробе, а готовый итог и вовсе не метка.
#[test]
fn only_the_own_mark_is_withdrawn() {
    let desk = Desk::new("withdraw");
    let effect = flare();
    let own = Attempt::new();
    let claim = desk.records.claim(effect.fingerprint()).unwrap().unwrap();
    let after = |record: &Record| {
        desk.records.write(effect.fingerprint(), record).unwrap();
        claim.withdraw(own).unwrap();
        claim.read().unwrap()
    };
    for others in [
        Record::Started(Attempt::new()),
        Record::Finished(Outcome::Passed(EffectCost::BUILT_IN)),
    ] {
        assert_eq!(after(&others), Some(others));
    }
    assert_eq!(after(&Record::Started(own)), None);
}

/// Итог на диске испорчен: пробуют заново, и новый ложится поверх.
#[test]
fn a_damaged_verdict_is_replaced() {
    let desk = Desk::new("damaged");
    let (judge, effect) = (desk.judge(PASS), flare());
    std::fs::write(desk.records.path(effect.fingerprint()), "{").unwrap();
    assert!(matches!(judged(&judge, &effect), Outcome::Passed(_)));
    assert!(matches!(judged(&judge, &effect), Outcome::Passed(_)));
    assert_eq!(desk.runs(), 1);
}

/// Пока помощник ждал видеокарту, эффект уже пробовали. Готовый итог он не трогает, а от сорванной пробы эффект второй раз не запускает.
#[test]
fn a_helper_that_waited_does_not_repeat_what_was_done() {
    let desk = Desk::new("waited");
    let effect = flare();
    let perform = || {
        let task = TrialTask::new(&effect, Attempt::new(), desk.records.clone());
        helper::perform(&task)
    };
    let mark = desk.mark_of_another(&effect);
    assert!(perform().is_err());
    let read = || desk.records.read(effect.fingerprint()).unwrap();
    assert_eq!(read(), Some(mark));
    let passed = Record::Finished(Outcome::Passed(EffectCost::BUILT_IN));
    desk.records.write(effect.fingerprint(), &passed).unwrap();
    assert_eq!(perform(), Ok(()));
    assert_eq!(read(), Some(passed));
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
        let task = TrialTask::new(effect, Attempt::new(), desk.records.clone());
        let task = serde_json::to_vec(&task).unwrap();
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
