//! Готовые кадры в настоящем окне: что считается впрок, в каком порядке и что видно на таймлайне.
use super::{
    super::{
        cache_stand::{calm, does, ends, until, working},
        editing_tests::Window,
    },
    *,
};
use crate::{
    cache_making::{CacheEvent, CacheTask, FramesTask, Stop, WeighTask, fake::FakeState},
    editor::EditorCommand,
    engine::{
        ahead::frames::{FrameShelves, Readiness},
        cache_care::CacheUsage,
        frame_costs::{FrameCosts, SeenAs},
    },
    model::{
        project::{ClipEdge, TrackKind},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    state::settings_window::SettingsPage,
    test_support::TempDir,
    workspace::RenderCacheSettings,
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    playback::{FrameCost, Missed},
    stacks::{StackOrder, StackPrint, StackShelf},
    time::MediaTime,
    timeline::PixelSize,
};
use std::{
    path::Path,
    sync::{Arc, MutexGuard},
    time::Duration,
};

const CARD: &str = "test card";

/// Окно с восьмисекундным клипом: куски в нём 0–3, 3–6 и 6–8 секунд. Кадры впрок ещё выключены.
pub(in crate::app) struct Bench {
    pub(in crate::app) window: Window,
    home: TempDir,
}

impl Bench {
    pub(in crate::app) fn new(name: &str) -> Self {
        let home = TempDir::new(name);
        let mut window = Window::new();
        let shelves = FrameShelves {
            playback: StackShelf::open(home.path().join("frames")),
            originals: StackShelf::open(home.path().join("originals")),
        };
        let costs = home.path().join("costs");
        let costs = move || Some(FrameCosts::within(costs.clone(), CARD));
        let known = window.app().engine_ports.ahead().frames.clone();
        known.moves_to(shelves, Arc::new(costs));
        let mut bench = Self { window, home };
        bench.set(|settings| settings.frames = FrameChoice::Off);
        bench
    }

    pub(in crate::app) fn maker(&mut self) -> MutexGuard<'_, FakeState> {
        self.window.app().fake_cache_maker.state()
    }

    /// Правки стихли, и окно взялось за работу.
    pub(in crate::app) fn wait(&mut self) {
        calm(&mut self.window);
    }

    pub(in crate::app) fn set(&mut self, change: impl FnOnce(&mut RenderCacheSettings)) {
        let app = self.window.app();
        app.change_settings(|own| change(&mut own.render_cache));
        self.window.settle();
    }

    /// Ждёт, пока помощник возьмётся взвешивать.
    fn weighs(&mut self) -> WeighTask {
        working(&mut self.window, "взвешивания", |task| match task {
            CacheTask::Weigh(task) => Some(task.clone()),
            _ => None,
        })
    }

    /// Помощник взвесил все куски: у каждого своя цена в миллисекундах.
    fn weigh(&mut self, costs: &[(i64, u64)]) {
        let task = self.weighs();
        let mut helper = FrameCosts::within(self.home.path().join("costs"), CARD);
        let seen = SeenAs {
            width: task.width,
            footage: Default::default(),
        };
        let plan = self.window.app().engine_ports.ahead().frames.plan();
        for (part, cost) in costs {
            let print = plan.part(*part).unwrap().whole;
            helper.weighed(print, seen, Duration::from_millis(*cost));
        }
        helper.save_weighed();
        ends(&mut self.window, Ok(()));
    }

    /// Ждёт, пока помощник возьмётся рисовать.
    pub(in crate::app) fn draws(&mut self) -> FramesTask {
        working(&mut self.window, "кадров", |task| match task {
            CacheTask::Frames(task) => Some(task.clone()),
            _ => None,
        })
    }

    /// Помощник дописал ролик, который пишет.
    pub(in crate::app) fn finish(&mut self) -> FramesTask {
        let task = self.draws();
        let print = self.print_of(&task);
        put_film(&self.film(task.shelf, print), &task.order(print));
        let known = self.window.app().engine_ports.ahead().frames.clone();
        ends(&mut self.window, Ok(()));
        until(&mut self.window, "готового на полке", |_| {
            known.shelves().of(task.shelf).has(print)
        });
        task
    }

    /// Каким выйдет этот кусок. Помощник узнаёт это сам, если ему не сказали.
    pub(in crate::app) fn print_of(&mut self, task: &FramesTask) -> StackPrint {
        let plan = self.window.app().engine_ports.ahead().frames.plan();
        task.print()
            .unwrap_or_else(|| plan.part(task.part).unwrap().whole)
    }

    /// Ждёт, пока полоса над линейкой станет такой.
    fn shows(&mut self, expected: &[Readiness]) {
        until(
            &mut self.window,
            &format!("полосы {expected:?}"),
            |window| {
                let strip = &window.app().state.ready_strip;
                strip
                    .spans()
                    .map(|(_, own)| own)
                    .eq(expected.iter().copied())
            },
        );
    }

    /// Кеш заполнен до предела, и убрать из него нечего. Или место появилось.
    fn fills_cache(&mut self, is_full: bool) {
        let app = self.window.app();
        let mut usage = CacheUsage::default();
        if is_full {
            usage.0[0] = app.workspace().settings().storage.limit();
        }
        app.engine_ports.cache().fill().knows(usage);
    }

    /// Чего быть не должно, тому дают время случиться.
    fn stays_with(&mut self, started: usize) {
        self.wait();
        assert_eq!(self.maker().started.len(), started);
    }

    /// Папка ролика.
    pub(in crate::app) fn film(&self, shelf: FramesShelf, print: StackPrint) -> std::path::PathBuf {
        let shelf = match shelf {
            FramesShelf::Playback => "frames",
            FramesShelf::Originals => "originals",
        };
        let name = format!("{:016x}", print.number());
        self.home.path().join(shelf).join(name)
    }
}

fn put_film(folder: &Path, order: &StackOrder) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("film"), "film").unwrap();
    let about = format!(
        r#"{{"width":{},"height":{},"frames":90,"is_solid":true}}"#,
        order.size.width, order.size.height
    );
    std::fs::write(folder.join("about"), about).unwrap();
}

#[test]
fn smart_weighs_the_montage_and_renders_only_what_is_slow() {
    let mut bench = Bench::new("frames-smart");
    bench.set(|settings| settings.frames = FrameChoice::Smart);
    assert_eq!(bench.weighs().parts, [0, 1, 2], "сначала узнают цену");
    // Кадр стоит 33 мс, медленным он считается с 70 % этого времени.
    bench.weigh(&[(0, 10), (1, 40), (2, 30)]);
    let task = bench.draws();
    assert_eq!((task.part, task.shelf), (1, FramesShelf::Playback));
    bench.shows(&[Readiness::Rendering(0.0), Readiness::Waiting]);
    does(&mut bench.window, 0.5);
    bench.shows(&[Readiness::Rendering(0.5), Readiness::Waiting]);
    bench.window.harness.get_by_label("Rendered ahead: 0 of 2");
    let size = bench.window.app().document().settings().frame_size();
    let print = bench.print_of(&task);
    assert_eq!(task.order(print).size.width, size.width());
    bench.finish();
    assert_eq!(bench.draws().part, 2);
    bench.shows(&[Readiness::Ready, Readiness::Rendering(0.0)]);
    bench.finish();
    // Лёгкий кусок не отмечен.
    bench.shows(&[Readiness::Ready]);
    // Больше делать нечего.
    bench.stays_with(3);
    // Тяжёлый кусок поправили: взвешивать его второй раз незачем.
    bench.window.seek(5.0);
    bench.window.press(Modifiers::ALT, Key::CloseBracket);
    bench.wait();
    assert_eq!(bench.finish().part, 1);
}

#[test]
fn an_edit_spoils_its_part_only_and_undo_finds_the_old_one_ready() {
    let mut bench = Bench::new("frames-edit");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    for part in 0..3 {
        assert_eq!(bench.finish().part, part);
    }
    bench.shows(&[Readiness::Ready]);
    // Клип разрезали и убрали хвост: последний кусок опустел, средний изменился.
    bench.window.seek(5.0);
    bench.window.press(Modifiers::ALT, Key::CloseBracket);
    bench.shows(&[Readiness::Ready, Readiness::Waiting]);
    bench.window.press(Modifiers::CTRL, Key::Z);
    bench.shows(&[Readiness::Ready]);
    // Считать заново нечего.
    bench.stays_with(3);
}

#[test]
fn the_part_under_the_playhead_goes_first() {
    let mut bench = Bench::new("frames-order");
    bench.window.seek(4.0);
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    let parts: Vec<_> = (0..3).map(|_| bench.finish().part).collect();
    assert_eq!(parts, [1, 2, 0]);
}

/// Отрезок просят у службы, той же просьбой, что и чужая программа: она видна в полосе работ, и кончается она вместе с кадрами.
#[test]
fn by_hand_renders_the_range_that_was_asked_for() {
    let mut bench = Bench::new("frames-by-hand");
    bench.set(|settings| settings.frames = FrameChoice::ByHand);
    bench.stays_with(0);
    bench.window.seek(6.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.press(Modifiers::CTRL, Key::Slash);
    bench.wait();
    assert_eq!(bench.draws().part, 2);
    bench.shows(&[Readiness::Rendering(0.0)]);
    let works = &bench.window.app().state.works;
    assert_eq!(works.len(), 1, "{works:?}");
    assert_eq!(works[0].doing, "Preparing the montage");
    bench.finish();
    bench.shows(&[Readiness::Ready]);
    bench.stays_with(1);
    until(&mut bench.window, "конца работы", |window| {
        window.app().state.works.is_empty()
    });
    // Просят то, что уже готово: рисовать нечего, но человеку отвечают.
    let says = |bench: &Bench| {
        let told = "This range is already rendered";
        bench.window.harness.query_by_label_contains(told).is_some()
    };
    assert!(!says(&bench));
    bench.window.press(Modifiers::CTRL, Key::Slash);
    assert!(says(&bench));
    bench.stays_with(1);
    // Выключенный кеш молча не притворяется, что работает.
    bench.set(|settings| settings.frames = FrameChoice::Off);
    bench.window.press(Modifiers::CTRL, Key::Slash);
    assert!(
        bench
            .window
            .harness
            .query_by_label_contains("Rendering ahead is off")
            .is_some()
    );
    bench.shows(&[]);
    let ready = playback(&mut bench);
    assert_eq!(ready, ReadyFrames::Ignored);
}

/// Велели приготовить отрезок и свернули окно. Куски пишутся один за другим, и просьба кончается без единого кадра.
#[test]
fn a_minimized_window_still_gets_its_range() {
    let mut bench = Bench::new("frames-minimized");
    bench.set(|settings| settings.frames = FrameChoice::ByHand);
    bench.stays_with(0);
    bench.window.seek(3.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.press(Modifiers::CTRL, Key::Slash);
    let frames = bench.home.path().join("frames");
    bench.window.wait_while_minimized("кадров отрезка", |app| {
        let plan = app.engine_ports.ahead().frames.plan();
        let mut maker = app.fake_cache_maker.state();
        let writes = maker.started.last().filter(|_| maker.is_busy);
        if let Some(CacheTask::Frames(task)) = writes {
            let print = task.print();
            let print = print.unwrap_or_else(|| plan.part(task.part).unwrap().whole);
            let film = frames.join(format!("{:016x}", print.number()));
            put_film(&film, &task.order(print));
            maker.events = vec![CacheEvent::Ended(Ok(()))];
        }
        drop(maker);
        app.controller.unfinished_works().is_empty()
    });
    let written = bench.maker().started.clone();
    let parts = written.iter().map(|task| match task {
        CacheTask::Frames(task) => task.part,
        other => panic!("{other:?}"),
    });
    assert_eq!(parts.collect::<Vec<_>>(), [1, 2]);
    bench.shows(&[Readiness::Ready]);
}

/// Всё нарисовано, окно свернули, и тогда монтаж поправила программа: клип стал короче. Впрок рисуют уже новый его конец, и кадров окна для этого не нужно.
#[test]
fn an_edit_behind_a_minimized_window_is_rendered_ahead() {
    let mut bench = Bench::new("frames-behind");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    for _ in 0..3 {
        bench.finish();
    }
    bench.shows(&[Readiness::Ready]);
    let end = Time::from_ticks(7 * TICKS_PER_SECOND);
    let clip = bench.window.clips(TrackKind::Video)[0].id();
    let command = EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::End,
        at: end,
    };
    bench.window.app().controller.apply(command).unwrap();
    bench.window.wait_while_minimized("нового конца", |app| {
        app.fake_cache_maker.state().started.len() > 3
    });
    let CacheTask::Frames(task) = bench.maker().started[3].clone() else {
        panic!("ждали кадров");
    };
    assert_eq!(task.part, 2);
    let plan = bench.window.app().engine_ports.ahead().frames.plan();
    // Звук под картинкой остался прежней длины, и сам монтаж короче не стал.
    let planned = plan.document().unwrap().clip(clip).unwrap();
    assert_eq!(planned.end(), end);
}

/// Отрезку не хватило места, и просьба ждёт его без работы. Снимают её той же кнопкой, что и любую работу, и появившееся место её уже не будит.
#[test]
fn a_range_that_waits_for_room_is_stopped_by_its_button() {
    let mut bench = Bench::new("frames-no-room");
    bench.set(|settings| settings.frames = FrameChoice::ByHand);
    bench.stays_with(0);
    bench.fills_cache(true);
    bench.window.seek(6.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.press(Modifiers::CTRL, Key::Slash);
    until(
        &mut bench.window,
        "просьбы без места",
        |window| {
            let told = window
                .harness
                .query_by_label_contains("waiting for space in the cache");
            told.is_some()
        },
    );
    bench.window.click("Stop: Preparing the montage");
    until(&mut bench.window, "снятой просьбы", |window| {
        window.app().state.works.is_empty()
    });
    bench.fills_cache(false);
    bench.stays_with(0);
}

fn playback(bench: &mut Bench) -> ReadyFrames {
    let app = bench.window.app();
    app.fake_playback().state().sources.frames.clone()
}

#[test]
fn playback_itself_shows_what_is_slow() {
    let mut bench = Bench::new("frames-played");
    bench.set(|settings| settings.frames = FrameChoice::Smart);
    bench.weigh(&[(0, 5), (1, 5), (2, 5)]);
    bench.stays_with(1);
    bench.shows(&[]);
    let fake = bench.window.app().fake_playback.clone().unwrap();
    let frame = |number: i64| MediaTime::from_secs_f64(number as f64 / 30.0);
    let cost = |number| FrameCost {
        at: frame(number),
        time: Duration::from_millis(50),
    };
    fake.state().pace = PaceNews {
        costs: (0..20).map(cost).collect(),
        // В третьем куске кадры просто пропали.
        missed: vec![Missed {
            at: frame(200),
            frames: 4,
        }],
    };
    bench.window.harness.step();
    bench.window.settle();
    bench.wait();
    assert_eq!(bench.finish().part, 0);
    assert_eq!(bench.finish().part, 2);
    bench.stays_with(3);
}

#[test]
fn a_hand_on_a_slider_makes_the_work_wait_and_a_full_cache_stops_it() {
    let mut bench = Bench::new("frames-wait");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    bench.draws();
    assert!(!bench.maker().is_held);
    bench.window.seek(7.0);
    // Правят последний кусок, а пишут первый: он ждёт, но не бросается.
    bench.window.press(Modifiers::CTRL, Key::B);
    let is_held = |held: bool| {
        move |window: &mut Window| window.app().fake_cache_maker.state().is_held == held
    };
    until(&mut bench.window, "помощник замер", is_held(true));
    assert_eq!(bench.maker().dropped, 0);
    bench.wait();
    until(&mut bench.window, "помощник продолжил", is_held(false));

    bench.fills_cache(true);
    let started = bench.maker().started.len();
    bench.window.harness.step();
    bench.maker().events = vec![CacheEvent::Ended(Err(Stop::from("No space".to_owned())))];
    until(
        &mut bench.window,
        "помощник услышан",
        |window| window.app().fake_cache_maker.state().events.is_empty(),
    );
    // После неудачи проверяют сам формат, а кадров больше не пишут: класть их некуда.
    ends(&mut bench.window, Ok(()));
    bench.stays_with(started + 1);
}

/// Полосу над линейкой видит и чужая программа.
#[test]
fn a_program_reads_what_is_ready() {
    let mut bench = Bench::new("frames-read");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    bench.finish();
    bench.draws();
    bench.shows(&[
        Readiness::Ready,
        Readiness::Rendering(0.0),
        Readiness::Waiting,
    ]);
    let app = bench.window.app();
    let known = app.engine_ports.ahead();
    let read = crate::session::services::ahead::told::frames_of(
        &known.frames.plan(),
        &known.preparing,
        app.engine_ports.cache(),
    );
    let states: Vec<_> = read
        .iter()
        .map(|part| part["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["ready", "rendering", "waiting"]);
}

/// Полосу составляют вместе с планом. Кадр окна, в котором ничего не изменилось, берёт ту же самую, сколько бы в ней ни было мест.
#[test]
fn a_quiet_frame_does_not_make_the_strip_again() {
    let mut bench = Bench::new("frames-strip");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    bench.finish();
    bench.draws();
    let strip = |bench: &mut Bench| Arc::clone(&bench.window.app().state.ready_strip.settled);
    let before = strip(&mut bench);
    does(&mut bench.window, 0.5);
    bench.shows(&[
        Readiness::Ready,
        Readiness::Rendering(0.5),
        Readiness::Waiting,
    ]);
    assert!(Arc::ptr_eq(&before, &strip(&mut bench)));
}

#[test]
fn the_page_offers_every_choice() {
    let mut bench = Bench::new("frames-page");
    bench.window.app().state.settings.page = SettingsPage::RenderCache;
    bench.window.app().state.settings.open();
    bench.window.settle();
    bench.window.click("Everything");
    bench.window.click("Half");
    let settings = bench.window.app().workspace().settings().render_cache;
    assert_eq!(settings.frames, FrameChoice::Everything);
    let size = PixelSize {
        width: 1920,
        height: 1080,
    };
    assert_eq!(settings.rules().frames.frame_size(size).width, 960);
}

#[test]
fn a_new_project_starts_from_a_clean_desk() {
    let mut bench = Bench::new("frames-project");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    bench.finish();
    bench.draws();
    let empty = crate::model::project::Project::new(Default::default());
    let origin = crate::editor::DocumentOrigin::New;
    bench.window.app().replace_document(empty, origin);
    bench.window.settle();
    bench.shows(&[]);
    until(&mut bench.window, "помощник ушёл", |window| {
        !window.app().fake_cache_maker.state().is_busy
    });
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(1)).unwrap();
    bench.window.app().state.mark_range_start(range.start());
    bench.window.press(Modifiers::CTRL, Key::Slash);
    bench.stays_with(2);
}
