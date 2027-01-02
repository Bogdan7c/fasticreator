//! Проба незнакомых эффектов настоящей дорогой: ряд, поток, который спрашивает службы, и помощник в отдельном процессе.
use super::*;
use crate::{
    effect_trial::{
        EffectStanding, HelperJudge, Judge, Outcome, Refusal as Trouble, fake::FakeJudge,
    },
    engine::ahead::{KnownFrames, KnownProxies},
    model::{creative::EffectPlacement, ids::ClipId},
    session::{
        services::ahead::{
            Ahead, Makers,
            effects::{CHECK, CheckInput, TRIALS},
            physics::place::NoHome,
        },
        works::fake::{judging, titled_film},
    },
    test_support::sample_effect,
};
use effect_catalog::Effect;
use media_engine::effect_cost::EffectCost;

const PASSED: Outcome = Outcome::Passed(EffectCost::BUILT_IN);
/// То же словами, какими итог пишет помощник.
const PASSES: &str = r#"echo '{"finished":{"passed":{"usual":2.0,"worst":3.0}}}' > "$record""#;

fn flare() -> Arc<Effect> {
    Arc::clone(sample_effect().settings().unwrap().effect())
}

impl Bench {
    fn judged_by<Own: Judge + Clone + 'static>(limits: ClientSettings, judge: &Own) -> Self {
        let makers = Makers {
            judging: judging(judge),
            ..fake::makers()
        };
        let bench = Self::within(limits, |tools| {
            tools.ahead = Ahead::new(
                makers,
                (KnownProxies::absent(), KnownFrames::absent()),
                Arc::new(NoHome),
                &tools.ahead.gates,
                &tools.attention,
            );
        });
        // По соседке видно, что служб уже спросили о новой версии. Самой ей здесь делать нечего.
        bench.stock.urgent.lock().unwrap().push("ничего");
        bench.stock.is_open.store(true, Ordering::SeqCst);
        bench.opens_titled();
        bench
    }

    fn opens_titled(&self) {
        self.host.open(Opened::new(titled_film().0)).unwrap();
    }

    fn title(&self) -> ClipId {
        let document = self.document();
        let mut titles = document.clips_everywhere();
        titles
            .find(|clip| clip.name() == "Гость")
            .expect("титр есть")
            .id()
    }

    /// Человек кладёт на клип эффект, которого программа не знает.
    fn wears_flare(&self) {
        self.person(EditorCommand::AddClipEffect {
            clip: self.title(),
            kind: sample_effect(),
            placement: EffectPlacement::Last,
        });
    }

    fn standing(&self) -> Option<EffectStanding> {
        self.engine.ahead().effects.standing(&flare())
    }

    fn until_standing(&self, what: &str, is_so: impl Fn(&EffectStanding) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !self.standing().as_ref().is_some_and(&is_so) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Дожидается, пока служба дважды решит, чего ей не хватает: после этого всё, за что она взялась бы, уже начато.
    fn decides_twice(&self) {
        for number in 0..2 {
            self.edits_beside(number);
            let now = self.host.revision().0;
            let deadline = Instant::now() + PATIENCE;
            while self.stock.seen.load(Ordering::SeqCst) != now {
                assert!(Instant::now() < deadline, "служб так и не спросили");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

fn is_passed(standing: &EffectStanding) -> bool {
    matches!(standing, EffectStanding::Passed(_))
}

fn again() -> Value {
    json!(CheckInput::of(&flare()))
}

/// Никто не просил, а эффект проверен: сначала рисовать его нельзя, потом можно. Проверяют его один раз, сколько ни правь, и другому проекту хватает того же ответа.
#[test]
fn an_unfamiliar_effect_is_checked_by_itself_and_once() {
    let judge = FakeJudge::default();
    let bench = Bench::judged_by(ClientSettings::default(), &judge);
    bench.wears_flare();
    bench.until_standing("начала", |own| *own == EffectStanding::Checking);
    assert_eq!(bench.engine.ahead().effects.permits().cost(&flare()), None);
    judge.state().outcome = Some(PASSED);
    bench.until_standing("конца", is_passed);
    let permits = bench.engine.ahead().effects.permits();
    assert_eq!(permits.cost(&flare()), Some(EffectCost::BUILT_IN));
    bench.decides_twice();
    bench.opens_titled();
    bench.wears_flare();
    bench.decides_twice();
    assert_eq!(judge.state().judged.len(), 1);
}

/// Эффект убрали, пока его пробовали: дальше пробовать незачем. Вернули — проба идёт с начала, а не считается проваленной.
#[test]
fn an_effect_that_is_gone_is_not_checked_any_more() {
    let judge = FakeJudge::default();
    let bench = Bench::judged_by(ClientSettings::default(), &judge);
    bench.wears_flare();
    let judged = |count: usize| {
        let deadline = Instant::now() + PATIENCE;
        while judge.state().judged.len() != count {
            assert!(Instant::now() < deadline, "не дождались пробы {count}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    judged(1);
    bench.undoes();
    bench.until_standing("остановки", |own| {
        *own == EffectStanding::Refused(Trouble::Stopped)
    });
    bench.wears_flare();
    judged(2);
    judge.state().outcome = Some(PASSED);
    bench.until_standing("конца", is_passed);
}

/// Сорвавшаяся проба сама не повторяется, а по просьбе — повторяется. Остановил просьбу человек — за дело не берутся и сами.
#[test]
fn an_interrupted_check_is_repeated_only_when_asked() {
    let judge = FakeJudge::answering(Outcome::Refused(Trouble::Interrupted));
    let bench = Bench::judged_by(ClientSettings::default(), &judge);
    bench.wears_flare();
    bench.until_standing("отказа", |own| {
        *own == EffectStanding::Refused(Trouble::Interrupted)
    });
    bench.decides_twice();
    assert_eq!(judge.state().judged.len(), 1, "повторяет сама");

    judge.state().outcome = None;
    let stopped = bench.orders(bench.owner, CHECK, again());
    bench.until_standing("второй пробы", |own| {
        *own == EffectStanding::Checking
    });
    bench
        .host
        .session()
        .cancel_job(bench.owner, stopped)
        .unwrap();
    assert_eq!(bench.ended(stopped), JobState::Cancelled);
    assert_eq!(
        bench.standing(),
        Some(EffectStanding::Refused(Trouble::Stopped))
    );
    bench.decides_twice();
    assert_eq!(judge.state().judged.len(), 2, "взялась за остановленное");

    judge.state().outcome = Some(PASSED);
    let asked = bench.orders(bench.owner, CHECK, again());
    let JobState::Done { result } = bench.ended(asked) else {
        panic!("проба не вышла");
    };
    assert_eq!(result.unwrap()["effects"][0]["state"], "passed");
    assert!(is_passed(&bench.standing().unwrap()));
}

/// Ошибка в коде от повтора не исчезнет, и пробовать его снова незачем: ответ готов сразу, со строкой и словами сборщика.
#[test]
fn a_mistake_in_the_code_is_told_and_not_tried_again() {
    let broken = Trouble::Broken {
        file: "flare/compose.wgsl".into(),
        line: Some(3),
        reason: "no definition for `glow`".into(),
    };
    let judge = FakeJudge::answering(Outcome::Refused(broken));
    let bench = Bench::judged_by(ClientSettings::default(), &judge);
    bench.wears_flare();
    bench.until_standing("отказа", |own| {
        matches!(own, EffectStanding::Refused(_))
    });
    let asked = bench.orders(
        bench.owner,
        CHECK,
        json!({ "effect": flare().id().as_str() }),
    );
    let JobState::Done { result } = bench.ended(asked) else {
        panic!("отказ эффекту — это итог");
    };
    let told = &result.unwrap()["effects"][0];
    assert_eq!(told["state"], "refused");
    assert_eq!(told["why"], "broken");
    assert_eq!(told["line"], 3);
    assert_eq!(told["can_check_again"], false);
    assert_eq!(judge.state().judged.len(), 1);

    let read = bench.reads(bench.owner, TRIALS, json!({})).unwrap();
    assert_eq!(read[0]["reason"], "no definition for `glow`");
    let unknown = bench.orders(bench.owner, CHECK, json!({ "effect": "nobody" }));
    assert_eq!(
        why(&bench.ended(unknown)),
        operations::reasons::EFFECT_UNKNOWN
    );
}

/// Помощник молчит дольше, чем рода помощников разрешает молчать, и это честная проба: признаки жизни подаёт за него служба.
#[test]
#[cfg(unix)]
fn a_helper_that_works_in_silence_is_not_taken_for_a_stuck_one() {
    let folder = TempDir::new("silent-check");
    let script = format!("sleep 2; {PASSES}");
    let judge = HelperJudge::by_script(folder.path(), &flare(), &script);
    let limits = ClientSettings {
        helpers_silent_seconds: 1,
        ..ClientSettings::default()
    };
    let bench = Bench::judged_by(limits, &judge);
    bench.wears_flare();
    bench.until_standing("итога", |own| *own != EffectStanding::Checking);
    assert!(
        is_passed(&bench.standing().unwrap()),
        "{:?}",
        bench.standing()
    );
}

/// Помощник завис посреди пробы и просьбы остановиться не слышит. Его убивают сразу, метки о срыве не остаётся, и в другой раз исправный эффект проходит.
#[test]
#[cfg(unix)]
fn a_stopped_check_kills_its_helper_and_does_not_blame_the_effect() {
    let folder = TempDir::new("stuck-check");
    let judge = HelperJudge::by_script(folder.path(), &flare(), STUCK);
    let bench = Bench::judged_by(ClientSettings::default(), &judge);
    bench.wears_flare();
    let process = process_of(folder.path());
    bench.undoes();
    bench.until_standing("остановки", |own| {
        *own == EffectStanding::Refused(Trouble::Stopped)
    });
    assert_nothing_is_left(folder.path(), process);
}

/// Программа закрылась посреди пробы. Помощника после неё нет, и метки тоже: в следующий раз эффект проверят, а не запретят.
#[test]
#[cfg(unix)]
fn closing_the_program_leaves_neither_the_helper_nor_the_mark() {
    let folder = TempDir::new("closed-check");
    let judge = HelperJudge::by_script(folder.path(), &flare(), STUCK);
    let mut bench = Bench::judged_by(ClientSettings::default(), &judge);
    bench.wears_flare();
    let process = process_of(folder.path());
    bench.engine.close();
    assert_nothing_is_left(folder.path(), process);
}

/// Ставит метку, называет свой номер и дальше не слышит ничего.
#[cfg(unix)]
const STUCK: &str = r#"mark; echo $$ > "$record.pid"; trap '' TERM; while :; do sleep 1; done"#;

/// Номер помощника, который дошёл до пробы.
#[cfg(unix)]
fn process_of(folder: &std::path::Path) -> u32 {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let mut pids = files_like(folder, "pid").into_iter();
        let text = pids
            .next()
            .and_then(|file| std::fs::read_to_string(file).ok());
        if let Some(process) = text.and_then(|text| text.trim().parse().ok()) {
            return process;
        }
        assert!(Instant::now() < deadline, "помощник не начал");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(unix)]
fn assert_nothing_is_left(folder: &std::path::Path, process: u32) {
    let is_alive = std::path::Path::new(&format!("/proc/{process}")).exists();
    assert!(!is_alive, "помощник пережил остановку");
    let marks = files_like(folder, "json");
    assert!(marks.is_empty(), "метка осталась: {marks:?}");
}

/// Файлы папки с таким окончанием, вместе с вложенными.
#[cfg(unix)]
fn files_like(folder: &std::path::Path, kind: &str) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_like(&path, kind));
        } else if path.extension().is_some_and(|own| own == kind) {
            found.push(path);
        }
    }
    found
}

/// Судья, который падает на каждой пробе.
#[derive(Clone)]
struct Falling;

impl Judge for Falling {
    fn judge(
        &self,
        effect: &Effect,
        _: &dyn crate::engine::helpers::Nurse,
    ) -> Result<Outcome, crate::effect_trial::Stopped> {
        panic!("так падает проба: {}", effect.name())
    }

    fn forget(&self, _: &Effect) {}
}

/// Проба упала, ничего не сказав: и своя, и та, о которой попросили. Об эффекте не отвечают «проверяется» — проверять его больше некому.
#[test]
fn a_crashed_check_is_not_said_to_go_on() {
    let bench = Bench::judged_by(ClientSettings::default(), &Falling);
    bench.wears_flare();
    let is_refused =
        |own: &EffectStanding| matches!(own, EffectStanding::Refused(Trouble::NotStarted(_)));
    bench.until_standing("отказа", is_refused);
    let asked = bench.orders(bench.owner, CHECK, again());
    assert_eq!(why(&bench.ended(asked)), reasons::CRASHED);
    assert!(bench.standing().as_ref().is_some_and(is_refused));
}

/// Помощника нет вовсе: эффект не виноват, работа называет причину, а рисовать его всё равно нельзя.
#[test]
#[cfg(unix)]
fn a_helper_that_dies_before_the_answer_is_named() {
    let folder = TempDir::new("dead-check");
    let judge = HelperJudge::by_script(folder.path(), &flare(), "exit 1");
    let bench = Bench::judged_by(ClientSettings::default(), &judge);
    bench.wears_flare();
    bench.until_standing("отказа", |own| {
        matches!(own, EffectStanding::Refused(Trouble::NotStarted(_)))
    });
    let asked = bench.orders(bench.owner, CHECK, again());
    assert_eq!(why(&bench.ended(asked)), reasons::HELPER_NOT_STARTED);
    let runs = std::fs::read_to_string(folder.file("runs")).unwrap();
    assert_eq!(runs.lines().count(), 2, "сама по себе она не повторяется");
}
