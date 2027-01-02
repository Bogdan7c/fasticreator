//! Кто считает физику и пишет её в файл.
use super::{nothing_to_count, refusal_of};
use crate::{
    engine::{
        ports::{Kit, input},
        solids::{
            CountedOn, DocumentPrint, FinalBodies, KeepFailure, KeptFile, KeptShelf, Recording,
        },
        whole_montage::{AssemblyError, ForFile, bodies_for_file},
    },
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        drafts::not_written,
        underway::{Eyes, Underway, left},
    },
};
use kernel::reasons;
use media_engine::{error::EngineError, playback::Wake, stacks::Absent};
use protocol::{Refusal, RefusalCode};
use std::{
    collections::BTreeSet,
    io,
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
    /// Отпечаток его падения по одному документу.
    pub print: DocumentPrint,
}

/// Находит и собирает тела монтажа. Досчитывает их [`Bodies::record`].
pub type Recorder =
    Arc<dyn Fn(Montage<'_>, &Underway<'_>) -> Result<Assembled, Refusal> + Send + Sync>;

/// Что собралось.
pub enum Assembled {
    /// Всё, от чего зависит расчёт.
    Whole(Box<dyn Bodies>),
    /// Не хватает вот этого, и писать нечего: расчёт вышел бы другим.
    NotYet(BTreeSet<Absent>),
}

/// Собранные тела монтажа, какими их увидит экспорт.
pub trait Bodies {
    /// Куда на этой полке ложится их файл. `None` — такого места у полки нет.
    fn place_on(&self, shelf: &KeptShelf) -> Option<PathBuf>;

    /// Лежащий там файл с этим самым падением. Цел ли он, ещё не проверено. Отказ — диск не ответил, и есть ли он там, неизвестно.
    fn kept_on(&self, shelf: &KeptShelf) -> io::Result<Option<KeptFile>>;

    /// Досчитывает и пишет в черновик. `did` — какая доля готова.
    fn record(
        &self,
        draft: &Path,
        underway: &Underway<'_>,
        did: &mut dyn FnMut(f32),
    ) -> Result<(), Refusal>;

    /// Лежит ли на полке испорченный файл с этим самым падением и где его считали.
    fn damage_on(&self, shelf: &KeptShelf) -> Option<CountedOn>;

    /// Переписывает в черновик готовый файл: падение то же, а предметы с тех пор выглядят иначе. `did` — какая доля готова.
    fn rewrite(
        &self,
        kept: &KeptFile,
        draft: &Path,
        underway: &Underway<'_>,
        did: &mut dyn FnMut(f32),
    ) -> Result<(), Refusal>;

    /// Черновик встал на место.
    fn stands_at(&self, path: &Path, shelf: &KeptShelf) -> Result<(), Refusal>;
}

/// Тот же расчёт, что и у показа: второй занял бы ещё столько же видеопамяти и считал бы то же самое.
pub fn by_the_works() -> Recorder {
    Arc::new(|montage, underway| {
        let kit = underway.kit()?;
        let bodies = match counted(montage, &kit, underway)? {
            ForFile::Nobody => return Err(nothing_to_count()),
            ForFile::NotYet(absent) => return Ok(Assembled::NotYet(absent)),
            ForFile::Whole(bodies) => bodies,
        };
        // Имени файла без собранных тел не узнать: силуэты картинок видны только расчёту.
        let assembling = bodies.assemble(wakes(underway));
        let assembled = wait_for(&assembling, underway, &mut |_| ())?;
        assembled.map_err(|failure| refusal_of(&failure, Path::new("тела")))?;
        Ok(Assembled::Whole(Box::new(ByTheWorks(bodies))))
    })
}

fn counted(montage: Montage<'_>, kit: &Kit, underway: &Underway<'_>) -> Result<ForFile, Refusal> {
    let bodies = bodies_for_file(
        (&kit.gpu, kit.shelves.clone()),
        &kit.physics()?,
        (montage.document.clone(), montage.knowledge),
        montage.print,
        underway.stop_flag().as_atomic(),
    );
    bodies.map_err(|error| match error {
        AssemblyError::Unheard(EngineError::Cancelled) => left(),
        AssemblyError::Unheard(error) => input::engine_failed(&error),
        AssemblyError::Unreadable(_) => {
            eprintln!("Физика не записана: {error}");
            Refusal::new(RefusalCode::Failed)
                .because(reasons::ENGINE_FAILED)
                .with("why", "unreadable_project")
        }
    })
}

struct ByTheWorks(FinalBodies);

fn wakes(underway: &Underway<'_>) -> Wake {
    let waker = underway.waker();
    Arc::new(move || waker.wake())
}

impl Bodies for ByTheWorks {
    fn place_on(&self, shelf: &KeptShelf) -> Option<PathBuf> {
        self.0.place_on(shelf)
    }

    fn kept_on(&self, shelf: &KeptShelf) -> io::Result<Option<KeptFile>> {
        self.0.kept_on(shelf)
    }

    fn record(
        &self,
        draft: &Path,
        underway: &Underway<'_>,
        did: &mut dyn FnMut(f32),
    ) -> Result<(), Refusal> {
        let recording = self.0.record(draft, wakes(underway));
        wait_for(&recording, underway, did)?.map_err(|failure| refusal_of(&failure, draft))
    }

    fn damage_on(&self, shelf: &KeptShelf) -> Option<CountedOn> {
        self.0.damage_on(shelf)
    }

    fn rewrite(
        &self,
        kept: &KeptFile,
        draft: &Path,
        underway: &Underway<'_>,
        did: &mut dyn FnMut(f32),
    ) -> Result<(), Refusal> {
        let written = self.0.rewrite(kept, draft, &|| underway.should_stop(), did);
        match written {
            Ok(true) => Ok(()),
            Ok(false) => Err(left()),
            Err(error) => Err(not_written(draft, &error)),
        }
    }

    fn stands_at(&self, path: &Path, shelf: &KeptShelf) -> Result<(), Refusal> {
        let taken = self.0.stands_at(path, shelf);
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
            mask_making::masks_shown,
            ports::Workshop,
            shelves::Shelves,
            solids::{PaperPhysics, folder_beside},
        },
        model::{
            ids::ClipId,
            keyframe::{KeyframeParameter, StyleParameter},
            mask::{ClueSide, MaskObject, MaskOwner, MaskTemplate, ObjectClue, ObjectEdge},
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            physics::{Physics, PhysicsKnob, PhysicsRole},
            project::{ClipSpec, FrameEdit, MaskEdit, Place as PlaceInProject, Speed, TrackKind},
            settings::{FrameAspectPreset, FrameSize},
            time::{TICKS_PER_SECOND, Time, TimeRange},
        },
        session::{
            services::ahead::physics::place::{Documents, Evidence, Hold, Homestead, NoDocuments},
            works::{
                DraftBook,
                proof::{self, midst::Files},
                proof_kinds as kinds,
            },
        },
        test_support::{DirectEdits as _, TempDir},
    };
    use document::editor::{EditorCommand, PhysicsEdit, Rehearsal};
    use kernel::ProjectTurn;
    use media_engine::{cutouts::put_film, test_support::range};
    use protocol::VariantId;
    use serde_json::Value;
    use std::{
        collections::HashMap,
        sync::{
            Mutex,
            atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        },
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
        /// Чего телам не хватает.
        absent: Mutex<BTreeSet<Absent>>,
        /// Какими вышли силуэты.
        outlines: AtomicU64,
        /// Проверка входов просит одно и то же снова и снова. Написанное забирают с места, чтобы писали заново, и помнят: под одним именем падение одно. `None` — файлы остаются лежать.
        taken: Option<Mutex<HashMap<PathBuf, Vec<u8>>>>,
    }

    impl Paper {
        pub fn waits(&self, is_slow: bool) {
            self.0.is_slow.store(is_slow, Ordering::SeqCst);
        }

        /// Дальше телам не хватает этого.
        pub fn lacks(&self, absent: impl IntoIterator<Item = Absent>) {
            *self.0.absent.lock().unwrap() = absent.into_iter().collect();
        }

        /// Предметы вырезали заново и чуть иначе: документ об этом молчит.
        pub fn cuts_anew(&self) {
            self.0.outlines.fetch_add(1, Ordering::SeqCst);
        }

        pub fn begun(&self) -> usize {
            self.0.begun.load(Ordering::SeqCst)
        }

        pub fn recorder(&self) -> Recorder {
            let paper = self.clone();
            Arc::new(move |montage, _| {
                let physics = PaperPhysics::of(montage.document, montage.knowledge);
                let physics = physics.map(|own| own.named(montage.print));
                let physics = physics.ok_or_else(nothing_to_count)?;
                let physics = physics.outlined(paper.0.outlines.load(Ordering::SeqCst));
                let absent = paper.0.absent.lock().unwrap().clone();
                if !absent.is_empty() {
                    return Ok(Assembled::NotYet(absent));
                }
                Ok(Assembled::Whole(Box::new(OnPaper {
                    physics,
                    paper: paper.clone(),
                })))
            })
        }
    }

    struct OnPaper {
        physics: PaperPhysics,
        paper: Paper,
    }

    impl Bodies for OnPaper {
        fn place_on(&self, shelf: &KeptShelf) -> Option<PathBuf> {
            self.physics.place_on(shelf)
        }

        fn kept_on(&self, shelf: &KeptShelf) -> io::Result<Option<KeptFile>> {
            self.physics.kept_on(shelf)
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
            let written = self.physics.write(draft);
            written.map_err(|error| not_written(draft, &error))
        }

        fn damage_on(&self, shelf: &KeptShelf) -> Option<CountedOn> {
            self.physics.damage_on(shelf)
        }

        /// На бумаге падение пишется само собой, и от переписанного его не отличить. Считать при этом ничего не пришлось.
        fn rewrite(
            &self,
            _: &KeptFile,
            draft: &Path,
            _: &Underway<'_>,
            did: &mut dyn FnMut(f32),
        ) -> Result<(), Refusal> {
            let written = self.physics.write(draft);
            did(1.0);
            written.map_err(|error| not_written(draft, &error))
        }

        fn stands_at(&self, path: &Path, _: &KeptShelf) -> Result<(), Refusal> {
            if let Some(taken) = &self.paper.0.taken {
                let written =
                    PaperPhysics::take(path).map_err(|error| not_written(path, &error))?;
                let mut taken = taken.lock().unwrap();
                let known = taken.entry(path.to_owned());
                let known = known.or_insert_with(|| written.clone());
                assert!(*known == written, "под одним именем два разных падения");
            }
            Ok(())
        }
    }

    /// Мастерская без видеокарты, но с местом для файлов.
    pub struct Folders {
        pub folder: TempDir,
        shelf: KeptShelf,
    }

    impl Folders {
        pub fn new() -> Self {
            Self {
                folder: TempDir::new("physics"),
                shelf: KeptShelf::default(),
            }
        }

        /// Папка рядом с этим файлом проекта.
        pub fn beside(&self, file: &str) -> PathBuf {
            folder_beside(&self.folder.path().join(file))
        }
    }

    impl Workshop for Folders {
        fn kit(&self) -> Result<Kit, Refusal> {
            crate::session::works::fake::NoCard::default().kit()
        }

        fn shelves(&self) -> Result<Shelves, Refusal> {
            Ok(Shelves {
                physics: self.shelf.clone(),
                ..Shelves::within(self.folder.path())
            })
        }
    }

    /// Проект, который никуда не переезжает. Настоящее место проверяют вместе с настоящими файлами проекта.
    pub struct Settled {
        /// `None` — его ещё не записывали.
        pub folder: Option<PathBuf>,
        pub film: Project,
    }

    impl Homestead for Settled {
        fn folder(&self) -> Option<PathBuf> {
            self.folder.clone()
        }

        fn hold(&self) -> Result<Hold, Refusal> {
            let folder = self.folder.clone().ok_or_else(|| {
                Refusal::new(RefusalCode::Unavailable).because(reasons::PROJECT_NOT_NAMED)
            })?;
            Ok(Hold::new(folder, ProjectTurn::FIRST, true, ()))
        }

        fn documents(&self, _: &Hold) -> Result<Documents, NoDocuments> {
            Ok(Documents {
                variants: vec![(VariantId::MAIN, self.film.clone())],
                past: Vec::new(),
                neighbours: Vec::new(),
                evidence: Evidence::of(&()),
            })
        }

        fn is_as_seen(&self, _: &Hold, _: Evidence) -> bool {
            true
        }

        fn has_arrived(&self, _: &Path) {}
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

    /// Сколько длится монтаж, где пол вырезан.
    pub const FLOOR_SECONDS: f64 = 3.0;

    fn whole_floor() -> TimeRange {
        TimeRange::new(Time::ZERO, Time::try_from_secs_f64(FLOOR_SECONDS).unwrap()).unwrap()
    }

    /// Буква падает на пол, вырезанный из ролика. Кадров ролика никто не читает: форму пола даёт маска.
    pub fn falling_on_a_cut_out(folder: &TempDir) -> (Project, ClipId) {
        let mut film = Project::new(Default::default());
        let letters = film.add_track(TrackKind::Text, "T1");
        let letter = ClipSpec::text("Буква", "o", whole_floor());
        let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
        film.add_clip(letters, letter).unwrap();
        let file = folder.file("floor.mp4");
        std::fs::write(&file, "видео").unwrap();
        let streams = MediaStreams::only(MediaKind::Video);
        let length = Time::from_ticks(TICKS_PER_SECOND * 20);
        let spec = MediaSourceSpec::new("floor.mp4", streams, length)
            .with_video_frame_size(FrameSize::new(1920, 1080).unwrap())
            .with_path(file.to_str().unwrap());
        let media = film.add_source(spec).unwrap();
        let videos = film.add_track(TrackKind::Video, "V1");
        let floor = ClipSpec::media("Пол", media, whole_floor(), Time::ZERO, Speed::NORMAL);
        let floor = floor.with_physics(Physics::new(PhysicsRole::Obstacle));
        let floor = film.add_clip(videos, floor).unwrap();
        let object = MaskObject {
            shown_at: Time::ZERO,
            frame: Some([0.0, 0.75, 1.0, 1.0]),
            clues: vec![ObjectClue {
                at: [0.5, 0.9],
                side: ClueSide::Object,
            }],
            reading: None,
            edge: ObjectEdge::Soft,
            fixes: Vec::new(),
        };
        let cut_out = MaskEdit::Add {
            owner: MaskOwner::Clip,
            template: MaskTemplate::cut_out(object),
        };
        film.edit_clip_mask(floor, cut_out).unwrap();
        (film, floor)
    }

    /// Кладёт на полку маску пола на этом куске ролика: пол — нижняя четверть кадра. Называют её так же, как назвал бы расчёт.
    pub fn cuts_floor(film: &Project, shelves: &Shelves, from: f64, until: f64) {
        let known = Knowledge::default();
        let shown = masks_shown(film, &known, &Default::default(), &shelves.recipe);
        let all = shown.unwrap().cutouts;
        assert!(!all.is_empty());
        for shown in all {
            let takes = shown
                .takes
                .each(|cutout| cutout.shelf = shelves.cutouts.clone());
            put_film(&takes, range(from, until), |_, y| y > 0.75).unwrap();
        }
    }

    /// То же падение, но упругость поправлена, сосед назван, у прозрачности есть ключ, а у проекта — второй формат кадра.
    fn dressed_fall() -> Project {
        let film = falling_film();
        let [falls, stands] = [0, 1].map(|track: usize| film.tracks()[track].clips()[0].id());
        let physics = |edit| EditorCommand::EditPhysics { clip: falls, edit };
        let bouncy = [(PhysicsKnob::Bounce.id(), 80.0.into())];
        let commands = [
            physics(PhysicsEdit::Values(bouncy.into())),
            physics(PhysicsEdit::ToggleName(stands)),
            EditorCommand::SetClipKeyframe {
                clip: falls,
                parameter: KeyframeParameter::Style(StyleParameter::Opacity),
                at: Time::from_ticks(TICKS_PER_SECOND),
                value: 50.0.into(),
            },
            EditorCommand::Frames(FrameEdit::Add {
                size: FrameAspectPreset::Portrait.frame_size(),
                name: "Portrait".to_owned(),
            }),
        ];
        let known = Knowledge::default();
        let built = Rehearsal::of(&film, PlaceInProject::MAIN, commands, &known);
        assert_eq!(built.refused(), [], "монтаж не собрался");
        built.into_document()
    }

    /// Чего в этом монтаже нет. Забыть о таком служба не может: и вход работы, и имя файла — отпечаток одного и того же собранного падения, а каждый участник лежит в нём целиком.
    const NOT_WORN: &[&str] = &[
        "formats/zone",
        "luts",
        "objects",
        "safe_zone",
        "settings/material_frame",
        "settings/motion_blur",
        "settings/preview_quality",
        "sources",
        "tracks/balance",
        "tracks/clips/animation/link",
        "tracks/clips/animation/repeat",
        "tracks/clips/follow",
        "tracks/clips/formats",
        "tracks/clips/masks",
        "tracks/clips/matte",
        "tracks/clips/motions",
        "tracks/clips/outside",
        "tracks/clips/path",
        "tracks/clips/path_link",
        "tracks/clips/path_repeat",
        "tracks/clips/physics/animation",
        "tracks/clips/physics/grips",
        "tracks/clips/pins",
        "tracks/clips/repaint",
        "tracks/clips/silhouette",
        "tracks/clips/speed_rendering",
        "tracks/clips/steadiness",
        "tracks/clips/style/blend_mode",
        "tracks/clips/style/detail",
        "tracks/clips/style/pivot",
        "tracks/clips/text_presentation/animation",
        "tracks/clips/text_presentation/design",
        "tracks/clips/text_presentation/parts",
        "tracks/clips/text_presentation/words",
        "tracks/clips/voice_cleaning",
        "tracks/clips/voice_evenness",
        "tracks/ducking_db",
        "tracks/role",
        "tracks/solo",
        "tracks/volume_db",
    ];

    /// На чём проверять службы физики.
    pub fn trial(input: Value) -> proof::Trial {
        let lacks = [
            kinds::NOTES,
            kinds::SPEECH,
            kinds::BESIDE_THE_FILM,
            kinds::DRESSED_CLIPS,
            NOT_WORN,
            &[kinds::ANSWERS],
        ];
        let trial = proof::Stage::of(dressed_fall(), input, lacks);
        let proof::Trial::On(mut stage) = trial else {
            unreachable!("монтаж только что назван");
        };
        let folders = Folders::new();
        stage.tools.ahead.place = Arc::new(Settled {
            folder: Some(folders.beside("film.fcreator")),
            film: dressed_fall(),
        });
        let home = folders.folder.path().to_owned();
        stage.tools.drafts = DraftBook::at(home.join("drafts"));
        stage.tools.workshop = Arc::new(folders);
        stage.tools.ahead.recorder = Paper(Arc::new(Page {
            taken: Some(Mutex::default()),
            ..Page::default()
        }))
        .recorder();
        proof::Trial::On(stage)
            .reading(Files::None("физику считают по самому монтажу"))
            .watching(home)
    }
}
