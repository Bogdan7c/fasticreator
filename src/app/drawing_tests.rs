//! Графика из файла SVG глазами человека: ввоз, плитка, цвет, прорисовка и обновление.
use super::editing_tests::Window;
use crate::{
    library::LibraryTab,
    model::{
        ids::ClipId,
        motion::{Leaves, MotionKind, TextUnit},
        project::{Clip, SequenceId, Track},
        repaint::Shade,
    },
    test_support::TempDir,
};
use egui::{Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const ORANGE: Shade = Shade([0xff, 0x7a, 0x3d]);

struct Studio {
    window: Window,
    folder: TempDir,
}

impl Studio {
    fn new() -> Self {
        let mut window = Window::new();
        window.harness.set_size(Vec2::new(1700.0, 1300.0));
        window.app().config.background.drawing_check_interval = Duration::from_millis(5);
        window.app().start_drawings(Arc::new(|| {})).unwrap();
        window.app().state.library.select_tab(LibraryTab::Graphics);
        window.settle();
        Self {
            window,
            folder: TempDir::new("svg"),
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.file("summit.svg")
    }

    /// Горы, солнце и имя; солнце — цвета `sun`.
    fn write(&self, sun: &str, more: &str) {
        let file = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
                <path id="Mountains" fill="#ff7a3d" d="M0 90 L60 20 L120 90 Z"/>
                <circle id="Sun" cx="150" cy="30" r="15" fill="{sun}"/>
                <rect id="Name" x="10" y="94" width="150" height="4" fill="#ff7a3d"/>{more}</svg>"##
        );
        std::fs::write(self.file(), file).unwrap();
    }

    fn wait(&mut self, what: &str, is_done: impl Fn(&Window) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_done(&self.window) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(3));
            self.window.settle();
        }
    }

    fn import(&mut self) {
        let file = self.file();
        self.window.app().import_files(&[file]);
        self.wait("рисунок в библиотеке", |window| {
            window
                .harness
                .state()
                .document()
                .drawings()
                .next()
                .is_some()
        });
        self.window.settle();
    }

    /// Ставит графику щелчком по плитке.
    fn place(&mut self) -> ClipId {
        self.window.click("summit.svg");
        self.window.settle();
        self.window.harness.state().state.selection().clips()[0]
    }

    fn clip(&self, id: ClipId) -> &Clip {
        self.window.harness.state().document().clip(id).unwrap()
    }

    /// Имена деталей сверху вниз.
    fn parts(&self) -> Vec<String> {
        let document = self.window.harness.state().document();
        let (compound, _) = document.drawings().next().unwrap();
        let montage = document
            .montage(SequenceId::Compound(compound.id()))
            .unwrap();
        let clips = montage.tracks().iter().flat_map(Track::clips);
        clips.map(|clip| clip.name().to_owned()).collect()
    }

    fn notice(&self) -> String {
        let state = &self.window.harness.state().state;
        state.last_notice.clone().unwrap_or_default()
    }
}

/// Файл стал одной графикой, щелчок по плитке кладёт её на дорожку, а внутри — детали с именами.
#[test]
fn a_file_becomes_one_clip_with_named_parts() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    assert!(studio.notice().contains("summit.svg is in Graphics"));
    assert_eq!(studio.parts(), ["Name", "Sun", "Mountains"]);
    let clip = studio.place();
    assert_eq!(studio.clip(clip).name(), "summit.svg");
    for label in ["Open graphic", "Colors", "Update when the file changes"] {
        assert!(
            studio
                .window
                .harness
                .query_all_by_label(label)
                .next()
                .is_some(),
            "{label}"
        );
    }
    studio.window.click("Open graphic");
    let shown = studio.window.harness.state().document().open_sequence();
    assert!(matches!(shown, SequenceId::Compound(_)));
}

/// Ввоз — обычная правка: он отменяется одним шагом.
#[test]
fn an_import_is_undone() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    studio.window.press(egui::Modifiers::CTRL, egui::Key::Z);
    assert!(
        studio
            .window
            .harness
            .state()
            .document()
            .drawings()
            .next()
            .is_none()
    );
}

/// Плитка Draw рисует графику по частям; «Lines only» и «Together» — это два щелчка.
#[test]
fn draw_is_offered_and_its_choices_work() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    let clip = studio.place();
    studio.window.click("Add animation");
    studio.window.click("Animate: Draw");
    let movement = |studio: &Studio| {
        let motions = studio.clip(clip).motions();
        let MotionKind::Move { movement, .. } = motions.as_slice()[0].kind() else {
            panic!("это появление");
        };
        *movement
    };
    assert_eq!(movement(&studio).unit, TextUnit::Part);
    studio.window.click("Lines only");
    studio.window.click("Together");
    let changed = movement(&studio);
    assert_eq!(
        (changed.unit, changed.draw.leaves),
        (TextUnit::Whole, Leaves::Lines)
    );
}

/// Файл поправили в другой программе — графика стала такой же; выключили — перестала меняться.
#[test]
fn the_graphic_follows_its_file() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    let clip = studio.place();
    let blue = Shade([0, 0, 255]);
    let has_blue = move |window: &Window| {
        let document = window.harness.state().document();
        let compound = document.clip(clip).unwrap().compound().unwrap();
        document
            .palette(compound)
            .iter()
            .any(|one| one.shade == blue)
    };
    studio.write("#0000ff", r##"<rect id="Dot" width="5" height="5"/>"##);
    studio.wait("новый цвет солнца", has_blue);
    assert_eq!(studio.parts(), ["Dot", "Name", "Sun", "Mountains"]);
    assert!(
        studio.notice().contains("1 new part"),
        "{}",
        studio.notice()
    );
    let switch = (Role::CheckBox, "Update when the file changes");
    let switch = studio
        .window
        .harness
        .get_by_role_and_label(switch.0, switch.1);
    switch.click();
    studio.window.settle();
    studio.write("#00ff00", "");
    std::thread::sleep(Duration::from_millis(50));
    studio.window.settle();
    assert_eq!(studio.parts().len(), 4, "за файлом больше не следят");
}

/// Файл пропал: графика стоит как стояла, а инспектор говорит, что случилось.
#[test]
fn a_lost_file_is_told_and_harmless() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    studio.place();
    std::fs::remove_file(studio.file()).unwrap();
    studio.wait("жалоба на файл", |window| {
        !window.harness.state().state.drawing_problems.is_empty()
    });
    assert_eq!(studio.parts().len(), 3);
    let problem = studio
        .window
        .harness
        .query_all_by_label_contains("cannot be read: it was moved, renamed or deleted");
    assert!(problem.count() > 0);
}

/// Негодный файл назван, и в проекте от него ничего не остаётся.
#[test]
fn a_bad_file_is_refused_with_words() {
    let mut studio = Studio::new();
    std::fs::write(studio.file(), "not a drawing").unwrap();
    let file = studio.file();
    studio.window.app().import_files(&[file]);
    studio.wait("отказ", |window| {
        let notice = window.harness.state().state.last_notice.as_ref();
        notice.is_some_and(|text| text.contains("was not imported"))
    });
    assert!(
        studio
            .window
            .harness
            .state()
            .document()
            .drawings()
            .next()
            .is_none()
    );
}

/// Одинаковые цвета стоят одной ручкой, и сброс раздела возвращает прежние.
#[test]
fn the_main_color_stands_first_and_resets() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    let clip = studio.place();
    for label in ["Main", "Accent"] {
        assert!(
            studio
                .window
                .harness
                .query_all_by_label_contains(label)
                .count()
                > 0,
            "{label}"
        );
    }
    let paint = ORANGE.id().unwrap();
    let green = property::KnobValue::Color([0.0, 1.0, 0.0, 1.0]);
    let command = crate::editor::EditorCommand::RepaintClip {
        clip,
        colors: [(paint, green)].into(),
    };
    let action = crate::editor::EditorAction::Command(command);
    studio.window.app().apply_actions(vec![action]);
    studio.window.settle();
    assert!(!studio.clip(clip).repaint().unwrap().is_empty());
    studio
        .window
        .click("Return the colors the graphic was made with");
    assert!(studio.clip(clip).repaint().unwrap().is_empty());
}
