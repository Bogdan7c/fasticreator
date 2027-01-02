//! Файл с физикой ждёт всего, от чего зависит падение: пока пол вырезают, писать нечего, а не вырежут — это отказ, а не файл с падением сквозь пол.
use super::*;
use crate::test_support::DirectEdits as _;
use crate::{
    engine::{
        mask_making::fake::{FakeMaskMaking, MakingProgress},
        steady_making::fake::{FakeSteadyMaking, SteadyProgress},
    },
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        steadiness::Steadiness,
        time::TICKS_PER_SECOND,
    },
    session::services::{
        ahead::physics::{
            keep::KEPT,
            recorder::fake::{FLOOR_SECONDS, cuts_floor, falling_on_a_cut_out},
            waiting::{Awaited, Needed},
        },
        objects::{ObjectMeans, Objects},
    },
};
use media_engine::{
    error::EngineError,
    stacks::{Absent, Lack},
    steady::Steadied,
};
use operations::wire::ids::Numbered as _;

/// Буква падает на пол, вырезанный из ролика. Вырезает его подставная служба: ход задаёт проверка.
struct Floor {
    bench: Bench,
    paper: Paper,
    folders: Arc<Folders>,
    masks: FakeMaskMaking,
    steady: FakeSteadyMaking,
    film: Project,
    floor: ClipId,
}

/// Кто считает.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Counts {
    OnCard,
    OnPaper,
}

impl Floor {
    fn new(counts: Counts) -> Self {
        Self::having(counts, |_| ())
    }

    /// `choose` меняет службы раньше, чем откроется монтаж.
    fn having(counts: Counts, choose: impl FnOnce(&mut Tools)) -> Self {
        let folders = Arc::new(Folders::new());
        let (film, floor) = falling_on_a_cut_out(&folders.folder);
        let (paper, masks) = (Paper::default(), FakeMaskMaking::default());
        let steady = FakeSteadyMaking::default();
        masks.state().progress = Some(MakingProgress::Working(0.846));
        masks.state().veil_progress = Some(MakingProgress::Ready);
        let recorder = match counts {
            Counts::OnCard => by_the_works(),
            Counts::OnPaper => paper.recorder(),
        };
        let bench = Bench::with(|tools| {
            tools.workshop = match counts {
                Counts::OnCard => Arc::new(Shop(kit_in(&folders))),
                Counts::OnPaper => folders.clone(),
            };
            let drafts = folders.folder.path().join("drafts");
            let home = Arc::new(fake::settled(&folders, film.clone()));
            records_with(tools, (drafts, recorder), home);
            let means = ObjectMeans::default().masked_by(fake::masks(&masks));
            let means = means.steadied_by(fake::steady(&steady));
            tools.objects = Objects::new(means, tools.media.cache.gates());
            tools.models = fake::models_for_masks();
            choose(tools);
        });
        Self {
            bench,
            paper,
            folders,
            masks,
            steady,
            film,
            floor,
        }
    }

    fn opens(&self) {
        let film = Opened::new(self.film.clone());
        self.bench.host.open(film).unwrap();
    }

    fn cuts(&self, from: f64, until: f64) {
        cuts_floor(&self.film, &self.folders.shelves().unwrap(), from, until);
    }

    fn keeps(&self) -> JobId {
        self.bench.orders(self.bench.owner, KEEP, json!({}))
    }

    fn awaited(&self) -> Option<Awaited> {
        self.bench.engine.ahead().physics.awaited()
    }

    fn waits_for(&self, what: Needed) -> Awaited {
        until("ожидания", &|| {
            self.awaited()
                .is_some_and(|own| own.what == what && own.share > 0.0)
        });
        self.awaited().unwrap()
    }

    /// Что о записи слышит чужая программа.
    fn told(&self) -> Value {
        let told = self.bench.reads(self.bench.owner, KEPT, json!({}));
        told.unwrap()[0].clone()
    }

    fn files(&self) -> Vec<PathBuf> {
        KeptShelf::files_in(&self.folders.beside("film.fcreator")).unwrap()
    }

    /// Ничего рядом с проектом: ни файла, ни черновика, ни пустой папки.
    fn has_nothing_beside(&self) -> bool {
        !self.folders.beside("film.fcreator").exists()
    }

    fn lacks(&self, lack: Lack) {
        let clip = self.floor.value();
        self.paper.lacks([Absent { clip, lack }]);
    }

    fn refused(&self, job: JobId) -> Refusal {
        match self.bench.ended(job) {
            JobState::Failed { refusal } => refusal,
            other => panic!("ждали отказа: {other:?}"),
        }
    }
}

fn kit_in(folders: &Folders) -> Kit {
    let gpu = media_engine::test_support::gpu();
    Kit {
        neural: media_engine::Neural::start(gpu.clone(), || {}).unwrap(),
        gpu,
        shelves: folders.shelves().unwrap(),
        prepared: Default::default(),
        trials: FormatTrials::within(folders.folder.path().to_owned(), "test card"),
        overheard: Default::default(),
        solids: None,
    }
}

/// Пол вырезан наполовину, и человек просит сохранить. Файла нет, причина названа; вырезали до конца — файл один, и падение в нём то же, что и там, где пол был готов заранее.
#[test]
fn a_recording_waits_for_the_outline_to_the_very_end() {
    let (half, whole) = (FLOOR_SECONDS / 2.0, FLOOR_SECONDS);
    let late = Floor::new(Counts::OnCard);
    late.cuts(0.0, half);
    late.opens();
    let job = late.keeps();
    let awaited = late.waits_for(Needed::ObjectMask);
    assert_eq!((awaited.clip, awaited.share), (late.floor, 0.846));
    let told = late.told();
    assert_eq!(told["waits_for"]["what"], "object_mask");
    assert_eq!(told["waits_for"]["clip"], json!(late.floor.name()));
    assert_eq!(told["writing"], Value::Null, "писать ещё не начали");
    assert!(late.has_nothing_beside());
    assert!(!late.bench.job(job).state.is_over());

    late.cuts(half, whole);
    late.masks.state().progress = Some(MakingProgress::Ready);
    done(late.bench.ended(job));
    assert_eq!(late.awaited(), None);

    let ready = Floor::new(Counts::OnCard);
    ready.cuts(0.0, whole);
    ready.masks.state().progress = Some(MakingProgress::Ready);
    ready.opens();
    done(ready.bench.ended(ready.keeps()));
    let [late, ready] = [&late, &ready].map(|own| {
        let files = own.files();
        assert_eq!(files.len(), 1, "{files:?}");
        files[0].clone()
    });
    assert_eq!(late.file_name(), ready.file_name());
    assert!(fs::read(&late).unwrap() == fs::read(&ready).unwrap());
}

/// Пола не будет: вырезание отказало, за него никто не берётся, на компьютере нет сетей. Это три названных отказа, а не три файла.
#[test]
fn an_outline_that_will_not_come_is_a_refusal() {
    let why = |floor: &Floor| {
        floor.lacks(Lack::ObjectMask);
        floor.opens();
        let refusal = floor.refused(floor.keeps());
        assert!(floor.has_nothing_beside());
        assert_eq!(floor.awaited(), None);
        let why = refusal.details.get("why").cloned();
        (refusal.reason.unwrap(), why)
    };
    let not_whole = kernel::reasons::PHYSICS_NOT_WHOLE;

    let failed = Floor::new(Counts::OnPaper);
    let failure = MakingProgress::Failed(EngineError::NothingToTrack);
    failed.masks.state().progress = Some(failure);
    assert_eq!(why(&failed), (not_whole.into(), Some(json!("failed"))));

    let idle = Floor::new(Counts::OnPaper);
    idle.bench
        .chosen
        .lock()
        .unwrap()
        .objects
        .cutting
        .starts_at_once = false;
    assert_eq!(why(&idle), (not_whole.into(), Some(json!("not_started"))));

    let bare = Floor::having(Counts::OnPaper, |tools| {
        tools.models = ModelShelf::new(Arc::new(FakeModels::default()));
    });
    let (reason, _) = why(&bare);
    assert_eq!(&*reason, kernel::reasons::MASKS_MODEL_ABSENT);
}

/// Файла с полом на диске нет: без его картинки падение вышло бы другим, и отказ называет именно его. А пропавшая музыка, которой на падающих предметах нет, записи не мешает.
#[test]
fn only_a_lost_file_of_the_fall_stops_the_recording() {
    let without_floor = Floor::new(Counts::OnPaper);
    std::fs::remove_file(without_floor.folders.folder.file("floor.mp4")).unwrap();
    without_floor.opens();
    let refusal = without_floor.refused(without_floor.keeps());
    assert_eq!(refusal.details["why"], "file_missing");
    assert_eq!(refusal.details["media_name"], "floor.mp4");
    assert!(without_floor.has_nothing_beside());

    let mut without_music = Floor::new(Counts::OnPaper);
    let length = Time::from_ticks(TICKS_PER_SECOND);
    let music = MediaSourceSpec::new("song.wav", MediaStreams::only(MediaKind::Audio), length);
    let music = music.with_path("/nonexistent/song.wav");
    without_music.film.add_source(music).unwrap();
    without_music.opens();
    done(without_music.bench.ended(without_music.keeps()));
    assert_eq!(without_music.files().len(), 1);
}

/// Пока ждут, «Стоп» слышат как обычно, и после него рядом с проектом пусто.
#[test]
fn a_waiting_recording_can_be_stopped() {
    let floor = Floor::new(Counts::OnPaper);
    floor.lacks(Lack::ObjectMask);
    floor.opens();
    let job = floor.keeps();
    floor.waits_for(Needed::ObjectMask);
    let session = floor.bench.host.session();
    session.cancel_job(floor.bench.owner, job).unwrap();
    assert_eq!(floor.bench.ended(job), JobState::Cancelled);
    assert_eq!(floor.awaited(), None);
    assert!(floor.has_nothing_beside());
}

/// Ролик стоит там, куда его привела стабилизация, а путь камеры ещё считают. Запись дожидается и его, и приход ответа её не роняет.
#[test]
fn a_recording_waits_for_the_camera_path() {
    let floor = Floor::new(Counts::OnPaper);
    floor.steady.state().measuring = Some(0.25);
    floor.lacks(Lack::SteadyPath);
    floor.opens();
    let command = EditorCommand::SetClipSteadiness {
        clip: floor.floor,
        steadiness: Some(Steadiness::default()),
    };
    floor.bench.person(command);
    let job = floor.keeps();
    let awaited = floor.waits_for(Needed::SteadyPath);
    assert!((awaited.share - 0.25).abs() < 1e-6, "{awaited:?}");
    floor.paper.lacks([]);
    let mut steady = floor.steady.state();
    steady.measuring = None;
    let path = Arc::new(Steadied::shifted([0.0; 2], 1.0, None));
    steady.progress = Some(SteadyProgress::Ready(path));
    drop(steady);
    done(floor.bench.ended(job));
    assert_eq!(floor.files().len(), 1);
}

/// Предмет вырезали заново и чуть иначе: документ прежний, а падение другое. Прежний файл не нужен больше никому, и после записи проекта остаётся один.
#[test]
fn a_file_replaced_by_a_newer_one_goes_after_the_project_is_saved() {
    let lab = Lab::new();
    lab.keeps();
    let first = lab.beside_of("film");
    lab.paper.cuts_anew();
    lab.keeps();
    assert_eq!(
        lab.beside_of("film").len(),
        2,
        "до записи проекта не трогают"
    );
    lab.bench
        .person(EditorCommand::AddMarker { at: Time::ZERO });
    lab.saves();
    let left = lab.beside_of("film");
    assert_eq!(left.len(), 1, "{left:?}");
    assert_ne!(left, first);
}

/// Такой же второй файл, но записали его не здесь: может быть, на другом компьютере, где буквы чуть другие. Без спроса его не убирают.
#[test]
fn a_file_from_elsewhere_stays() {
    let lab = Lab::new();
    lab.keeps();
    lab.reopens("film");
    lab.paper.cuts_anew();
    lab.keeps();
    lab.bench
        .person(EditorCommand::AddMarker { at: Time::ZERO });
    lab.saves();
    assert_eq!(lab.beside_of("film").len(), 2);
}
