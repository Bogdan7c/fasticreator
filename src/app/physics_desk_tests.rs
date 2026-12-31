//! «Prepare now», «Keep with project» и «Remove from project» от нажатия до файла и обратно в показ.
#![allow(clippy::unwrap_used)]
use crate::{
    app::{DocumentOrigin, editing_tests::Window, picker::FilePicker},
    editor::{EditorCommand, PhysicsEdit},
    engine::solids::{KeptShelf, SolidsWorks},
    model::{ids::ClipId, physics::PhysicsKnob, project::TrackKind},
    project_file::AtomicProjectWriter,
    session::services::ahead::physics::recorder::fake::falling_film,
    test_support::TempDir,
    ui::file_menu::FileMenuChoice,
};
use egui_kittest::kittest::Queryable as _;
use media_engine::test_support::gpu;
use property::KnobValue;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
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

/// Окно с настоящей видеокартой, где буква падает на пол. Проекта на диске ещё нет.
struct Bench {
    window: Window,
    folder: TempDir,
}

impl Bench {
    fn new() -> Self {
        let folder = TempDir::new("physics-desk");
        let mut window = Window::new();
        let app = window.app();
        let solids = SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap();
        let neural = media_engine::Neural::start(gpu(), || {}).unwrap();
        app.card = Some((gpu(), neural));
        app.playback
            .count_physics_with(solids, folder.path().join("cache"));
        app.replace_document(falling_film(), DocumentOrigin::New);
        let names = ["second.fcreator", "film.fcreator"].map(|name| folder.file(name));
        let picker = Names(Mutex::new(names.into()));
        let writer = Box::new(AtomicProjectWriter::new());
        app.attach_save_flow(writer, Box::new(picker));
        let mut own = Self { window, folder };
        let letter = own.letter();
        own.window.app().state.select_clip(letter);
        own.window.settle();
        own.presses("Calculation");
        own
    }

    fn letter(&self) -> ClipId {
        let clips = self.window.clips(TrackKind::Text);
        let mut clips = clips.iter().filter(|clip| clip.name() == "Буква");
        clips.next().unwrap().id()
    }

    /// Сохраняет проект под следующим именем.
    fn saves_as(&mut self) {
        let before = self.window.app().controller.home().path();
        self.window.app().apply_file_choice(FileMenuChoice::SaveAs);
        self.window.wait_until("записи проекта", |window| {
            window.app().controller.home().path() != before
        });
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
        KeptShelf::files_in(&self.folder.path().join(format!("{project} Physics")))
    }

    /// Играет ли показ физику из файла, а не считает сам.
    fn is_taken_ready(&mut self) -> bool {
        let world = self.window.app().playback.shown_world();
        world.is_some_and(|world| world.is_from_file())
    }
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
        window.app().state.kept_physics.kept.is_some()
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

/// Готовое в кеше годится, пока физику не поправили. Устаревшее рядом с проектом названо, а обновлённое его заменяет.
#[test]
fn an_outdated_file_is_named_and_updated() {
    let mut bench = Bench::new();
    bench.saves_as();
    bench.presses("Prepare now");
    bench.waits_for("Ready in export quality on this computer");
    assert!(
        bench.files_beside("film").is_empty(),
        "проекта это не касается"
    );
    bench.presses("Keep with project");
    bench.waits_for("Kept with the project");
    let first = bench.files_beside("film");

    let values = [(PhysicsKnob::Bounce.id(), KnobValue::Number(0.9))];
    let edit = PhysicsEdit::Values(values.into());
    let clip = bench.letter();
    let bouncier = EditorCommand::EditPhysics { clip, edit };
    bench.window.app().controller.apply(bouncier).unwrap();
    bench.waits_for("out of date");
    bench.presses("Update the kept physics");
    bench.waits_for("Kept with the project");
    let second = bench.files_beside("film");
    assert_eq!(second.len(), 1);
    assert_ne!(second, first);
}
