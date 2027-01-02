//! Мир вокруг окна: вместо системного диалога отвечает подставной, а папки никто не открывает. Иначе проверка, которая нажимает на всё подряд, рассыпала
//! бы по экрану человека диалоги и проводники.
use crate::{
    app::{
        editing_tests::Window,
        picker::{DrawingChoice, FilePicker},
    },
    desktop::FolderAnswer,
    shelves::ShelvesHome,
    test_support::TempDir,
};
use crate::{
    model::project::Project,
    project_file::{AtomicProjectWriter, save_document},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

const SUN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><circle cx="20" cy="20" r="9" fill="#ff7a3d"/></svg>"##;
const CITIES: &str = "City;People\nKyiv;2 950 000\n";
/// Самая маленькая таблица цвета: она ничего не меняет.
const SAME_COLORS: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

/// Человек, который на каждый вопрос о файле сразу показывает подходящий.
struct Obliging {
    files: Arc<TempDir>,
    /// Куда пишет само это окно: общий файл держало бы соседнее, и записать в него было бы честно нельзя.
    own: TempDir,
}

impl Obliging {
    fn file(&self, name: &str) -> Option<PathBuf> {
        Some(self.files.file(name))
    }

    fn own_file(&self, name: &str) -> Option<PathBuf> {
        Some(self.own.file(name))
    }
}

impl FilePicker for Obliging {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        self.file("saved.fcreator")
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        self.own_file("film.fcreator")
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        vec![self.files.file("sun.svg"), self.files.file("cities.csv")]
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        self.file("same.cube")
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
        self.own_file("film.mp4")
    }
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        self.own_file("film.srt")
    }
    fn pick_report_to_save(&self, _: &Path) -> Option<PathBuf> {
        self.own_file("report")
    }
    fn pick_drawings(&self, _: DrawingChoice) -> Vec<PathBuf> {
        vec![self.files.file("sun.svg")]
    }
    fn pick_table_file(&self) -> Option<PathBuf> {
        self.file("cities.csv")
    }
    fn pick_folder(&self) -> Option<PathBuf> {
        Some(self.files.file(""))
    }
}

/// Личные полки ещё ни в одном окне не виданные: нажатия их меняют.
pub(super) fn empty_shelves(files: &TempDir) -> ShelvesHome {
    static TAKEN: AtomicUsize = AtomicUsize::new(0);
    let number = TAKEN.fetch_add(1, Ordering::Relaxed);
    ShelvesHome::in_folder(&files.file(&format!("shelves {number}")))
}

/// Файлы, которые показывает человек. Одни на все окна.
pub(super) fn files() -> Arc<TempDir> {
    let files = TempDir::new("controls-files");
    for (name, content) in [
        ("sun.svg", SUN),
        ("cities.csv", CITIES),
        ("same.cube", SAME_COLORS),
    ] {
        std::fs::write(files.file(name), content).unwrap();
    }
    let empty = Project::new(Default::default());
    save_document(&empty, &files.file("saved.fcreator"), &AtomicProjectWriter).unwrap();
    Arc::new(files)
}

/// Отвечает окну за весь остальной компьютер.
pub(super) fn stand_in(window: &mut Window, files: &Arc<TempDir>) {
    let files = Arc::clone(files);
    let app = window.app();
    let own = TempDir::new("controls-own");
    app.save.use_picker(Box::new(Obliging { files, own }));
    app.folder_opener = |_, on_answer| {
        on_answer(FolderAnswer::Shown);
        Ok(())
    };
}
