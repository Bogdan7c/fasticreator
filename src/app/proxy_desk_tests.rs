//! Копии в настоящем окне: файл меряют, тяжёлый переписывают, проигрыватель берёт готовое, а
//! проверка по исходникам и выключенная настройка возвращают оригинал.
use super::*;
use crate::{
    app::{
        cache_stand::{calm, ends},
        editing_tests::Window,
        library_media::{resolved_media_source, thumbnail_request_size},
    },
    cache_making::{CacheTask, Stop, fake::FakeState},
    engine::{
        ahead::CardNotes,
        file_paces::{FileNote, FilePaces},
        format_trials::FormatTrials,
        recipe_check::{self, Answer},
    },
    media::{MediaIntent, MediaService, MockMediaProvider, MockScenario, capability::MediaFeature},
    model::time::Time,
    state::settings_window::{RecipeCheck, SettingsPage},
    test_support::TempDir,
    workspace::{ProxyChoice, ProxyMeasure, ProxySettings},
};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    films::{FilmFormat, FilmRecipe},
    proxies::{FilePace, ProxyPart},
    timeline::{Material, Timeline},
};
use std::{
    sync::{Arc, MutexGuard},
    time::{Duration, Instant},
};

const CARD: &str = "test card";

struct Bench {
    window: Window,
    home: TempDir,
    clip: PathBuf,
}

impl Bench {
    /// Окно, где единственный клип монтажа стоит на настоящем файле.
    fn new(name: &str) -> Self {
        Self::with(name, |_| {})
    }

    /// То же, но настройки другие с самого начала.
    fn with(name: &str, change: impl FnOnce(&mut ProxySettings)) -> Self {
        let home = TempDir::new(name);
        let clip = home.path().join("clip.mov");
        std::fs::write(&clip, "video").unwrap();
        let mut window = Window::new();
        let shelf = ProxyShelf::open(
            home.path().join("proxies"),
            ProxySettings::default().scale(),
        );
        let (trials, paces) = (home.path().join("trials"), home.path().join("paces"));
        let notes = Arc::new(move || {
            Some(CardNotes {
                trials: FormatTrials::within(trials.clone(), CARD),
                paces: FilePaces::within(paces.clone(), CARD),
            })
        });
        window.app().proxies.known.moves_to(shelf, notes);
        window.settle();
        let mut bench = Self { window, home, clip };
        bench.set(change);
        bench.use_file();
        bench
    }

    /// Подменяет в монтаже файл всех клипов на настоящий.
    fn use_file(&mut self) {
        let app = self.window.app();
        let (montage, _) = app.playback.document_montage().unwrap();
        let mut montage = Timeline::clone(montage);
        for clip in montage
            .visual_tracks
            .iter_mut()
            .flat_map(|track| &mut track.clips)
        {
            if let media_engine::timeline::VisualContent::Media(segment) = &mut clip.content {
                segment.material = Material::File(self.clip.clone());
            }
        }
        app.playback.replace_montage(montage);
        self.window.settle();
    }

    fn maker(&mut self) -> MutexGuard<'_, FakeState> {
        self.window.app().fake_cache_maker.state()
    }

    fn wait(&mut self) {
        calm(&mut self.window);
    }

    fn set(&mut self, change: impl FnOnce(&mut ProxySettings)) {
        let app = self.window.app();
        app.change_settings(|own| change(&mut own.proxies));
        self.window.settle();
    }

    fn last(&mut self) -> Option<CacheTask> {
        self.maker().started.last().cloned()
    }

    fn end(&mut self, outcome: Result<(), Stop>) {
        ends(&mut self.window, outcome);
    }

    /// Ждёт того, что делает не окно: пробы идут в потоке службы.
    fn until(&mut self, what: &str, is_so: impl Fn(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_so(self) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
            self.window.harness.step();
        }
        self.window.settle();
    }

    /// Помощник померил файл: столько миллисекунд занимает кадр, который виден 33 мс.
    fn weigh(&mut self, takes: u64) {
        self.until("замера", |bench| {
            bench.maker().is_busy && matches!(bench.last(), Some(CacheTask::WeighFile { .. }))
        });
        let note = FileNote::Takes(FilePace {
            takes: Duration::from_millis(takes),
            frame: Duration::from_millis(33),
        });
        let mut paces = FilePaces::within(self.home.path().join("paces"), CARD);
        paces.remember(&self.clip, note).unwrap();
        self.end(Ok(()));
    }

    /// Ждёт, пока возьмутся за копию, которую просят сейчас.
    fn copy(&mut self) -> (ProxyPart, FilmRecipe) {
        self.until("копии", |bench| {
            bench.maker().is_busy && matches!(bench.last(), Some(CacheTask::Proxy { .. }))
        });
        match self.last() {
            Some(CacheTask::Proxy { part, recipe }) => (part, recipe),
            other => panic!("{other:?}"),
        }
    }

    fn sources(&mut self) -> PictureSources {
        self.window.app().fake_playback().state().sources.clone()
    }
}

#[test]
fn a_heavy_file_is_measured_and_then_copied() {
    let mut bench = Bench::new("proxies-heavy");
    bench.wait();
    bench.weigh(20);
    let (part, recipe) = bench.copy();
    assert_eq!((part.source.clone(), part.number), (bench.clip.clone(), 0));
    assert_eq!(recipe, FilmRecipe::default());
    bench.window.harness.get_by_label("Proxies: 0 of 1");
    assert_eq!(
        bench.window.app().proxies.footage(),
        Some(Footage::Originals)
    );
}

#[test]
fn a_light_file_is_left_alone_until_the_limit_is_lowered() {
    let mut bench = Bench::new("proxies-light");
    bench.wait();
    bench.weigh(3);
    bench.wait();
    assert_eq!(bench.maker().started.len(), 1);
    bench.set(|settings| settings.heavy_percent = 5);
    bench.wait();
    bench.copy();
}

/// Рядом с лентами кадров замер вышел бы в несколько раз хуже настоящего.
#[test]
fn nothing_is_measured_while_the_window_reads_files_itself() {
    let by_hand = |settings: &mut ProxySettings| settings.files = ProxyChoice::ByHand;
    let mut bench = Bench::with("proxies-busy", by_hand);
    // Чтение длится дольше, чем стихают правки.
    let slowly =
        MockScenario::default().with_latency(MediaFeature::Thumbnails, Duration::from_secs(60));
    let app = bench.window.app();
    app.media = MediaService::new(Box::new(MockMediaProvider::new(slowly)));
    let source = app.document().media_sources()[0].clone();
    let intent = MediaIntent::Thumbnail {
        source: resolved_media_source(&source),
        at: Time::ZERO,
        size: thumbnail_request_size(app.document().settings().frame_size(), 64),
    };
    let clock = app.media_clock;
    app.media.submit(intent, clock).unwrap();
    bench.set(|settings| settings.files = ProxyChoice::Smart);
    bench.wait();
    assert_eq!(bench.last(), None);
    // Окно дочитало.
    let idle = MockMediaProvider::new(MockScenario::default());
    bench.window.app().media = MediaService::new(Box::new(idle));
    bench.wait();
    bench.weigh(1);
}

#[test]
fn by_hand_waits_for_the_owner_and_never_means_never() {
    let by_hand = |settings: &mut ProxySettings| settings.files = ProxyChoice::ByHand;
    let mut bench = Bench::with("proxies-by-hand", by_hand);
    bench.wait();
    assert_eq!(bench.last(), None);
    let clip = bench.clip.clone();
    bench.set(|settings| settings.set_wish(&clip, ProxyWish::Always));
    bench.wait();
    // Просили сами, поэтому и лёгкий файл получает копию.
    bench.weigh(1);
    bench.copy();
    bench.set(|settings| {
        settings.files = ProxyChoice::Everything;
        settings.set_wish(&clip, ProxyWish::Never);
    });
    bench.until("начатую копию бросили", |bench| {
        bench.maker().dropped == 1
    });
    let shelf = bench.sources().proxies.unwrap();
    assert_eq!(shelf, bench.window.app().proxies.shelf().without(&[clip]));
    bench.wait();
    assert_eq!(bench.maker().started.len(), 2);
}

/// Настройки закрыли и тут же свернули окно: насос узнаёт об этом тем же кадром, и копию делают без единого кадра.
#[test]
fn settings_closed_just_before_minimizing_let_the_copies_be_made() {
    let by_hand = |settings: &mut ProxySettings| settings.files = ProxyChoice::ByHand;
    let mut bench = Bench::with("proxies-minimized", by_hand);
    bench.wait();
    bench.window.app().state.settings.open();
    bench.window.settle();
    let clip = bench.clip.clone();
    bench.set(|settings| settings.set_wish(&clip, ProxyWish::Always));
    bench.wait();
    assert_eq!(bench.last(), None, "пока настраивают, не берутся");
    bench.window.minimizes_to_wait();
    bench.window.press_at_once(egui::Key::Escape);
    assert!(!bench.window.app().state.settings.is_open());
    bench
        .window
        .wait_while_minimized("замера", |app| app.fake_cache_maker.state().is_busy);
}

#[test]
fn a_failed_copy_is_not_repeated_until_it_is_written_differently() {
    let mut bench = Bench::new("proxies-failed");
    bench.set(|settings| {
        settings.coder = Some(FilmCoder::Processor("dnxhd".into()));
        settings.options = "profile=wrong".into();
    });
    bench.wait();
    bench.weigh(20);
    bench.copy();
    bench.end(Err(Stop::from("Invalid argument".to_owned())));
    bench.until("неудачи", |bench| {
        let known = bench.window.app().engine_ports.ahead();
        let plan = known.proxies.settled();
        plan.is_some_and(|plan| !plan.has_work())
    });
    bench
        .window
        .harness
        .get_by_label("Proxies cannot be written with dnxhd: Invalid argument");
    bench.wait();
    assert_eq!(bench.maker().started.len(), 2);
    bench.set(|settings| {
        settings.options = "profile=dnxhr_hq:pix_fmt=yuv422p".into();
        settings.measure = ProxyMeasure::BitRate;
        settings.megabits = 90;
    });
    bench.wait();
    let (_, recipe) = bench.copy();
    assert_eq!(recipe.options, "profile=dnxhr_hq:pix_fmt=yuv422p");
    assert_eq!(recipe.rate, media_engine::films::FilmRate::Megabits(90));
}

#[test]
fn only_the_ordinary_player_is_offered_proxies() {
    let mut bench = Bench::new("proxies-player");
    assert!(bench.sources().proxies.is_some());
    bench.window.app().toggle_originals();
    bench.window.settle();
    assert!(bench.sources().proxies.is_none(), "проверяют исходники");
    bench.window.app().toggle_originals();
    bench.set(|settings| {
        settings.in_use = false;
        settings.sharpen_stills = false;
    });
    let sources = bench.sources();
    assert!(sources.proxies.is_none());
    assert_eq!(sources.stills, media_engine::playback::Stills::AsPlayed);
}

#[test]
fn a_resolution_from_the_page_reaches_the_helper() {
    let mut bench = Bench::new("proxies-resolution");
    bench.wait();
    bench.weigh(30);
    bench.window.app().open_settings();
    bench.window.app().state.settings.page = SettingsPage::Proxies;
    bench.window.settle();
    bench.window.click("Resolution");
    bench.window.harness.get_by_role(Role::ComboBox).click();
    bench.window.settle();
    bench.window.click("640 × 360");
    bench.window.app().state.settings.close();
    bench.wait();
    let (part, _) = bench.copy();
    assert_eq!(part.look, media_engine::proxies::ProxyScale::LongSide(640));
}

#[test]
fn the_page_changes_the_format_and_tries_it() {
    let mut bench = Bench::new("proxies-page");
    bench.wait();
    bench.until("фоном меряют файл", |bench| {
        bench.maker().started.len() == 1
    });
    bench.window.app().open_settings();
    bench.window.app().state.settings.page = SettingsPage::Proxies;
    bench.window.settle();
    bench.window.click("FFmpeg encoder");
    let coder = Some(FilmCoder::Processor("dnxhd".into()));
    let settings = bench.window.app().workspace().settings().proxies.clone();
    assert_eq!(settings.coder, coder);
    assert!(
        settings.options.contains("dnxhr"),
        "без профиля он не пишет"
    );
    // Список остаётся открытым, пока в нём ищут.
    let list = bench.window.harness.get_by_role(Role::ComboBox);
    list.scroll_to_me();
    bench.window.settle();
    bench.window.harness.get_by_role(Role::ComboBox).click();
    bench.window.settle();
    let search = bench
        .window
        .harness
        .get_by_role_and_label(Role::TextInput, "Search encoders");
    search.click();
    bench.window.settle();
    bench
        .window
        .harness
        .event(egui::Event::Text("cineform".into()));
    bench.window.settle();
    let found = bench
        .window
        .harness
        .get_by_label("cfhd — GoPro CineForm HD");
    found.click();
    bench.window.settle();
    let settings = bench.window.app().workspace().settings().proxies.clone();
    assert_eq!(settings.coder, Some(FilmCoder::Processor("cfhd".into())));
    bench.set(|settings| settings.coder = Some(FilmCoder::Processor("dnxhd".into())));
    let check = bench.window.harness.get_by_label("Check on this computer");
    check.scroll_to_me();
    bench.window.settle();
    bench.window.click("Check on this computer");
    bench.until("пробы записи", |bench| {
        matches!(bench.last(), Some(CacheTask::Check { .. }))
    });
    let recipe = match bench.last() {
        Some(CacheTask::Check { recipe }) => recipe,
        other => panic!("{other:?}"),
    };
    assert_eq!(Some(recipe.coder.clone()), coder);
    // Помощник погиб. Негодной запись не названа, а что случилось, человек видит.
    bench.end(Err(Stop::from("It died".to_owned())));
    bench.until("конца пробы", |bench| {
        !bench.window.app().awaits_trials()
    });
    bench
        .window
        .harness
        .get_by_label_contains("The check did not finish");
    bench.window.click("Check on this computer");
    bench.until("второй пробы", |bench| {
        bench.maker().is_busy && matches!(bench.last(), Some(CacheTask::Check { .. }))
    });
    // Теперь отказал кодер: ответ помощник оставил на диске.
    let unfit = Answer::Unfit("no such profile".to_owned().into());
    recipe_check::keep(&recipe, unfit).unwrap();
    bench.end(Ok(()));
    bench.until("ответа", |bench| !bench.window.app().awaits_trials());
    bench
        .window
        .harness
        .get_by_label("Does not work: no such profile");
    let check = bench.window.app().recipe_check();
    assert_eq!(check, Some(RecipeCheck::Fails("no such profile".into())));
    bench.set(|settings| settings.coder = Some(FilmCoder::Card(FilmFormat::Apv)));
    assert!(
        bench
            .window
            .harness
            .query_by_label_contains("Does not work")
            .is_none(),
        "ответ был о другой записи"
    );
}
