//! Графика из файла SVG глазами человека: ввоз, плитка, цвет, прорисовка и обновление.
use super::{editing_tests::Window, matte_tests::color_at_moment};
use crate::{
    editor::{DocumentOrigin, EditorAction, EditorCommand},
    engine,
    library::LibraryTab,
    model::{
        ids::ClipId,
        mask::MaskVector,
        motion::{Leaves, MotionKind, TextUnit},
        project::{Clip, ClipEdge, Project, SequenceId, Track},
        repaint::Shade,
        settings::{FrameSize, ProjectSettings, SettingsEdit},
        time::Time,
    },
    project_file::{decode, encode},
    test_support::TempDir,
};
use egui::{Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use std::{
    path::PathBuf,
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
        window
            .app()
            .change_settings(|own| own.files_checked_milliseconds = 20);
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

/// Рисунок попросил человек, и готовый он выбран. А выбрали что угодно, пока файл читался, — рисунок цели не отнимает.
#[test]
fn a_drawing_takes_delete_only_if_nothing_was_chosen_since() {
    for chooses in [false, true] {
        let mut studio = Studio::new();
        studio.write("#ffffff", "");
        let clip = studio.window.video(0);
        studio.window.app().state.select_clip(clip);
        let file = studio.file();
        studio.window.app().import_files(&[file]);
        if chooses {
            studio.window.app().state.select_clip(clip);
        }
        let drawings = |window: &Window| window.harness.state().document().drawings().count();
        studio.wait("рисунок в библиотеке", |window| {
            drawings(window) == 1
        });
        studio
            .window
            .press(egui::Modifiers::NONE, egui::Key::Delete);
        let is_there = studio.window.app().document().clip(clip).is_some();
        let left = (drawings(&studio.window), is_there);
        let expected = if chooses { (1, false) } else { (0, true) };
        assert_eq!(left, expected, "выбрали клип: {chooses}");
    }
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
            .palette(compound, None)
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

/// Рисунок тянут за край сколько угодно: после конца стоит его последний кадр. Разобранный на детали, он
/// выглядит так же, а другая копия длины не меняет.
#[test]
fn a_drawing_stays_as_long_as_needed() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    let clip = studio.place();
    let compound = studio.clip(clip).compound().unwrap();
    let document = &studio.window.app().controller.known();
    let area = engine::area_on_frame(document, &[clip], Time::ZERO, document.knowledge());
    let area = area.unwrap();
    // Низ гор: он левее и ниже середины рисунка.
    let mountain = MaskVector::new(
        area.center.x - area.size.x * 0.2,
        area.center.y + area.size.y * 0.3,
    );
    let start = studio.clip(clip).start();
    let seconds = |seconds: f64| Time::try_from_secs_f64(seconds).unwrap();
    let begins = start.as_secs_f64();
    let early = color_at_moment(&mut studio.window, mountain, begins + 1.0);
    assert!(early[0] > 200, "гора оранжевая: {early:?}");

    let at = start.checked_add(seconds(12.0)).unwrap();
    let edge = ClipEdge::End;
    let trim = EditorCommand::TrimClip { clip, edge, at };
    let app = studio.window.app();
    app.apply_actions(vec![EditorAction::Command(trim)]);
    studio.window.settle();
    assert_eq!(studio.clip(clip).end(), at);
    let late = begins + 11.0;
    assert_eq!(color_at_moment(&mut studio.window, mountain, late), early);
    let document = studio.window.app().document();
    let inside = document.compound(compound).unwrap().length();
    assert!(inside < seconds(12.0), "содержимое не тронуто: {inside:?}");
    let project = decode(&encode(document).unwrap()).unwrap();
    assert_eq!(project.clip(clip).unwrap().end(), at);

    studio.window.click("Break apart");
    studio.window.settle();
    assert!(studio.window.app().document().clip(clip).is_none());
    assert_eq!(color_at_moment(&mut studio.window, mountain, late), early);
}

/// Рамка охватывает и толщину линий: ровная черта иначе не имела бы высоты и выпала бы из рамки.
#[test]
fn thick_lines_fit_into_the_frame() {
    let mut studio = Studio::new();
    let shoe = r##"<path d="M20 98 h60" fill="none" stroke="#ffffff" stroke-width="20"/>"##;
    studio.write("#ffffff", shoe);
    studio.import();
    let clip = studio.place();
    let document = &studio.window.app().controller.known();
    let area = engine::area_on_frame(document, &[clip], Time::ZERO, document.knowledge()).unwrap();
    let pivot = document.clip(clip).unwrap().style().pivot;
    assert!(
        pivot.minus(area.center).length() < 0.5,
        "{pivot:?} {area:?}"
    );
    // Всё вместе: от 15 до 108 по высоте и от 0 до 165 по ширине.
    let shape = area.size.x / area.size.y;
    assert!((shape - 165.0 / 93.0).abs() < 0.02, "{shape}");
}

/// Файл ещё читали, когда открыли другой проект: в нём чужой графики не появляется.
#[test]
fn a_drawing_asked_for_in_the_former_project_never_lands_in_the_new_one() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    let document = studio.window.harness.state().document();
    let compound = document.drawings().next().unwrap().0.id();
    let late = ["asked.svg", "relinked.svg"].map(|name| studio.folder.file(name));
    for file in &late {
        std::fs::copy(studio.file(), file).unwrap();
    }
    let app = studio.window.app();
    app.import_files(&late[..1]);
    app.relink_drawing(compound, &late[1]);
    app.replace_document(
        Project::new(ProjectSettings::default()),
        DocumentOrigin::New,
    );
    // Файлы читают по порядку: пришёл этот — значит, прочитаны и прежние.
    let own = studio.file();
    studio.window.app().import_files(&[own]);
    let names = |window: &Window| -> Vec<String> {
        let document = window.harness.state().document();
        let drawings = document.drawings();
        drawings.map(|(own, _)| own.name().to_owned()).collect()
    };
    studio.wait("своя графика", |window| {
        names(window).iter().any(|name| name == "summit.svg")
    });
    assert_eq!(names(&studio.window), ["summit.svg"]);
}

/// Файл ещё читали, когда открыли другую ветку: рисунок меняется там, где об этом просили, а не у одноимённой графики рядом.
#[test]
fn a_drawing_asked_for_in_a_variant_lands_there() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    let files = ["relinked.svg", "asked.svg"].map(|name| studio.folder.file(name));
    for file in &files {
        std::fs::copy(studio.file(), file).unwrap();
    }
    let app = studio.window.app();
    let here = app.controller.seat();
    let other = app.controller.make_variant("Try").unwrap();
    let compound = app.document().drawings().next().unwrap().0.id();
    app.relink_drawing(compound, &files[0]);
    app.import_files(&files[1..]);
    assert!(app.show_variant(other));
    // Кадр этой ветки другой, а рисунок меряют по кадру своей.
    let edits = vec![SettingsEdit::FrameSize(FrameSize::new(400, 300).unwrap())];
    app.apply_command(EditorCommand::EditProjectSettings { edits });
    let paths = |document: &Project| -> Vec<String> {
        let drawings = document.drawings();
        let name = |file: &str| PathBuf::from(file).file_name().unwrap().to_owned();
        drawings
            .map(|(_, file)| name(&file.path).to_string_lossy().into_owned())
            .collect()
    };
    // Просьбы две, и кончиться они могут в любом порядке: ждут обеих.
    studio.wait("рисунков в своей ветке", |window| {
        let app = window.harness.state();
        let own = app.controller.read_from(here).unwrap();
        let is_relinked = paths(&own).iter().any(|name| name == "relinked.svg");
        is_relinked && own.drawings().count() == 2
    });
    let app = studio.window.app();
    assert_eq!(paths(app.document()), ["summit.svg"]);
    let own = app.controller.read_from(here).unwrap();
    assert_eq!(paths(&own), ["relinked.svg", "asked.svg"]);
    let scales = own.drawings().map(|(_, file)| file.scale_millionths);
    let scales: Vec<_> = scales.collect();
    assert_eq!(scales[0], scales[1], "меряли чужим кадром");
    let notice = app.state.last_notice.clone().unwrap_or_default();
    assert!(notice.contains("Main"), "не сказано, куда делось: {notice}");
}

/// Ветки, где о рисунке просили, больше нет: об этом сказано, а одноимённая графика рядом цела.
#[test]
fn a_drawing_asked_for_in_a_lost_variant_goes_nowhere() {
    let mut studio = Studio::new();
    studio.write("#ffffff", "");
    studio.import();
    let file = studio.folder.file("relinked.svg");
    std::fs::copy(studio.file(), &file).unwrap();
    let app = studio.window.app();
    let other = app.controller.make_variant("Try").unwrap();
    assert!(app.show_variant(other));
    let before = app.document().clone();
    let compound = before.drawings().next().unwrap().0.id();
    app.relink_drawing(compound, &file);
    assert!(app.show_variant(protocol::VariantId::MAIN));
    let wanted = app.controller.removal_of(other);
    app.controller.remove_variant(wanted).unwrap();
    app.state.last_notice = None;
    studio.wait("отказ", |window| {
        window.harness.state().state.last_notice.is_some()
    });
    let document = studio.window.app().document();
    let paths = |document: &Project| {
        let drawings = document.drawings();
        let paths = drawings.map(|(_, file)| file.path.clone());
        paths.collect::<Vec<_>>()
    };
    assert_eq!(paths(document), paths(&before));
}
