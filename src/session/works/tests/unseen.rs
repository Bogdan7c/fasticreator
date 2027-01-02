//! Окно показало монтаж и замолчало: его свернули. Проект дальше правят без него, а впрок готовят то, что открыто сейчас.
use super::{
    cache_lab::{Lab, until},
    copies::seconds,
    footage::Asks,
    *,
};
use crate::{
    cache_making::CacheTask,
    engine::ahead::frames::WhichFrames,
    model::project::ClipEdge,
    session::services::ahead::{
        prepare::PREPARE,
        told::{CLIPS, PROGRESS},
        turns::Obstacles,
    },
};
use kernel::Learned;

/// Столько здесь верят замолчавшему окну. На новость ему дают столько же.
const TRUST: Duration = Duration::from_millis(60);

/// За это время служба точно решила, что окна ждать нечего.
fn silence_is_over() {
    std::thread::sleep(TRUST * 4);
}

impl Lab {
    /// Две секунды шумного файла на экране.
    fn with_noise_on_screen(self) -> Self {
        self.opens_footage(Asks::CleanOnly, 2.0);
        let mut chosen = self.bench.chosen.lock().unwrap();
        chosen.calm = Duration::from_millis(1);
        chosen.proxies.in_use = false;
        drop(chosen);
        self.is_on_screen_with(Obstacles::default());
        self
    }

    /// Окно показывает открытый монтаж, и заняты в нём вот этим.
    fn is_on_screen_with(&self, busy: Obstacles) {
        self.meets(Obstacles {
            shows: Some(self.bench.host.everywhere().project),
            ..busy
        });
        self.shows();
    }

    /// Клип тянут до этой секунды, и окна для этого не нужно.
    fn lengthens(&self, end: f64) {
        let clip = self.bench.document().tracks()[0].clips()[0].id();
        self.bench.person(EditorCommand::TrimClip {
            clip,
            edge: ClipEdge::End,
            at: seconds(end),
        });
    }

    /// Ветка от главной, и открыта теперь она.
    fn opens_a_branch(&self) -> VariantId {
        let (bench, owner) = (&self.bench, self.bench.owner);
        let input = json!({ "name": "Aside", "parent": 1 });
        let made = bench.acts(owner, "variant.make", input).unwrap();
        let branch = made["id"].as_u64().unwrap();
        let chosen = json!({ "variant": branch });
        bench.acts(owner, "variant.choose", chosen).unwrap();
        VariantId(branch)
    }

    /// Сколько чистого готово, скольких кусков нет и о каком это монтаже.
    fn clean_ones(&self) -> (Value, Value, Value) {
        let rows = self.reads(PROGRESS);
        let mut rows = rows.iter();
        let row = rows.find(|row| row["what"] == "clean-footage").unwrap();
        let named = |name: &str| row[name].clone();
        (named("ready"), named("missing"), named("montage"))
    }

    fn length_planned(&self) -> Time {
        let plan = self.known().frames.plan();
        plan.document()
            .map_or(Time::ZERO, |own| own.content_duration())
    }
}

/// Клип удлинили, когда окна уже не видно. Чистят и новое, а кадры рисуют того монтажа, который открыт теперь.
#[test]
fn an_edit_behind_the_window_is_prepared_for() {
    let lab = Lab::trusting(TRUST).with_noise_on_screen();
    lab.puts_clean(1);
    silence_is_over();
    assert_eq!(lab.assemblies.times(), 0, "прежний монтаж планы уже видели");
    lab.wants(WhichFrames::Everything);
    lab.lengthens(38.0);
    let mut number = 2;
    while let CacheTask::Clean { .. } = lab.waits_for(number) {
        lab.puts_clean(number);
        number += 1;
    }
    assert!(number > 2, "нового чистить не стали");
    assert!(matches!(lab.waits_for(number), CacheTask::Frames(_)));
    assert_eq!(lab.length_planned(), seconds(38.0));
    assert_eq!(lab.assemblies.times(), 1);
}

/// Окно ещё говорит: монтаж покажет оно, и собирать его второй раз незачем.
#[test]
fn a_window_that_speaks_shows_the_edit_itself() {
    let lab = Lab::new().with_noise_on_screen();
    lab.puts_clean(1);
    lab.lengthens(38.0);
    lab.stays_with(1);
    lab.shows();
    lab.cleans(2);
    assert_eq!(lab.assemblies.times(), 0);
}

/// Окно вернулось, пока монтаж собирали, и показало уже более новый: за ним и остаётся последнее слово.
#[test]
fn the_window_that_came_back_has_the_last_word() {
    let lab = Lab::trusting(TRUST).with_noise_on_screen();
    lab.puts_clean(1);
    let gate = Gate::default();
    *lab.assemblies.gate.lock().unwrap() = Some(gate.clone());
    lab.lengthens(10.0);
    gate.wait_for_work();
    lab.lengthens(38.0);
    lab.shows();
    gate.open();
    lab.cleans(2);
    silence_is_over();
    assert_eq!(lab.length_planned(), seconds(38.0));
    assert_eq!(lab.assemblies.times(), 1);
}

/// Пока собирали ветку вместо окна, оно вернулось и показало другую. Позднее готовое поверх неё не ложится: ветки не новее и не старее друг друга, и открыта сейчас вторая.
#[test]
fn a_late_montage_of_another_branch_does_not_cover_the_open_one() {
    let lab = Lab::trusting(TRUST).with_noise_on_screen();
    lab.puts_clean(1);
    let gate = Gate::default();
    *lab.assemblies.gate.lock().unwrap() = Some(gate.clone());
    lab.lengthens(10.0);
    gate.wait_for_work();
    let branch = lab.opens_a_branch();
    lab.shows();
    gate.open();
    silence_is_over();
    let (shown, _) = lab.known().frames.last_shown().unwrap();
    assert_eq!(shown.variant, branch);
    assert_eq!(lab.assemblies.times(), 1, "открытую показало само окно");
}

/// Две секунды готовы, клип удлинили до тридцати восьми, а собрать новый монтаж не вышло. Прежнее «всё готово» за нынешнее не выдают: ответ называет, о какой он правке, и почему
/// нынешней нет. Поправили так, что собрать можно, — ответ снова о нынешнем.
#[test]
fn readiness_says_which_montage_it_is_about() {
    let lab = Lab::trusting(TRUST).with_noise_on_screen();
    lab.puts_clean(1);
    let of_now = |lab: &Lab| json!(lab.opened().revision.0);
    let (ready, missing, montage) = lab.clean_ones();
    assert_eq!((ready, missing), (json!(1), json!(0)));
    assert_eq!(montage["is_current"], json!(true), "{montage}");
    assert_eq!(montage["revision"], of_now(&lab));
    let before = of_now(&lab);

    lab.assemblies.fails.store(true, Ordering::Release);
    lab.lengthens(38.0);
    let (.., montage) = lab.clean_ones();
    assert_eq!(montage["is_current"], json!(false), "сразу после правки");
    until("причины", || {
        !lab.clean_ones().2["not_assembled"].is_null()
    });
    let (ready, missing, montage) = lab.clean_ones();
    assert_eq!((ready, missing), (json!(1), json!(0)), "числа о прежнем");
    assert_eq!(montage["is_current"], json!(false));
    assert_eq!(montage["revision"], before);
    assert_eq!(montage["not_assembled"]["code"], json!("failed"));
    let clips = lab.reads(CLIPS);
    assert!(!clips.is_empty());
    assert!(
        clips.iter().all(|row| row["montage"] == montage),
        "{clips:?}"
    );

    lab.assemblies.fails.store(false, Ordering::Release);
    lab.lengthens(30.0);
    until("нынешнего монтажа", || {
        lab.clean_ones().2["is_current"] == json!(true)
    });
    let (_, missing, montage) = lab.clean_ones();
    assert_ne!(missing, json!(0), "нового ещё не чистили");
    assert_eq!(montage["revision"], of_now(&lab));
    assert_eq!(montage["not_assembled"], Value::Null);
}

/// Окна не было вовсе. Ответ называет монтаж, о котором просили, а поправили его — говорит, что он прежний.
#[test]
fn readiness_without_a_window_names_the_montage_that_was_asked_about() {
    let lab = Lab::new();
    lab.opens_footage(Asks::CleanOnly, 2.0);
    lab.bench.chosen.lock().unwrap().proxies.in_use = false;
    let (.., montage) = lab.clean_ones();
    assert_eq!(montage["variant"], Value::Null, "готовить ещё не просили");
    assert_eq!(montage["is_current"], json!(false));
    let branch = lab.opens_a_branch();
    let input = json!({ "variant": branch.0 });
    let job = lab.bench.orders(lab.bench.owner, PREPARE, input);
    lab.puts_clean(1);
    assert!(matches!(lab.bench.ended(job), JobState::Done { .. }));
    let (ready, missing, montage) = lab.clean_ones();
    assert_eq!((ready, missing), (json!(1), json!(0)));
    assert_eq!(montage["variant"], json!(branch.0));
    assert_eq!(montage["is_current"], json!(true), "{montage}");
    lab.lengthens(38.0);
    until("новости о правке", || {
        lab.clean_ones().2["is_current"] == json!(false)
    });
}

/// Монтаж прежний, а ответ службы новый: пришёл звук, под который клип движется. Картинка с ним другая.
#[test]
fn an_answer_behind_the_window_is_another_picture() {
    let lab = Lab::trusting(TRUST).with_noise_on_screen();
    lab.puts_clean(1);
    let opened = lab.opened();
    let file = opened.document.media_sources()[0].content_key();
    let heard = opened.knowledge.heard().with(file, None);
    let learned = Learned {
        about: opened.project,
        told: opened.knowledge.with_heard(heard),
        seen: opened.knowledge,
    };
    assert!(lab.bench.host.learn(&learned));
    until("монтажа с новым ответом", || {
        lab.assemblies.times() == 1
    });
    silence_is_over();
    assert_eq!(lab.assemblies.times(), 1);
}

/// Собрать не вышло. Ту же версию второй раз не пробуют, а следующую — да.
#[test]
fn a_montage_that_cannot_be_assembled_is_tried_once() {
    let lab = Lab::trusting(TRUST).with_noise_on_screen();
    lab.puts_clean(1);
    lab.assemblies.fails.store(true, Ordering::Release);
    lab.lengthens(10.0);
    until("попытки", || lab.assemblies.times() == 1);
    silence_is_over();
    assert_eq!(lab.assemblies.times(), 1);
    lab.assemblies.fails.store(false, Ordering::Release);
    lab.lengthens(38.0);
    lab.cleans(2);
    assert_eq!(lab.assemblies.times(), 2);
}

/// Сборка ждёт покоя, а рука у неё и у просьб одна. Попросили о деле прямо — сборка уступает.
#[test]
fn a_request_does_not_wait_behind_the_assembly() {
    let lab = Lab::trusting(TRUST);
    lab.opens_footage(Asks::CleanOnly, 2.0);
    lab.bench.chosen.lock().unwrap().calm = PATIENCE * 10;
    lab.is_on_screen_with(Obstacles::default());
    lab.lengthens(38.0);
    silence_is_over();
    let owner = lab.bench.owner;
    let session = lab.bench.host.session();
    let waits = || match session.handle(owner, RequestId(9), Request::Situation) {
        ServerMessage::Situation { situation, .. } => {
            let mut jobs = situation.jobs.iter();
            jobs.any(|job| job.kind == PREPARE)
        }
        other => panic!("ждали работ: {other:?}"),
    };
    until("сборки, которая ждёт покоя", waits);
    assert_eq!((lab.started(), lab.assemblies.times()), (0, 0));
    lab.bench.orders(owner, PREPARE, json!({}));
    lab.cleans(1);
}

/// Окно свернули, пока оно читало файлы, примеряло эффект и ждало пути камеры. Дочитали — замерам больше ничто не мешает, хотя окно об этом так и не сказало.
#[test]
fn what_kept_the_window_busy_ends_without_it() {
    let lab = Lab::trusting(TRUST).holding(&[("clip.mov", 25.0)]);
    let being_read = lab.reading.begins();
    lab.is_on_screen_with(Obstacles {
        reads_files: true,
        shows_a_try: true,
        is_steadying: true,
        ..Default::default()
    });
    silence_is_over();
    assert_eq!(lab.started(), 0, "файлы всё ещё читают");
    drop(being_read);
    lab.weighs(1);
    let now = lab.known().preparing.obstacles();
    assert!(!(now.reads_files || now.shows_a_try || now.is_steadying));
}

/// Настройки остались открытыми, и запись копий в них недописана: сколько бы окно ни молчало, по ней не пишут.
#[test]
fn settings_left_open_still_hold_the_copies() {
    let lab = Lab::trusting(TRUST).holding(&[("clip.mov", 25.0)]);
    lab.is_on_screen_with(Obstacles {
        is_being_set_up: true,
        ..Default::default()
    });
    silence_is_over();
    lab.stays_with(0);
    assert!(lab.known().preparing.obstacles().is_being_set_up);
}
