//! «Prepare now», «Keep with project» и «Remove from project» от нажатия до файла и обратно в показ.
#![allow(clippy::unwrap_used)]
use crate::{
    app::{
        DocumentOrigin, EditorApp, editing_tests::Window, object_desk::tests::MODELS,
        picker::FilePicker, range_actions::FRAMES_ARE_OFF,
    },
    cache_making::CacheTask,
    editor::{EditorCommand, PhysicsEdit},
    engine::{
        mask_making::fake::MakingProgress,
        solids::{KeptShelf, SolidsWorks},
    },
    model::{
        ids::ClipId,
        physics::PhysicsKnob,
        project::{Project, TrackKind},
    },
    project_file::AtomicProjectWriter,
    session::services::{
        ahead::{
            physics::recorder::fake::{
                FLOOR_SECONDS, cuts_floor, falling_film, falling_on_a_cut_out,
            },
            prepare::PREPARE,
        },
        objects::masks::{FilmOf, FilmState},
    },
    state::kept_physics::KeptPhysicsFiles,
    test_support::TempDir,
    ui::file_menu::FileMenuChoice,
    workspace::FrameChoice,
};
use egui_kittest::kittest::Queryable as _;
use media_engine::{error::EngineError, test_support::gpu};
use model_store::Presence;
use property::KnobValue;
use protocol::VariantId;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Человек называет эти файлы по очереди.
struct Names(Mutex<Vec<PathBuf>>);

impl FilePicker for Names {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        None
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        self.0.lock().unwrap().pop()
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
}

/// Столько пола уже вырезано.
const CUTS: MakingProgress = MakingProgress::Working(0.846);

/// Окно с настоящей видеокартой, где буква падает на пол. Проекта на диске ещё нет.
struct Bench {
    window: Window,
    folder: TempDir,
}

impl Bench {
    fn new() -> Self {
        Self::with(TempDir::new("physics-desk"), falling_film(), |_| ())
    }

    /// `prepare` готовит окно раньше, чем в нём откроется `film`.
    fn with(folder: TempDir, film: Project, prepare: impl FnOnce(&mut EditorApp)) -> Self {
        let mut window = Window::new();
        let app = window.app();
        let solids = SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap();
        let neural = media_engine::Neural::start(gpu(), || {}).unwrap();
        app.card = Some((gpu(), neural));
        app.playback.count_physics_with(solids);
        prepare(app);
        app.replace_document(film, DocumentOrigin::New);
        let names = ["second.fcreator", "film.fcreator"].map(|name| folder.file(name));
        let picker = Names(Mutex::new(names.into()));
        let writer = Box::new(AtomicProjectWriter::new());
        app.attach_save_flow(writer, Box::new(picker));
        let mut own = Self { window, folder };
        let letter = own.letter();
        own.window.app().state.select_clip(letter);
        own.window.settle();
        own.presses("Calculation");
        own.looks_beside();
        own
    }

    /// Буква падает на пол, который ещё вырезают. Сетей для этого на компьютере пока нет.
    fn over_a_floor_being_cut(folder: TempDir) -> (Self, Project) {
        let (film, _) = falling_on_a_cut_out(&folder);
        let outlines = folder.file("cutouts");
        let bench = Self::with(folder, film.clone(), |app| {
            app.fake_masks.state().progress = Some(CUTS);
            app.playback.keep_cutouts_in(outlines);
        });
        (bench, film)
    }

    /// Сети скачали, и пол начали вырезать.
    fn gets_models(&mut self) {
        for model in MODELS {
            self.window.app().puts_model(model, Presence::Ready);
        }
        // Скачанная сеть кончает работу, и службы спрашивают заново. Здесь её просто положили.
        self.window.app().engine_ports.afresh().ask_again();
        self.window.wait_until("начатого вырезания", |window| {
            !window.app().fake_masks.state().cutting.is_empty()
        });
    }

    fn cuts_to_the_end(&mut self, film: &Project) {
        let app = self.window.app();
        let shelves = app.playback.shelves().clone();
        cuts_floor(film, &shelves, 0.0, FLOOR_SECONDS);
        app.fake_masks.state().progress = Some(MakingProgress::Ready);
    }

    /// Ждёт взгляда на файлы рядом с проектом. Он делается в своём потоке, а пока его не было, инспектор пишет «Checking» и не предлагает ни одной кнопки о
    /// файле — человек их тоже ждёт.
    fn looks_beside(&mut self) {
        // Кадр, который заметил перемену, мог ещё не переспросить о ней.
        self.window.settle();
        self.window.wait_until(
            "взгляда на файлы рядом с проектом",
            |window| window.app().state.kept_physics.files != KeptPhysicsFiles::Checking,
        );
    }

    fn letter(&self) -> ClipId {
        let clips = self.window.clips(TrackKind::Text);
        let mut clips = clips.iter().filter(|clip| clip.name() == "Буква");
        clips.next().unwrap().id()
    }

    fn floor(&self) -> ClipId {
        let clips = self.window.clips(TrackKind::Video);
        clips[0].id()
    }

    /// Другая упругость — другое падение.
    fn bounces(&mut self, bounce: f32) {
        let values = [(PhysicsKnob::Bounce.id(), KnobValue::Number(bounce))];
        let edit = PhysicsEdit::Values(values.into());
        let clip = self.letter();
        let bouncier = EditorCommand::EditPhysics { clip, edit };
        self.window.app().controller.apply(bouncier).unwrap();
    }

    /// Сохраняет проект под следующим именем.
    fn saves_as(&mut self) {
        let before = self.window.app().controller.home().path();
        self.window.app().apply_file_choice(FileMenuChoice::SaveAs);
        self.window.wait_until("записи проекта", |window| {
            window.app().controller.home().path() != before
        });
        // Папка рядом с проектом теперь другая: на неё смотрят заново.
        self.looks_beside();
    }

    /// Инспектор длинный, и кнопка бывает за краем: к ней сперва прокручивают.
    fn presses(&mut self, label: &str) {
        self.window.harness.get_by_label(label).scroll_to_me();
        self.window.settle();
        self.window.click(label);
    }

    fn says(&self, words: &str) -> bool {
        let line = self.window.harness.query_by_label_contains(words);
        line.is_some()
    }

    fn waits_for(&mut self, words: &str) {
        self.window.wait_until(words, |window| {
            let line = window.harness.query_by_label_contains(words);
            line.is_some()
        });
    }

    fn files_beside(&self, project: &str) -> Vec<PathBuf> {
        KeptShelf::files_in(&self.folder.path().join(format!("{project} Physics"))).unwrap()
    }

    /// Играет ли показ физику из файла, а не считает сам.
    fn is_taken_ready(&mut self) -> bool {
        let world = self.window.app().playback.shown_world();
        world.is_some_and(|world| world.is_from_file())
    }
}

/// Открыли другой проект: `physics.kept` не отвечает о падении прежнего, пока окно не показало новый монтаж. Остальные чтения служб проверены разом в
/// `session/works/tests/switching.rs`.
#[test]
fn the_fall_of_the_former_project_is_not_told() {
    let mut bench = Bench::new();
    bench.window.wait_until("взгляда на диск", |window| {
        let known = &window.app().engine_ports.ahead().physics;
        known.kept.standing().is_some()
    });
    let app = bench.window.app();
    app.replace_document(falling_film(), DocumentOrigin::New);
    // Ни одного кадра с тех пор: ответить о новом монтаже ещё некому.
    assert!(!app.engine_ports.ahead().physics.kept.is_asked());
}

/// Кнопку нажали — файл встал рядом с проектом, и показ берёт физику из него. Проект сохранили под другим именем — физика едет за ним. Убрали — файла нет, и считает снова этот
/// компьютер.
#[test]
fn keep_with_project_reaches_the_file_and_the_show_takes_it_ready() {
    let mut bench = Bench::new();
    assert!(bench.says("Physics is calculated by itself"));
    bench.saves_as();
    assert!(!bench.is_taken_ready());
    bench.presses("Keep with project");
    bench.waits_for("Kept with the project");
    assert_eq!(bench.files_beside("film").len(), 1);
    bench.window.wait_until("готового в показе", |window| {
        let world = window.app().playback.shown_world();
        world.is_some_and(|world| world.is_from_file())
    });

    bench.saves_as();
    bench.window.wait_until("переезда", |window| {
        let files = window.app().state.kept_physics.files;
        matches!(files, KeptPhysicsFiles::Kept(_))
    });
    assert_eq!(bench.files_beside("second"), {
        let old = bench.files_beside("film").into_iter();
        let folder = bench.folder.path().join("second Physics");
        old.map(|file| folder.join(file.file_name().unwrap()))
            .collect::<Vec<_>>()
    });

    bench.presses("Remove from project");
    bench.waits_for("Physics is calculated by itself");
    assert!(bench.files_beside("second").is_empty());
    assert_eq!(bench.files_beside("film").len(), 1, "прежний проект цел");
}

/// Пол, на который падают, ещё вырезают. Кнопку нажали — окно говорит, чего ждёт и сколько готово, а файла нет. Не вырезали — сказано, почему не сохранили. Вырезали до конца — файл на месте.
#[test]
fn keep_with_project_waits_for_the_object_being_cut_out() {
    let folder = TempDir::new("physics-desk-floor");
    let (mut bench, film) = Bench::over_a_floor_being_cut(folder);
    bench.saves_as();
    // Сетей на компьютере ещё нет: названо то, что человек может скачать.
    bench.presses("Keep with project");
    bench.waits_for("The network that cuts out objects is gone from this computer");
    bench.gets_models();
    bench.presses("Keep with project");
    bench.waits_for("Cutting out “Пол”… 84%");
    assert!(bench.files_beside("film").is_empty());

    let fails = MakingProgress::Failed(EngineError::NothingToTrack);
    bench.window.app().fake_masks.state().progress = Some(fails);
    bench.waits_for("The physics depends on the outline of “Пол”, and that did not work out");
    assert!(bench.files_beside("film").is_empty());

    bench.window.app().fake_masks.state().progress = Some(CUTS);
    // Человек просит вырезать ещё раз и, не дожидаясь, снова сохраняет.
    let (letter, clip) = (bench.letter(), bench.floor());
    let mask = film.clip(clip).unwrap().masks().masks()[0].id();
    let app = bench.window.app();
    app.state.select_clip(clip);
    app.cut_out(mask);
    app.state.select_clip(letter);
    bench.window.wait_until("новой попытки", |window| {
        let app = window.app();
        let of = FilmOf {
            variant: VariantId::MAIN,
            clip,
            mask: Some(mask),
        };
        let films = &app.playback.masks().cutouts;
        let state = films.state_of(app.controller.project_turn(), of);
        matches!(state, Some(FilmState::Working(_)))
    });
    bench.presses("Keep with project");
    bench.waits_for("Cutting out “Пол”… 84%");
    bench.cuts_to_the_end(&film);
    bench.waits_for("Kept with the project");
    assert_eq!(bench.files_beside("film").len(), 1);
}

/// Устаревшее рядом с проектом названо, а новое ложится рядом с прежним: на прежнее ещё ссылается записанный проект.
#[test]
fn an_outdated_file_is_named_and_the_new_one_lies_beside_it() {
    let mut bench = Bench::new();
    bench.saves_as();
    bench.presses("Keep with project");
    bench.waits_for("Kept with the project");
    let first = bench.files_beside("film");

    bench.bounces(0.9);
    bench.waits_for("out of date");
    bench.presses("Update the kept physics");
    bench.waits_for("Kept with the project");
    let both = bench.files_beside("film");
    assert_eq!(both.len(), 2);
    assert!(both.contains(&first[0]));
}

/// Букву перекрасили: об этом сказано, и файл для нового вида пишут, ничего не считая. А испорченное устаревшим не называют.
#[test]
fn a_new_look_and_a_damaged_file_are_told_apart() {
    let mut bench = Bench::new();
    bench.saves_as();
    bench.presses("Keep with project");
    bench.waits_for("Kept with the project");
    let clip = bench.letter();
    let app = bench.window.app();
    let document = app.controller.stored_document();
    let mut style = document.clip(clip).unwrap().style().clone();
    style.opacity = 50.0;
    let paler = EditorCommand::SetClipStyle { clip, style };
    app.controller.apply(paler).unwrap();
    bench.waits_for("kept for the former look");
    bench.presses("Update the kept physics");
    bench.waits_for("Kept with the project");
    assert_eq!(bench.files_beside("film").len(), 2);

    for file in bench.files_beside("film") {
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[40] ^= 0x55;
        std::fs::write(&file, bytes).unwrap();
    }
    let known = bench.window.app().engine_ports.ahead().physics.clone();
    known.kept.look_at_disk();
    bench.waits_for("is damaged");
    bench.presses("Update the kept physics");
    bench.waits_for("Kept with the project");
}

/// «Prepare now» рисует кадры всего места, где что-то падает. Физика при этом остаётся в видеопамяти помощника: ни рядом с проектом, ни в кеше её нет.
#[test]
fn prepare_now_renders_the_place_where_things_fall() {
    let mut bench = Bench::new();
    bench.saves_as();
    let app = bench.window.app();
    app.change_settings(|own| own.render_cache.frames = FrameChoice::Off);
    bench.window.settle();
    bench.presses("Prepare now");
    bench.waits_for(FRAMES_ARE_OFF);

    let app = bench.window.app();
    app.change_settings(|own| own.render_cache.frames = FrameChoice::ByHand);
    let fall = app.playback.shown_world().unwrap().reach().unwrap();
    assert!(fall.end > fall.start);
    bench.window.settle();
    bench.presses("Prepare now");
    bench.waits_for("Rendering the frames where things fall");
    let drawn = |window: &mut Window| -> Vec<i64> {
        let state = window.app().fake_cache_maker.state();
        let frames = state.started.iter().filter_map(|task| match task {
            CacheTask::Frames(task) => Some(task.part),
            _ => None,
        });
        frames.collect()
    };
    bench.window.app().fake_cache_maker.state().always = Some(Ok(()));
    let last = (fall.end.as_secs_f64() / 3.0).ceil() as i64;
    bench.window.wait_until("всех кусков падения", |window| {
        drawn(window).len() as i64 >= last
    });
    assert!(bench.files_beside("film").is_empty());
}

/// Пока физику одной ветки считали, её поправили, а человек уже смотрит другую. Просили о первой — первую и досчитывают.
#[test]
fn a_repeated_request_is_about_the_same_branch() {
    let mut bench = Bench::new();
    bench.saves_as();
    let other = bench.window.app().controller.make_variant("Try").unwrap();
    bench.presses("Keep with project");
    bench.bounces(0.9);
    assert!(bench.window.app().show_variant(other));
    bench.window.wait_until("файла", |window| {
        !window.app().engine_ports.ahead().physics.has_errands()
            && window.app().state.kept_physics.working.is_none()
    });
    assert_eq!(bench.files_beside("film").len(), 1);
    bench.waits_for("out of date");
    assert!(bench.window.app().show_variant(VariantId::MAIN));
    bench.waits_for("Kept with the project");
}

/// Кнопку нажали, и запись ждёт силуэта. Окно свернули, а букву поправила программа: та запись уже не о том. Кадров у окна нет, но файл всё равно ложится, и падение в нём — нынешнее.
#[test]
fn a_scene_changed_behind_a_minimized_window_is_kept_as_it_is_now() {
    let folder = TempDir::new("physics-desk-behind");
    let (mut bench, film) = Bench::over_a_floor_being_cut(folder);
    bench.saves_as();
    bench.gets_models();
    bench.presses("Keep with project");
    bench.waits_for("Cutting out “Пол”… 84%");
    bench.bounces(0.9);
    // Прежняя запись успевает узнать, что она не о том.
    std::thread::sleep(Duration::from_millis(300));
    bench.cuts_to_the_end(&film);
    let beside = bench.folder.path().join("film Physics");
    bench.window.wait_while_minimized("файла", |app| {
        // Подставной помощник кеша держит своё дело: к записи физики оно не относится.
        let works = app.controller.unfinished_works();
        let is_over = works.iter().all(|own| own.starts_with(PREPARE));
        is_over && !KeptShelf::files_in(&beside).unwrap().is_empty()
    });
    assert_eq!(bench.files_beside("film").len(), 1);
    bench.waits_for("Kept with the project");
}

/// Физика нужна и другой ветке: сперва об этом говорят, а удаляют, только когда человек сказал «всё равно».
#[test]
fn removing_what_another_branch_needs_is_asked_about() {
    let mut bench = Bench::new();
    bench.saves_as();
    bench.presses("Keep with project");
    bench.waits_for("Kept with the project");
    let other = bench.window.app().controller.make_variant("Try").unwrap();
    bench.presses("Remove from project");
    bench.waits_for("The variant “Try” uses the same kept physics");
    assert_eq!(bench.files_beside("film").len(), 1);
    // Спросили о главной ветке. На другой этого вопроса нет, и ответить на него нечем.
    assert!(bench.window.app().show_variant(other));
    bench.waits_for("Kept with the project");
    assert!(!bench.says("uses the same kept physics") && !bench.says("Remove anyway"));
    bench.window.app().forget_shared_physics();
    bench.waits_for("The variant “Main” uses the same kept physics");
    assert_eq!(bench.files_beside("film").len(), 1);
    assert!(bench.window.app().show_variant(VariantId::MAIN));
    bench.window.settle();
    assert!(!bench.says("Remove anyway"));
    bench.presses("Remove from project");
    bench.waits_for("The variant “Try” uses the same kept physics");
    bench.presses("Remove anyway");
    bench.waits_for("Physics is calculated by itself");
    assert!(bench.files_beside("film").is_empty());
    assert!(!bench.says("uses the same kept physics"));
}

/// Папку рядом с прежним файлом не прочесть: физика к новому не доехала. Об этом сказано, а когда прочлась — её привозит кнопка.
#[test]
fn what_stayed_behind_is_brought_by_a_button() {
    let mut bench = Bench::new();
    bench.saves_as();
    bench.presses("Keep with project");
    bench.waits_for("Kept with the project");
    // На новом месте папку не завести: под её именем лежит файл.
    let taken = bench.folder.path().join("second Physics");
    std::fs::write(&taken, "здесь лежит файл, а не папка").unwrap();
    bench.saves_as();
    bench.waits_for("stayed next to the former project file");
    // Не довезли — ждать прежнего места человек не обязан: закрепить можно и здесь.
    bench.window.harness.get_by_label("Keep with project");
    std::fs::remove_file(&taken).unwrap();
    bench.presses("Bring it here");
    bench.waits_for("Kept with the project");
    assert_eq!(bench.files_beside("second").len(), 1);
}
