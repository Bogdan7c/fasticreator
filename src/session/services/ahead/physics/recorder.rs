//! Кто считает физику и пишет её в файл.
use super::{nothing_to_count, refusal_of};
use crate::{
    engine::{
        ports::{Kit, input},
        solids::{FinalBodies, KeepFailure, KeepPlace, KeptShelf, KeptStanding, Recording},
        whole_montage::{AssemblyError, bodies_for_file},
    },
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        drafts::not_written,
        underway::{Eyes, Underway, left},
    },
};
use kernel::reasons;
use media_engine::{error::EngineError, playback::Wake};
use protocol::{Refusal, RefusalCode};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Как часто смотреть, не ждут ли видеокарту глаза: о начале показа не звонит никто.
const LOOKS_EVERY: Duration = Duration::from_millis(30);

/// Монтаж, физику которого пишут, каким его видно из названного места.
#[derive(Clone, Copy)]
pub struct Montage<'a> {
    pub document: &'a Project,
    pub knowledge: &'a Knowledge,
}

/// Находит тела монтажа. Досчитывает их [`Bodies::record`].
pub type Recorder =
    Arc<dyn Fn(Montage<'_>, &Underway<'_>) -> Result<Box<dyn Bodies>, Refusal> + Send + Sync>;

/// Тела монтажа, какими их увидит экспорт.
pub trait Bodies {
    /// Куда на этой полке ложится их файл. `None` — такого места у полки нет.
    fn place_on(&self, shelf: &KeptShelf, place: KeepPlace) -> Option<PathBuf>;

    /// Лежит ли там уже этот самый расчёт, целый.
    fn is_ready_at(&self, path: &Path) -> bool;

    /// Что ещё лежит от этого монтажа.
    fn standing(&self, shelf: &KeptShelf) -> KeptStanding;

    /// Досчитывает и пишет в черновик. `did` — какая доля готова.
    fn record(
        &self,
        draft: &Path,
        underway: &Underway<'_>,
        did: &mut dyn FnMut(f32),
    ) -> Result<(), Refusal>;

    /// Черновик встал на место.
    fn stands_at(&self, path: &Path) -> Result<(), Refusal>;
}

/// Тот же расчёт, что и у показа: второй занял бы ещё столько же видеопамяти и считал бы то же самое.
pub fn by_the_works() -> Recorder {
    Arc::new(|montage, underway| {
        let kit = underway.kit()?;
        let bodies = counted(montage, &kit, underway)?;
        Ok(Box::new(ByTheWorks(bodies)))
    })
}

fn counted(
    montage: Montage<'_>,
    kit: &Kit,
    underway: &Underway<'_>,
) -> Result<FinalBodies, Refusal> {
    let bodies = bodies_for_file(
        (&kit.gpu, kit.shelves.clone()),
        &kit.physics()?,
        (montage.document.clone(), montage.knowledge),
        underway.stop_flag().as_atomic(),
    );
    let bodies = bodies.map_err(|error| match error {
        AssemblyError::Unheard(EngineError::Cancelled) => left(),
        AssemblyError::Unheard(error) => input::engine_failed(&error),
        AssemblyError::Unreadable(_) => {
            eprintln!("Физика не записана: {error}");
            Refusal::new(RefusalCode::Failed)
                .because(reasons::ENGINE_FAILED)
                .with("why", "unreadable_project")
        }
    })?;
    bodies.ok_or_else(nothing_to_count)
}

struct ByTheWorks(FinalBodies);

impl Bodies for ByTheWorks {
    fn place_on(&self, shelf: &KeptShelf, place: KeepPlace) -> Option<PathBuf> {
        self.0.place_on(shelf, place)
    }

    fn is_ready_at(&self, path: &Path) -> bool {
        self.0.is_ready_at(path)
    }

    fn standing(&self, shelf: &KeptShelf) -> KeptStanding {
        self.0.standing(shelf)
    }

    fn record(
        &self,
        draft: &Path,
        underway: &Underway<'_>,
        did: &mut dyn FnMut(f32),
    ) -> Result<(), Refusal> {
        let waker = underway.waker();
        let news: Wake = Arc::new(move || waker.wake());
        let recording = self.0.record(draft, news);
        wait_for(&recording, underway, did)?.map_err(|failure| refusal_of(&failure, draft))
    }

    fn stands_at(&self, path: &Path) -> Result<(), Refusal> {
        let taken = self.0.stands_at(path);
        taken.map_err(|error| not_written(path, &error))
    }
}

/// Ждёт, чем кончится. Внутренний ответ — конец записи, внешний отказ — велели остановиться.
fn wait_for(
    recording: &Recording,
    underway: &Underway<'_>,
    did: &mut dyn FnMut(f32),
) -> Result<Result<(), KeepFailure>, Refusal> {
    let attention = &underway.tools().attention;
    let mut told = 0.0;
    loop {
        // Показу нужна та же видеокарта: между двумя порциями ему уступают. Экспорт этому не помеха, и считают они рядом, как и всегда.
        let is_held = attention.eyes_wait();
        recording.hold(is_held);
        if underway.should_stop() {
            return Err(left());
        }
        if let Some(outcome) = recording.outcome() {
            return Ok(outcome);
        }
        if is_held && underway.wait_for_eyes() == Eyes::Free {
            continue;
        }
        let share = recording.share();
        if share > told {
            told = share;
            did(share);
        }
        // Новости приходят, пока расчёт жив, хотя бы доля и стояла: он снимает силуэты или досчитывает то, чего ждёт показ. А пока его держат, молчание — не зависание.
        if underway.wait_for_news_within(LOOKS_EVERY) || is_held {
            underway.step();
        }
    }
}

/// Физика на бумаге: вместо ленты в файл ложится отпечаток падения. Проверкам, которым нет дела до видеокарты, этого хватает.
#[cfg(test)]
pub mod fake {
    use super::*;
    use crate::{
        engine::{
            ports::{ForFile, Workshop},
            shelves::Shelves,
            solids::MontagePhysics,
        },
        model::{
            physics::{Physics, PhysicsRole},
            project::{ClipSpec, TrackKind},
            time::{TICKS_PER_SECOND, Time, TimeRange},
        },
        session::works::{proof, proof_kinds as kinds},
        test_support::{DirectEdits as _, TempDir},
    };
    use serde_json::Value;
    use std::{
        fs,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    /// Кто пишет. Копия — тот же самый.
    #[derive(Clone, Default)]
    pub struct Paper(Arc<Page>);

    #[derive(Default)]
    struct Page {
        /// Пока так, запись стоит на половине.
        is_slow: AtomicBool,
        /// Сколько раз дошли до половины.
        begun: AtomicUsize,
        /// Файлу верят только один раз: проверка входов пишет его снова и снова.
        is_forgetful: bool,
    }

    impl Paper {
        pub fn waits(&self, is_slow: bool) {
            self.0.is_slow.store(is_slow, Ordering::SeqCst);
        }

        pub fn begun(&self) -> usize {
            self.0.begun.load(Ordering::SeqCst)
        }

        pub fn recorder(&self) -> Recorder {
            let paper = self.clone();
            Arc::new(move |montage, _| {
                let physics = MontagePhysics::of(montage.document, montage.knowledge);
                Ok(Box::new(OnPaper {
                    physics: physics.ok_or_else(nothing_to_count)?,
                    paper: paper.clone(),
                }))
            })
        }
    }

    struct OnPaper {
        physics: MontagePhysics,
        paper: Paper,
    }

    impl OnPaper {
        fn text(&self) -> String {
            self.physics.print().to_string()
        }
    }

    impl Bodies for OnPaper {
        fn place_on(&self, shelf: &KeptShelf, place: KeepPlace) -> Option<PathBuf> {
            self.physics.place_on(shelf, place)
        }

        fn is_ready_at(&self, path: &Path) -> bool {
            let text = fs::read_to_string(path);
            !self.paper.0.is_forgetful && text.is_ok_and(|text| text == self.text())
        }

        /// Кому принадлежит чужой листок, по нему не узнать: устаревшим считают любой другой.
        fn standing(&self, shelf: &KeptShelf) -> KeptStanding {
            let own = self.place_on(shelf, KeepPlace::Project);
            let folder = shelf.beside_project.iter();
            let files = folder.flat_map(|folder| KeptShelf::files_in(folder));
            KeptStanding {
                outdated: files.filter(|file| Some(file) != own.as_ref()).collect(),
                ..KeptStanding::default()
            }
        }

        fn record(
            &self,
            draft: &Path,
            underway: &Underway<'_>,
            did: &mut dyn FnMut(f32),
        ) -> Result<(), Refusal> {
            did(0.5);
            self.paper.0.begun.fetch_add(1, Ordering::SeqCst);
            while self.paper.0.is_slow.load(Ordering::SeqCst) {
                if underway.should_stop() {
                    return Err(left());
                }
                underway.report(0.5);
                underway.wait_for_news_within(Duration::from_millis(1));
            }
            fs::write(draft, self.text()).map_err(|error| not_written(draft, &error))
        }

        fn stands_at(&self, _: &Path) -> Result<(), Refusal> {
            Ok(())
        }
    }

    /// Мастерская без видеокарты, но с местом для файлов.
    pub struct Folders {
        pub folder: TempDir,
        /// Записан ли проект: рядом с незаписанным класть некуда.
        is_saved: bool,
    }

    impl Folders {
        pub fn new() -> Self {
            Self {
                folder: TempDir::new("physics"),
                is_saved: true,
            }
        }

        pub fn of_unsaved() -> Self {
            Self {
                is_saved: false,
                ..Self::new()
            }
        }

        pub fn shelf(&self) -> KeptShelf {
            KeptShelf {
                beside_project: self
                    .is_saved
                    .then(|| self.folder.path().join("Film Physics")),
                cache: Some(self.folder.path().join("cache")),
            }
        }
    }

    impl Workshop for Folders {
        fn kit(&self) -> Result<Kit, Refusal> {
            crate::session::works::fake::NoCard::default().kit()
        }

        fn shelves(&self) -> Result<Shelves, Refusal> {
            Ok(Shelves {
                physics: self.shelf(),
                ..Shelves::within(self.folder.path())
            })
        }

        fn for_file(&self) -> Result<ForFile, Refusal> {
            Ok(ForFile {
                shelves: self.shelves()?,
                prepared: Default::default(),
                trials: crate::engine::format_trials::FormatTrials::within(
                    self.folder.path().to_owned(),
                    "test card",
                ),
            })
        }
    }

    /// Титр, который падает на другой титр.
    pub fn falling_film() -> Project {
        let mut film = Project::new(Default::default());
        let track = film.add_track(TrackKind::Text, "T1");
        let ground = film.add_track(TrackKind::Text, "T2");
        let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND * 3)).unwrap();
        let falls = ClipSpec::text("Буква", "o", range);
        let falls = falls.with_physics(Physics::new(PhysicsRole::Solid));
        film.add_clip(track, falls).unwrap();
        let stands = ClipSpec::text("Пол", "____", range);
        let stands = stands.with_physics(Physics::new(PhysicsRole::Obstacle));
        film.add_clip(ground, stands).unwrap();
        film
    }

    /// На чём проверять службы физики.
    pub fn trial(input: Value) -> proof::Trial {
        let lacks = [kinds::NOTES, &[kinds::ANSWERS]];
        let trial = proof::Stage::of(falling_film(), input, lacks);
        let proof::Trial::On(mut stage) = trial else {
            unreachable!("монтаж только что назван");
        };
        stage.tools.workshop = Arc::new(Folders::new());
        stage.tools.ahead.recorder = Paper(Arc::new(Page {
            is_forgetful: true,
            ..Page::default()
        }))
        .recorder();
        proof::Trial::On(stage)
    }
}
