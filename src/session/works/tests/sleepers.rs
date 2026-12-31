//! Работа спит, уступая глазам, и держит плёнку под замком. Срока у сна здесь нет: проснуться она может только по звонку.
use super::{
    card::{Shooting, opened, still},
    silence::{LONG_ENOUGH, soon_noticed},
    *,
};
use crate::{
    engine::shelves::Shelves,
    export::{ExportAudio, ExportFormat, ExportJobId, ExportQuality, ExportRequest},
    model::time::TimeRange,
};
use std::{path::PathBuf, sync::atomic::AtomicU32};

/// Стенд, где снимают плёнку, а окно рассказывает о себе, когда велят.
struct Studio {
    bench: Bench,
    attention: attention::Attention,
    desk: ExportDesk,
    runner: FakeRunner,
    film: PathBuf,
    shot: Arc<AtomicU32>,
    is_enough: Arc<AtomicBool>,
    folder: TempDir,
}

impl Studio {
    fn new(limits: ClientSettings) -> Self {
        let runner = FakeRunner::default();
        let desk = ExportDesk::alone(Box::new(runner.clone()), 1);
        // Словам окна верят дольше, чем длится проверка: другого срока у сна нет.
        let attention = attention::Attention::trusting(desk.clone(), PATIENCE * 10);
        let folder = TempDir::new("studio");
        let film = folder.file("film");
        let (shot, is_enough) = (Arc::<AtomicU32>::default(), Arc::<AtomicBool>::default());
        let shooting = Shooting {
            film: film.clone(),
            shot: Arc::clone(&shot),
            is_enough: Arc::clone(&is_enough),
        };
        let bench = Bench::made_of(limits, Some(Arc::new(Of(shooting))), |tools| {
            tools.attention = attention.clone();
        });
        Self {
            bench,
            attention,
            desk,
            runner,
            film,
            shot,
            is_enough,
            folder,
        }
    }

    /// Начинает съёмку и ждёт первого кадра.
    fn shoots(&self) -> JobId {
        let bench = &self.bench;
        let job = bench.orders(bench.owner, "frame.shoot", json!({}));
        self.shoots_more(0);
        job
    }

    fn shoots_more(&self, before: u32) {
        until("съёмки", || self.shots() > before);
    }

    fn shots(&self) -> u32 {
        self.shot.load(Ordering::SeqCst)
    }

    fn is_film_free(&self) -> bool {
        opened(&self.film).try_lock().is_ok()
    }

    fn plays(&self) {
        self.attention.watch(attention::Sight {
            is_playing: true,
            ..still()
        });
    }

    /// Работа уснула посреди съёмки: плёнка у неё.
    fn falls_asleep(&self, job: JobId) {
        self.plays();
        let is_paused = |state: &JobState| *state == JobState::Paused;
        self.bench.wait(job, "паузы", is_paused);
        assert!(!self.is_film_free(), "ради показа плёнку не закрывают");
    }

    fn orders_an_export(&self) -> ExportJobId {
        order_a_video(&self.desk, &self.bench.document(), &self.folder)
    }
}

/// Заказывает видео этого монтажа.
pub(super) fn order_a_video(
    desk: &ExportDesk,
    document: &Project,
    folder: &TempDir,
) -> ExportJobId {
    let settings = document.settings();
    let request = ExportRequest {
        output: folder.file("film.mp4"),
        publishing: Default::default(),
        range: TimeRange::new(Time::ZERO, document.content_duration()).unwrap(),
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
    let submitted = desk.submit(request, document, Default::default(), &shelves);
    submitted.unwrap()
}

fn until(what: &str, is_so: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// О заказе экспорта ждущим звонят, пока помощник ещё не запущен: файлы, которые он откроет, надо отпустить раньше. Ушедшему не звонят.
#[test]
fn an_order_calls_those_who_wait_before_the_helper_starts() {
    let studio = Studio::new(ClientSettings::default());
    let mut ear = studio.bench.host.ear_for_executors(&[]);
    let woken = studio.attention.wakes(ear.waker());
    assert!(!studio.attention.is_exporting());
    studio.orders_an_export();
    // Звонок раздался раньше, чем стали слушать, и всё равно услышан.
    assert!(ear.wait_for_news(PATIENCE), "звонок пропал");
    assert!(studio.attention.is_exporting());
    let is_quiet = studio.runner.script().started.is_empty();
    assert!(is_quiet, "помощник опередил звонок");
    drop(woken);
    studio.attention.stir();
    assert!(!ear.has_news());
}

/// «Стоп», другой проект и конец программы будят спящего так же, как экспорт: он уходит и плёнку отпускает.
#[test]
fn everything_that_ends_a_work_wakes_a_sleeper() {
    type Deed = fn(&mut Bench, JobId);
    let cancels: Deed = |bench, job| {
        let session = bench.host.session();
        session.cancel_job(bench.owner, job).unwrap();
    };
    let opens: Deed = |bench, _| drop(bench.host.open(Opened::new(spoken_film().0)).unwrap());
    let closes: Deed = |bench, _| bench.engine.close();
    for (what, deed) in [
        ("стоп", cancels),
        ("другой проект", opens),
        ("конец программы", closes),
    ] {
        let mut studio = Studio::new(ClientSettings::default());
        let job = studio.shoots();
        studio.falls_asleep(job);
        deed(&mut studio.bench, job);
        until(what, || studio.is_film_free());
    }
}

/// Экспорт заказывают в тот самый миг, когда работа укладывается спать: посмотрела, что его нет, но ещё не уснула. Пропади такой звонок, она проспала бы его
/// насовсем. Мига этого не поймать, поэтому пробуют много раз.
#[test]
fn a_call_between_the_look_and_the_sleep_is_not_lost() {
    let studio = Studio::new(ClientSettings::default());
    let job = studio.shoots();
    for _ in 0..200 {
        let before = studio.shots();
        studio.plays();
        let export = studio.orders_an_export();
        until("плёнки", || studio.is_film_free());
        studio.desk.queue().cancel(export);
        studio.attention.watch(still());
        studio.shoots_more(before);
    }
    studio.is_enough.store(true, Ordering::SeqCst);
    let state = studio.bench.ended(job);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
}

/// Показ идёт дольше, чем работе позволено молчать. Спящая не молчит: её не останавливают, а проснувшись, она доделывает своё.
#[test]
fn a_sleeper_is_not_taken_for_a_silent_one() {
    let studio = Studio::new(soon_noticed());
    let job = studio.shoots();
    studio.falls_asleep(job);
    std::thread::sleep(LONG_ENOUGH);
    assert_eq!(studio.bench.job(job).state, JobState::Paused);
    let before = studio.shots();
    studio.attention.watch(still());
    studio.shoots_more(before);
    studio.is_enough.store(true, Ordering::SeqCst);
    let state = studio.bench.ended(job);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
}
