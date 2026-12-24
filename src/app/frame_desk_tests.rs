//! Готовые кадры в настоящем окне: что считается впрок, в каком порядке и что видно на таймлайне.
use super::{
    super::{editing_tests::Window, originals::OriginalsDesk},
    *,
};
use crate::{
    cache_making::{CacheEvent, CacheTask, FramesTask, fake::FakeState},
    engine::frame_costs::FrameCosts,
    model::time::Time,
    state::{ready_strip::Readiness, settings_window::SettingsPage},
    test_support::TempDir,
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::playback::{FrameCost, Missed, ReadyFrames};
use std::{path::Path, sync::MutexGuard};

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
        let desk = FrameDesk::new(
            Surveying::AtOnce(None),
            StackShelf::open(home.path().join("frames")),
            FrameCosts::within(home.path().join("costs"), CARD),
        );
        window.app().frames_ahead = desk;
        let shelf = StackShelf::open(home.path().join("originals"));
        window.app().originals = OriginalsDesk::new(shelf);
        let mut bench = Self { window, home };
        bench.set(|settings| settings.frames = FrameChoice::Off);
        bench
    }

    pub(in crate::app) fn maker(&mut self) -> MutexGuard<'_, FakeState> {
        self.window.app().fake_cache_maker.state()
    }

    /// Правки стихли, и окно взялось за работу.
    pub(in crate::app) fn wait(&mut self) {
        let settings = self.window.app().workspace().settings().render_cache;
        let pause = settings.start_after().as_secs_f64();
        let now = |window: &Window| window.harness.ctx.input(|input| input.time);
        let start = now(&self.window);
        while now(&self.window) <= start + pause {
            self.window.harness.step();
        }
        self.window.settle();
    }

    pub(in crate::app) fn set(&mut self, change: impl FnOnce(&mut RenderCacheSettings)) {
        let mut settings = self.window.app().workspace().settings().render_cache;
        change(&mut settings);
        self.window.app().workspace.set_render_cache(settings);
        self.window.settle();
    }

    fn last(&mut self) -> Option<CacheTask> {
        self.maker().started.last().cloned()
    }

    /// Помощник взвесил все куски: у каждого своя цена в миллисекундах.
    fn weigh(&mut self, costs: &[(i64, u64)]) {
        let mut helper = FrameCosts::within(self.home.path().join("costs"), CARD);
        let width = match self.last() {
            Some(CacheTask::Weigh(task)) => task.width,
            other => panic!("просили другое: {other:?}"),
        };
        let seen = crate::engine::frame_costs::SeenAs {
            width,
            footage: Default::default(),
        };
        for (part, cost) in costs {
            let survey = self.window.app().frames_ahead.survey.clone().unwrap();
            let print = survey.parts[*part as usize].whole().unwrap();
            helper.weighed(print, seen, Duration::from_millis(*cost));
        }
        helper.save_weighed();
        self.end();
    }

    fn end(&mut self) {
        self.maker().events = vec![CacheEvent::Ended(Ok(()))];
        self.window.settle();
    }

    /// Помощник дописал ролик, который пишет.
    pub(in crate::app) fn finish(&mut self) -> FramesTask {
        let Some(CacheTask::Frames(task)) = self.last() else {
            panic!("роликов не просили: {:?}", self.last());
        };
        put_film(&self.film(task.shelf, task.order().print), &task.order());
        self.end();
        task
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

    fn strip(&mut self) -> Vec<Readiness> {
        let strip = &self.window.app().state.ready_strip;
        strip
            .spans
            .iter()
            .map(|(_, readiness)| *readiness)
            .collect()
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
    let Some(CacheTask::Weigh(task)) = bench.last() else {
        panic!("сначала узнают цену");
    };
    assert_eq!(task.parts, [0, 1, 2]);
    // Кадр стоит 33 мс, медленным он считается с 70 % этого времени.
    bench.weigh(&[(0, 10), (1, 40), (2, 30)]);
    assert_eq!(
        bench.strip(),
        [Readiness::Rendering(0.0), Readiness::Waiting]
    );
    bench.maker().events = vec![CacheEvent::Progress(0.5)];
    bench.window.settle();
    bench.window.harness.get_by_label("Rendered ahead: 0 of 2");
    let task = bench.finish();
    assert_eq!((task.part, task.shelf), (1, FramesShelf::Playback));
    let size = bench.window.app().document().settings().frame_size();
    assert_eq!(task.order().size.width, size.width());
    assert_eq!(bench.strip(), [Readiness::Ready, Readiness::Rendering(0.0)]);
    assert_eq!(bench.finish().part, 2);
    assert_eq!(bench.strip(), [Readiness::Ready], "лёгкий кусок не отмечен");
    bench.wait();
    assert_eq!(bench.maker().started.len(), 3, "больше делать нечего");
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
    assert_eq!(bench.strip(), [Readiness::Ready]);
    // Клип разрезали и убрали хвост: последний кусок опустел, средний изменился.
    bench.window.seek(5.0);
    bench.window.press(Modifiers::ALT, Key::CloseBracket);
    assert_eq!(bench.strip(), [Readiness::Ready, Readiness::Waiting]);
    bench.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(bench.strip(), [Readiness::Ready]);
    bench.wait();
    assert_eq!(bench.maker().started.len(), 3, "считать заново нечего");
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

#[test]
fn by_hand_renders_the_range_that_was_asked_for() {
    let mut bench = Bench::new("frames-by-hand");
    bench.set(|settings| settings.frames = FrameChoice::ByHand);
    bench.wait();
    assert!(bench.maker().started.is_empty());
    bench.window.seek(6.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.press(Modifiers::CTRL, Key::Slash);
    bench.wait();
    assert_eq!(bench.finish().part, 2);
    bench.wait();
    assert_eq!(bench.maker().started.len(), 1);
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
    assert_eq!(bench.strip(), []);
    let ready = playback(&mut bench);
    assert_eq!(ready, ReadyFrames::Ignored);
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
    assert_eq!(bench.strip(), []);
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
    assert_eq!(bench.maker().started.len(), 3);
}

#[test]
fn a_hand_on_a_slider_makes_the_work_wait_and_a_full_cache_stops_it() {
    let mut bench = Bench::new("frames-wait");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    assert!(!bench.maker().is_held);
    bench.window.seek(7.0);
    // Правят последний кусок, а пишут первый: он ждёт, но не бросается.
    bench.window.press(Modifiers::CTRL, Key::B);
    assert!(bench.maker().is_held);
    assert_eq!(bench.maker().dropped, 0);
    bench.wait();
    assert!(!bench.maker().is_held);

    let limit = bench.window.app().workspace().settings().storage.limit();
    let mut usage = crate::engine::cache_care::CacheUsage::default();
    usage.0[0] = limit;
    bench.window.app().state.settings.cache = Some(usage);
    let started = bench.maker().started.len();
    // Уборка в этом окне ходит по пустой папке: её ответ не должен прийти раньше проверки.
    bench.window.app().cache_checked_at = Some(f64::MAX);
    bench.maker().events = vec![CacheEvent::Ended(Err(crate::cache_making::Stop::Cancelled))];
    bench.window.harness.step();
    assert_eq!(bench.maker().started.len(), started);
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
    assert_eq!(settings.frame_size(size).width, 960);
}

#[test]
fn a_new_project_starts_from_a_clean_desk() {
    let mut bench = Bench::new("frames-project");
    bench.set(|settings| settings.frames = FrameChoice::Everything);
    bench.wait();
    bench.finish();
    assert!(!bench.strip().is_empty());
    let empty = crate::model::project::Project::new(Default::default());
    let origin = crate::editor::DocumentOrigin::New;
    bench.window.app().replace_document(empty, origin);
    bench.window.settle();
    assert_eq!(bench.strip(), []);
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(1)).unwrap();
    assert!(!bench.window.app().frames_ahead.ask(range));
}
