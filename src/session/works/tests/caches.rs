//! Уборка кеша: когда идёт сама, что после неё забывают и что остаётся на диске, если передумали.
use super::*;
use crate::{
    engine::{
        cache_care::{CacheCare, CacheKind},
        shelves::Shelves,
    },
    export::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, fake::FakeRunner},
    model::time::{Time, TimeRange},
    session::services::media::cache::{
        AFTER_EXPORT, CLEAR, CacheRules, CacheShelf, FREED, NOW, TIDY,
    },
};

/// Кеш в своей папке и ряд, который его прибирает.
struct Cache {
    folder: TempDir,
    bench: Bench,
}

impl Cache {
    /// `kept` — сколько байт в нём лежит ещё до запуска.
    fn holding(kept: usize) -> Self {
        Self::beside(kept, |_| ())
    }

    /// То же, но и остальные инструменты нужны не обычные.
    fn beside(kept: usize, change: impl FnOnce(&mut Tools)) -> Self {
        let folder = TempDir::new("works-cache");
        let own = Self::file_in(&folder, CacheKind::Frames, "00000000000000aa");
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, vec![0_u8; kept]).unwrap();
        // Свежего уборка не трогает: им могли пользоваться только что.
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3_600);
        std::fs::File::open(&own)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        let home = folder.path().to_owned();
        let bench = Bench::with(|tools| {
            let care = CacheCare::of(home);
            tools.media.memory.cache = CacheShelf::new(&care, tools.afresh.clone());
            tools.media.cache = care;
            change(tools);
        });
        Self { folder, bench }
    }

    /// То же рядом с видео, которое пишется.
    fn beside_export(kept: usize) -> (Self, ExportDesk) {
        let mut desk = None;
        let own = Self::beside(kept, |tools| {
            let gates = tools.media.cache.gates().clone();
            let own = ExportDesk::new(Box::new(FakeRunner::default()), 1, gates);
            exports(&own);
            tools.attention = attention::Attention::new(own.clone());
            desk = Some(own);
        });
        (own, desk.unwrap())
    }

    fn file_in(folder: &TempDir, kind: CacheKind, name: &str) -> std::path::PathBuf {
        folder.path().join(kind.folder()).join(name)
    }

    fn is_kept(&self) -> bool {
        Self::file_in(&self.folder, CacheKind::Frames, "00000000000000aa").exists()
    }

    fn rules(&self, change: impl FnOnce(&mut CacheRules)) {
        let mut chosen = self.bench.chosen.lock().unwrap();
        change(&mut chosen.media.cache);
    }

    /// Работы этого имени по порядку: чем кончилась каждая.
    fn ended(&self, kind: &str) -> Vec<JobState> {
        let session = self.bench.host.session();
        let told = session.handle(self.bench.owner, RequestId(9), Request::Situation);
        let ServerMessage::Situation { situation, .. } = told else {
            panic!("ждали состояния: {told:?}");
        };
        let own = situation
            .jobs
            .into_iter()
            .filter(|job| job.kind == kind && job.state.is_over());
        own.map(|job| job.state).collect()
    }

    fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so(self) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Проект открыли — кеш прибрали один раз, и без причины больше не ходят. Легло большое, открыли настройки или сменили предел — идут снова, но пока
/// предел выбирают, действует прежний.
#[test]
fn the_cache_is_tidied_when_it_grows_or_the_rules_change() {
    let cache = Cache::holding(1_000);
    cache.until("уборки при открытии", |own| {
        own.ended(TIDY).len() == 1
    });
    let shelf = cache.bench.engine.cache();
    assert_eq!(shelf.usage().unwrap().whole(), 1_000);
    cache.bench.turns_down();
    shelf.has_grown();
    cache.until("уборки после записи", |own| {
        own.ended(TIDY).len() == 2
    });
    assert!(cache.is_kept(), "в предел он умещается");

    // Настройки открыли: на странице должно стоять нынешнее, а выбирать предел ещё не начали.
    shelf.limits_are_chosen(true);
    cache.until("уборки для страницы", |own| {
        own.ended(TIDY).len() == 3
    });
    cache.rules(|rules| rules.limit = 10);
    shelf.has_grown();
    cache.until("уборки посреди выбора", |own| {
        own.ended(TIDY).len() == 4
    });
    assert!(cache.is_kept(), "предел ещё выбирают, и действует прежний");
    shelf.limits_are_chosen(false);
    cache.until("уборки по новому пределу", |own| {
        own.ended(TIDY).len() == 5
    });
    assert!(!cache.is_kept());
    assert_eq!(shelf.usage().unwrap().whole(), 0);
}

/// Очистили — всё, что готовили впрок, понадобится заново: службам велят забыть, за что они уже брались.
#[test]
fn clearing_makes_every_service_start_afresh() {
    let cache = Cache::holding(1_000);
    cache.until("уборки при открытии", |own| {
        own.ended(TIDY).len() == 1
    });
    let bench = &cache.bench;
    let job = bench.orders(bench.owner, CLEAR, json!({ "kinds": ["frames"] }));
    let ended = bench.ended(job);
    let JobState::Done { result } = ended else {
        panic!("кеш не очищен: {ended:?}");
    };
    let result = result.unwrap();
    assert_eq!(
        (&result["freed"], &result["bytes"]["frames"]),
        (&json!(1_000), &json!(0))
    );
    assert!(!cache.is_kept());
    // Уборка сама себе заказчик, и забыть о сделанном велели и ей.
    cache.until("новой уборки", |own| own.ended(TIDY).len() == 2);
}

/// Стереть вышло не всё. Работа говорит об этом прямо, но и половина — повод забыть прежнее: стёртого на диске уже нет.
#[test]
fn a_half_cleared_cache_is_forgotten_too() {
    let cache = Cache::holding(1_000);
    cache.until("уборки при открытии", |own| {
        own.ended(TIDY).len() == 1
    });
    // Вместо папки — файл: прочесть её нельзя.
    std::fs::write(cache.folder.path().join(CacheKind::Covers.folder()), "").unwrap();
    let bench = &cache.bench;
    let kinds = json!({ "kinds": ["veils", "frames"] });
    let job = bench.orders(bench.owner, CLEAR, kinds);
    let ended = bench.ended(job);
    let JobState::Failed { refusal } = ended else {
        panic!("стёрлось не всё, а работа довольна: {ended:?}");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::CACHE_NOT_CLEARED));
    assert!(!cache.is_kept(), "остальное стирают всё равно");
    assert_eq!(refusal.details[FREED], json!(1_000));
    let shelf = bench.engine.cache();
    assert_ne!(shelf.era(CacheKind::Frames), 0);
    assert_eq!(shelf.era(CacheKind::Proxies), 0, "о соседних не забывают");
}

/// Ставит в очередь видео, которое никогда не допишется.
fn exports(desk: &ExportDesk) {
    let (project, _, _) = spoken_film();
    let settings = project.settings();
    let folder = TempDir::new("works-cache-export");
    let request = ExportRequest {
        output: folder.file("film.mp4"),
        publishing: Default::default(),
        range: TimeRange::new(Time::ZERO, project.content_duration()).unwrap(),
        frame_size: settings.frame_size(),
        frame_rate: settings.frame_rate(),
        format: ExportFormat::ALL[0],
        quality: ExportQuality::Standard,
        audio: ExportAudio::Include,
        spare: Default::default(),
        row: None,
        frame: None,
    };
    let shelves = Shelves::within("/nonexistent");
    let mut queue = desk.queue();
    let submitted = queue.submit(request, &project, Default::default(), &shelves);
    submitted.unwrap();
}

/// Экспорт пишет другая программа, и её плёнку из-под неё не стирают. Остальному кешу он не мешает.
#[test]
fn what_an_export_needs_is_not_cleared_under_it() {
    let (cache, _desk) = Cache::beside_export(1_000);
    let bench = &cache.bench;
    let masks = json!({ "kinds": ["cutouts"] });
    let ended = bench.ended(bench.orders(bench.owner, CLEAR, masks));
    let JobState::Failed { refusal } = ended else {
        panic!("маски стёрли под экспортом");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::CACHE_IN_EXPORT));
    assert_eq!(refusal.details[AFTER_EXPORT], json!(["cutouts"]));
    let now = refusal.details[NOW].as_array().unwrap();
    assert!(now.contains(&json!("frames")) && !now.contains(&json!("cutouts")));
    assert_eq!(bench.engine.cache().era(CacheKind::Cutouts), 0);

    // Просят всё сразу: разрешённое стирают, а остальное называют.
    let every = json!({ "kinds": CacheKind::ALL });
    let ended = bench.ended(bench.orders(bench.owner, CLEAR, every));
    let JobState::Done { result } = ended else {
        panic!("разрешённое не стёрто: {ended:?}");
    };
    let result = result.unwrap();
    assert_eq!(result[FREED], json!(1_000));
    let left_alone = result[AFTER_EXPORT].as_array().unwrap();
    assert_eq!(left_alone.len(), CacheKind::ALL.len() - now.len());
    assert!(!cache.is_kept());
    assert_eq!(bench.engine.cache().era(CacheKind::Cutouts), 0);
}

/// Очистку нескольких полок начали раньше, чем попросили видео, и до нужных ему она ещё не дошла. Заказ занимает их сам, в тот же миг, и она их обходит.
#[test]
fn a_clearing_begun_before_an_export_gives_way_to_it() {
    let mut desk = None;
    let cache = Cache::beside(1_000, |tools| {
        let gates = tools.media.cache.gates().clone();
        let own = ExportDesk::new(Box::new(FakeRunner::default()), 1, gates);
        tools.attention = attention::Attention::new(own.clone());
        desk = Some(own);
    });
    let bench = &cache.bench;
    let needed = [CacheKind::Cutouts, CacheKind::Covers].map(|kind| puts_old(&cache.folder, kind));
    let gates = bench.engine.works.tools().media.cache.gates().clone();
    let writing = gates.write(CacheKind::Frames, &|| false).unwrap();
    let kinds = json!({ "kinds": ["frames", "cutouts", "veils"] });
    let job = bench.orders(bench.owner, CLEAR, kinds);
    bench.wait(job, "очистки", is_running);
    cache.until("полку закрыли", |_| {
        gates.write(CacheKind::Frames, &|| true).is_none()
    });
    exports(desk.as_ref().unwrap());
    drop(writing);
    let ended = bench.ended(job);
    let JobState::Done { result } = ended else {
        panic!("разрешённое не стёрто: {ended:?}");
    };
    let result = result.unwrap();
    assert_eq!(result[FREED], json!(1_000));
    assert_eq!(result[AFTER_EXPORT], json!(["cutouts", "veils"]));
    assert!(!cache.is_kept() && needed.iter().all(|own| own.exists()));
}

/// Кладёт на полку готовое, которым давно не пользовались: такое уборка берёт первым.
fn puts_old(folder: &TempDir, kind: CacheKind) -> std::path::PathBuf {
    let own = Cache::file_in(folder, kind, "00000000000000bb");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, vec![0_u8; 1_000]).unwrap();
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(7_200);
    let file = std::fs::File::open(&own).unwrap();
    file.set_modified(long_ago).unwrap();
    own
}

/// Место кончилось посреди экспорта. Уборка освобождает его, но маску, которую он читает, не трогает; кончился экспорт — уходит и она. Со стёртым меняется и номер полки: готовому на
/// ней больше не верят, а соседним верят.
#[test]
fn a_tidy_leaves_alone_what_an_export_needs() {
    let (cache, desk) = Cache::beside_export(1_000);
    cache.until("первой уборки", |own| {
        own.ended(TIDY).len() == 1
    });
    let mask = puts_old(&cache.folder, CacheKind::Cutouts);
    let shelf = cache.bench.engine.cache();
    cache.rules(|rules| rules.limit = 10);
    shelf.has_grown();
    // Уборок выходит одна или две: о выросшем кеше могли услышать раньше, чем о новом пределе. Остальное прибирают и под экспортом.
    cache.until("освобождённого места", |own| {
        !own.is_kept() && own.ended(TIDY).len() == own.bench.jobs_of(TIDY).len()
    });
    assert!(mask.exists(), "маску убрали из-под экспорта");
    assert_eq!(shelf.era(CacheKind::Cutouts), 0);
    assert_ne!(shelf.era(CacheKind::Frames), 0, "о стёртом не сказали");
    let before = shelf.era(CacheKind::Frames);

    let mut queue = desk.queue();
    let running: Vec<_> = queue.jobs().iter().map(|job| job.id()).collect();
    running.into_iter().for_each(|job| queue.cancel(job));
    drop(queue);
    cache.until("конца экспорта", |own| {
        !own.bench.engine.attention().is_exporting()
    });
    shelf.has_grown();
    cache.until("уборки маски", |own| {
        !mask.exists() && own.ended(TIDY).len() == own.bench.jobs_of(TIDY).len()
    });
    assert_ne!(shelf.era(CacheKind::Cutouts), 0);
    assert_eq!(
        shelf.era(CacheKind::Frames),
        before,
        "там ничего не стирали"
    );
}

/// Чистить можно только названное, и чужой программе — только с правом на устройство программы.
#[test]
fn a_cache_is_cleared_only_by_those_who_may() {
    let cache = Cache::holding(1_000);
    let bench = &cache.bench;
    for input in [
        json!({ "kinds": [] }),
        json!({ "kinds": ["everything"] }),
        json!({}),
    ] {
        let refusal = bench.acts(bench.owner, CLEAR, input).unwrap_err();
        assert_eq!(refusal.code, RefusalCode::Malformed);
    }
    let guest = bench.guest("helper", &[Right::ReadProject, Right::EditDirectly]);
    let refusal = bench
        .acts(guest, CLEAR, json!({ "kinds": ["frames"] }))
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    assert!(cache.is_kept());
}
