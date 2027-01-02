//! Шаблон глазами человека: сохранить графику, поставить её в другой проект, обновить.
use super::super::editing_tests::Window;
use crate::{
    app::EditorApp,
    editor::{CompoundEdit, EditorCommand},
    library::{CreativeEntry, LibraryTab},
    model::{
        chart::ChartKind,
        ids::ClipId,
        mask::MaskVector,
        outside::{OutsideValue, OutsideWhat},
        project::{ClipSpec, GapPolicy, LinkPolicy, OutsideEdit, SequenceId},
        ruler,
        settings::{FrameSize, SettingsEdit},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
    shelves::ShelvesHome,
    state::aim::{Aim, Cargo, Hand},
    template_shelf::TemplateKey,
    test_support::TempDir,
};
use egui::{Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use std::{
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

struct Studio {
    window: Window,
    folder: TempDir,
}

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

impl Studio {
    fn new(name: &str) -> Self {
        let folder = TempDir::new(name);
        let mut studio = Self {
            window: Self::window(&folder),
            folder,
        };
        studio.window.settle();
        studio
    }

    fn window(folder: &TempDir) -> Window {
        let mut window = Window::with_shelves(ShelvesHome::in_folder(folder.path()));
        window.harness.set_size(Vec2::new(1700.0, 1000.0));
        window.app().state.library.tab = LibraryTab::Graphics;
        window
    }

    /// Другой проект на том же компьютере: полка у них общая.
    fn open_other_project(&mut self) {
        self.window = Self::window(&self.folder);
        self.window.settle();
        self.wait("полка прочитана", |app| {
            !app.state.library.templates.all.is_empty()
        });
    }

    fn app(&mut self) -> &mut EditorApp {
        self.window.app()
    }

    fn wait(&mut self, what: &str, is_done: impl Fn(&EditorApp) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_done(self.window.harness.state()) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(3));
            self.window.settle();
        }
        self.window.settle();
    }

    /// Плашка из титра и звезды, выделенная на таймлайне.
    fn make_plate(&mut self) -> ClipId {
        let span = TimeRange::new(Time::ZERO, seconds(3.0)).unwrap();
        for spec in [
            ClipSpec::text("Name", "Anna", span),
            ClipSpec::shape(Shape::new(ShapeKind::Star), span),
        ] {
            self.app()
                .apply_command(EditorCommand::ConnectClip { spec });
        }
        let clips = self.app().document().tracks().iter();
        let made = clips.flat_map(|track| track.clips()).filter(|clip| {
            clip.start() == Time::ZERO && (clip.shape().is_some() || clip.name() == "Name")
        });
        let made: Vec<ClipId> = made.map(|clip| clip.id()).collect();
        let fold = CompoundEdit::Fold {
            clips: made,
            links: LinkPolicy::PreserveLinks,
            center: None,
        };
        self.app().apply_command(EditorCommand::Compound(fold));
        self.window.settle();
        self.selected()
    }

    fn selected(&mut self) -> ClipId {
        let app = self.app();
        app.document()
            .sole_subject(app.state.selection().clips())
            .expect("выделен один клип")
            .id()
    }

    fn save(&mut self) {
        let before = self.app().state.library.templates.all.len();
        self.window.click_control("Save as template");
        self.wait("шаблон сохранён", |app| {
            app.state.library.templates.all.len() == before + 1
        });
        self.wait("графика помнит шаблон", |app| {
            let mut compounds = app.document().compounds().iter();
            compounds.any(|entry| entry.template().is_some())
        });
    }

    fn key(&mut self) -> TemplateKey {
        self.app().state.library.templates.all[0].key
    }

    fn place(&mut self, at: f64) -> ClipId {
        let key = self.key();
        self.app()
            .create_text(CreativeEntry::Template(key), seconds(at));
        self.window.settle();
        self.selected()
    }

    fn write(&mut self, clip: ClipId, words: &str) {
        let document = self.app().document();
        let compound = document.clip(clip).unwrap().compound().unwrap();
        let mut list = document.compound(compound).unwrap().outside().iter();
        let knob = list.find(|knob| {
            let mut sockets = knob.sockets.iter();
            sockets.any(|socket| socket.what == OutsideWhat::Words)
        });
        let value = (knob.unwrap().id, OutsideValue::Words(words.to_owned()));
        let edit = OutsideEdit::Put(vec![value]);
        let command = EditorCommand::EditOutside { clip, edit };
        self.app().apply_command(command);
        self.window.settle();
    }

    fn words(&mut self, clip: ClipId) -> Vec<OutsideValue> {
        let clip = self.app().document().clip(clip).unwrap();
        let changes = clip.outside().unwrap().changes_at(Time::ZERO);
        changes.into_iter().map(|(_, value)| value).collect()
    }

    /// Сколько фигур внутри графики, которую показывает клип.
    fn shapes(&mut self, clip: ClipId) -> usize {
        let document = self.app().document();
        let compound = document.clip(clip).unwrap().compound().unwrap();
        let inside = document.montage(SequenceId::Compound(compound)).unwrap();
        inside.clips().filter(|clip| clip.shape().is_some()).count()
    }

    /// Автор убирает звезду и заменяет файл шаблона.
    fn publish_without_star(&mut self, clip: ClipId) {
        let compound = self.app().document().clip(clip).unwrap().compound();
        let inside = SequenceId::Compound(compound.unwrap());
        self.app().open_sequence(inside);
        let clips = self.app().document().tracks().iter();
        let mut clips = clips.flat_map(|track| track.clips());
        let star = clips.find(|clip| clip.shape().is_some()).unwrap().id();
        self.app().apply_command(EditorCommand::DeleteClips {
            clips: vec![star],
            gap: GapPolicy::Keep,
            links: LinkPolicy::IgnoreLinks,
        });
        self.app().open_sequence(SequenceId::Root);
        self.app().state.select_clip(clip);
        self.window.settle();
        let before = self.app().state.library.templates.all[0].content.clone();
        let before = before.unwrap().mark;
        self.window.click_control("Update template");
        self.wait("новое издание на полке", |app| {
            let content = app.state.library.templates.all[0].content.as_ref();
            content.is_ok_and(|template| template.mark != before)
        });
    }
}

/// Сохранили в одном проекте, поставили в другом: плитка, клип, одна отмена.
#[test]
fn a_graphic_saved_in_one_project_works_in_another() {
    let mut studio = Studio::new("app-template");
    studio.make_plate();
    studio.save();
    let name = studio.app().state.library.templates.all[0].name.clone();

    studio.open_other_project();
    let before = studio.app().document().clone();
    studio.window.click_control(&name);
    assert_eq!(
        studio.app().document().compounds().len(),
        before.compounds().len() + 1
    );
    let clip = studio.selected();
    assert_eq!(studio.shapes(clip), 1);
    studio.window.press(Modifiers::CTRL, egui::Key::Z);
    assert!(
        *studio.app().document() == before,
        "одна отмена убирает всё"
    );
}

/// Плитка второй раз — ещё одна копия той же графики, даже в проекте автора.
#[test]
fn the_same_tile_again_adds_a_copy_not_a_graphic() {
    let mut studio = Studio::new("app-template-again");
    studio.make_plate();
    studio.save();
    let count = studio.app().document().compounds().len();
    let first = studio.place(5.0);
    let second = studio.place(9.0);
    assert_eq!(studio.app().document().compounds().len(), count);
    studio.write(first, "Oleh");
    assert!(studio.words(second).is_empty());
}

/// Автор выпустил новое издание: в другом проекте графика предлагает обновиться, а имена копий остаются.
#[test]
fn copies_take_the_new_edition_and_keep_their_words() {
    let mut author = Studio::new("app-template-edition");
    let plate = author.make_plate();
    author.save();
    let mut reader = Studio {
        window: Studio::window(&author.folder),
        folder: TempDir::new("app-template-reader"),
    };
    reader.wait("полка прочитана", |app| {
        !app.state.library.templates.all.is_empty()
    });
    let (first, second) = (reader.place(0.0), reader.place(5.0));
    reader.write(first, "Oleh");
    reader.write(second, "Maria");
    let offered = |studio: &Studio| {
        let harness = &studio.window.harness;
        harness.query_by_label("Update all 2").is_some()
    };
    assert!(!offered(&reader));

    author.publish_without_star(plate);
    let old = reader.app().document().compounds()[0].template();
    reader.wait("новое издание видно", |app| {
        let content = app.state.library.templates.all[0].content.as_ref();
        content.is_ok_and(|template| Some(template.mark) != old)
    });
    assert!(offered(&reader));
    // Сначала одна копия, потом все.
    reader.window.click_control("Update this copy");
    assert_eq!((reader.shapes(first), reader.shapes(second)), (1, 0));
    reader.window.press(Modifiers::CTRL, egui::Key::Z);
    assert_eq!((reader.shapes(first), reader.shapes(second)), (1, 1));
    reader.window.click_control("Update all 2");
    assert_eq!((reader.shapes(first), reader.shapes(second)), (0, 0));
    let words = |words: &str| vec![OutsideValue::Words(words.to_owned())];
    assert_eq!(reader.words(first), words("Oleh"));
    assert_eq!(reader.words(second), words("Maria"));
    assert!(!offered(&reader));
}

/// Присланный файл бросают в окно: он встаёт на полку, а негодный объясняет, почему нет.
#[test]
fn a_sent_file_lands_on_the_shelf() {
    let mut author = Studio::new("app-template-sender");
    author.make_plate();
    author.save();
    let file = author.app().state.library.templates.all[0].path.clone();
    let mut reader = Studio::new("app-template-receiver");
    let wrong: PathBuf = reader.folder.file("wrong.fcreatortemplate");
    std::fs::write(&wrong, b"plain text").unwrap();
    let before = reader.app().document().clone();
    reader.app().import_files(&[wrong, file]);
    reader.wait("шаблон принят", |app| {
        app.state.library.templates.all.len() == 1
    });
    assert!(*reader.app().document() == before);
    reader.place(0.0);
}

/// Папку шаблонов заводит хозяин полок своим потоком: под кадром, где нажали кнопку, диска нет.
#[test]
fn the_template_folder_is_not_made_in_the_frame_of_the_button() {
    let mut studio = Studio::new("app-template-folder-aside");
    studio.app().folder_opener = |_, _| Ok(());
    let folder = studio.folder.file("data").join("templates");
    studio.app().open_template_folder();
    assert!(!folder.exists(), "кнопка сама сходила на диск");
    studio.wait("папка заведена", |_| folder.is_dir());
}

/// Папки до первого шаблона нет, а класть в неё файлы человеку уже можно: кнопка её заводит и показывает.
#[test]
fn the_template_folder_button_opens_the_folder() {
    static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut studio = Studio::new("app-template-folder");
    studio.app().folder_opener = |path, _| {
        OPENED.lock().unwrap().push(path.to_owned());
        Ok(())
    };
    // Свои шаблоны лежат ниже встроенных.
    let button = studio.window.harness.get_by_label("Open folder");
    button.scroll_to_me();
    studio.window.settle();
    studio.window.click("Open folder");
    let folder = studio.folder.file("data").join("templates");
    // Проводника зовут, когда хозяин полок ответил: подставной ничего не заводит.
    studio.wait("проводник позван", |_| {
        !OPENED.lock().unwrap().is_empty()
    });
    assert!(folder.is_dir());
    assert_eq!(*OPENED.lock().unwrap(), [folder]);
}

/// Папку не завести — человеку об этом говорят, а проводник открывать нечего.
#[test]
fn a_template_folder_that_cannot_be_made_is_said_so() {
    static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let mut studio = Studio::new("app-template-folder-refused");
    studio.app().folder_opener = |path, _| {
        OPENED.lock().unwrap().push(path.to_owned());
        Ok(())
    };
    // На месте папки лежит файл.
    let folder = studio.folder.file("data").join("templates");
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(&folder, b"not a folder").unwrap();
    studio.app().open_template_folder();
    studio.wait("об отказе сказано", |app| {
        let notice = app.state.last_notice.as_deref().unwrap_or_default();
        notice.starts_with("The templates folder could not be made")
    });
    assert!(OPENED.lock().unwrap().is_empty());
}

#[test]
fn a_template_can_be_renamed_and_removed_from_its_tile() {
    let mut studio = Studio::new("app-template-tile");
    studio.make_plate();
    studio.save();
    let key = studio.key();
    studio.app().rename_template(key, "Speaker".to_owned());
    studio.wait("новое имя", |app| {
        let all = &app.state.library.templates.all;
        all.len() == 1 && all[0].name == "Speaker"
    });
    let count = studio.app().document().compounds().len();
    let key = studio.key();
    studio.app().remove_template(key);
    studio.wait("полка пуста", |app| {
        app.state.library.templates.all.is_empty()
    });
    // Графика в монтаже от полки не зависит.
    assert_eq!(studio.app().document().compounds().len(), count);
}

/// Брошенный на кадр шаблон встаёт под указатель, а размер у него тот же, что и после щелчка.
#[test]
fn a_template_dropped_on_the_picture_keeps_its_size() {
    let mut studio = Studio::new("app-template-drop");
    studio.make_plate();
    studio.save();
    let edits = vec![SettingsEdit::FrameSize(FrameSize::new(1080, 1920).unwrap())];
    let command = EditorCommand::EditProjectSettings { edits };
    // Плашка внутри осталась в своём кадре: он приехал вместе с шаблоном.
    studio.app().apply_command(command);
    let clicked = studio.place(20.0);
    let usual = studio.app().document().clip(clicked).unwrap().style().scale;
    assert!(usual > 0.0);
    let key = studio.key();
    let at = MaskVector::new(-120.0, 300.0);
    studio.app().state.aim.release(Hand {
        cargo: Cargo::Text(CreativeEntry::Template(key)),
        at,
        aim: Aim::Nothing,
    });
    studio.window.settle();
    let clip = studio.selected();
    assert_ne!(clip, clicked);
    let document = &studio.app().controller.known();
    let clip = document.clip(clip).unwrap();
    assert!((clip.style().scale - usual).abs() < 0.01);
    let seen =
        ruler::area_on_frame(document, &[clip.id()], clip.start(), document.knowledge()).unwrap();
    assert!(seen.center.minus(at).length() < 2.0, "{seen:?}");
}

/// Имя меняют прямо в меню плитки: щелчок по полю меню не закрывает, и буквы не уходят в клавиши редактора.
#[test]
fn the_name_is_typed_in_the_menu_of_the_tile() {
    let mut studio = Studio::new("app-template-menu");
    studio.make_plate();
    studio.save();
    let name = studio.app().state.library.templates.all[0].name.clone();
    {
        let harness = &studio.window.harness;
        // Так же подписан и клип на таймлайне, а плитка — в левой панели.
        let mut tiles = harness.query_all_by_role_and_label(Role::Button, &name);
        let tile = tiles.find(|tile| tile.rect().left() < 500.0 && tile.rect().top() < 500.0);
        tile.expect("плитка шаблона").click_secondary();
    }
    studio.window.settle();
    // Такое же имя стоит и в инспекторе справа, а меню открывается у плитки.
    let menu_field = |studio: &Studio| {
        let fields = studio.window.harness.query_all_by_role(Role::TextInput);
        let mut fields = fields.filter(|field| {
            field.value().as_deref() == Some(name.as_str()) && field.rect().left() < 500.0
        });
        fields.next().map(|field| field.rect().center())
    };
    let field = menu_field(&studio).expect("поле имени в меню");
    studio.window.harness.hover_at(field);
    for pressed in [true, false] {
        let press = egui::Event::PointerButton {
            pos: field,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        studio.window.harness.event(press);
    }
    studio.window.settle();
    assert!(menu_field(&studio).is_some(), "меню закрылось");
    let select_all = Modifiers::CTRL | Modifiers::COMMAND;
    studio.window.press(select_all, egui::Key::A);
    let typed = egui::Event::Text("Speaker card".to_owned());
    studio.window.harness.event(typed);
    studio.window.settle();
    studio.window.press(Modifiers::NONE, egui::Key::Enter);
    studio.wait("новое имя", |app| {
        let all = &app.state.library.templates.all;
        all.len() == 1 && all[0].name == "Speaker card"
    });
}

/// Диаграмма появляется из нуля, но под указатель встаёт такой, какой станет.
#[test]
fn a_growing_chart_is_dropped_by_its_full_size() {
    let mut studio = Studio::new("app-template-chart");
    let at = MaskVector::new(0.0, 100.0);
    studio.app().state.aim.release(Hand {
        cargo: Cargo::Text(CreativeEntry::Chart(ChartKind::Bars)),
        at,
        aim: Aim::Nothing,
    });
    studio.window.settle();
    let clip = studio.selected();
    let document = &studio.app().controller.known();
    let clip = document.clip(clip).unwrap();
    let middle = Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2);
    let seen = ruler::content_on_frame(document, clip, middle, document.knowledge()).unwrap();
    assert!(seen.center.minus(at).length() < 2.0, "{seen:?}");
}
