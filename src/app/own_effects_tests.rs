//! Папка эффектов глазами человека: положил файлы — плитка появилась, нажал — эффект в кадре.
use crate::{
    app::editing_tests::Window,
    desktop::FolderAnswer,
    effect_trial::{Outcome, Refusal},
    model::ids::ClipId,
    shelves::ShelvesHome,
    test_support::{TempDir, sample_files, write_effect},
    ui::left_library::{EffectPlace, LibraryAction},
};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use media_engine::effect_cost::EffectCost;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

pub(in crate::app) const NAME: &str = "Anamorphic flare";

/// Окно с открытой вкладкой эффектов и своими полками на диске.
pub(in crate::app) struct Shop {
    pub window: Window,
    pub folder: TempDir,
}

impl Shop {
    pub fn new() -> Self {
        let folder = TempDir::new("own-effects");
        let mut window = Window::with_shelves(ShelvesHome::in_folder(folder.path()));
        window.harness.set_size(egui::Vec2::new(1360.0, 1500.0));
        window.app().state.library.tab = crate::library::LibraryTab::Effects;
        window.settle();
        Self { window, folder }
    }

    pub fn put(&self, change: impl Fn(&str) -> String) {
        let mut files = sample_files();
        files.description = change(&files.description);
        write_effect(&self.file("flare"), &files);
    }

    /// Папка своих эффектов.
    pub fn effects(&self) -> PathBuf {
        self.folder.file("data").join("effects")
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.effects().join(name)
    }

    pub fn wait(&mut self, what: &str, is_done: impl Fn(&Window) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !is_done(&self.window) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(2));
            self.window.settle();
        }
    }

    pub fn has_tile(window: &Window, name: &str) -> bool {
        {
            // Имя есть и в инспекторе, но кнопка с ним — только плитка.
            let mut tiles = window
                .harness
                .query_all_by_role_and_label(Role::Button, name);
            tiles.next().is_some()
        }
    }

    fn problem(window: &Window) -> Option<String> {
        let own = window.harness.state().state.effects.own().first()?;
        Some(own.problem()?.text.clone())
    }

    /// Нажимает плитку, когда выделен клип, и отдаёт этот клип.
    pub fn put_on_a_clip(&mut self) -> ClipId {
        let clip = self.window.video(0);
        self.window.app().state.select_clip(clip);
        self.window.settle();
        // Имя есть и в инспекторе, но кнопка с ним одна.
        let tile = self
            .window
            .harness
            .get_by_role_and_label(Role::Button, NAME);
        tile.click();
        self.window.settle();
        clip
    }

    /// Сколько эффектов клипа получил движок.
    pub fn drawn(&self, clip: ClipId) -> usize {
        let playback = self.window.harness.state().fake_playback();
        let timeline = playback.state().timeline.clone();
        let shown = timeline.visual_clip(clip.value()).unwrap();
        shown.effects.at(shown.range.start).len()
    }
}

#[test]
fn a_folder_becomes_a_tile_and_a_click_puts_it_into_the_picture() {
    let mut shop = Shop::new();
    assert!(!Shop::has_tile(&shop.window, NAME));
    shop.put(str::to_owned);
    shop.wait("плитка", |window| Shop::has_tile(window, NAME));
    let clip = shop.put_on_a_clip();
    assert_eq!(shop.drawn(clip), 1);

    std::fs::remove_dir_all(shop.file("flare")).unwrap();
    shop.wait("плитки нет", |window| {
        window.harness.state().state.effects.own().is_empty()
    });
    assert_eq!(shop.drawn(clip), 1, "в монтаже эффект остаётся");
}

#[test]
fn a_broken_new_version_harms_neither_the_library_nor_the_montage() {
    let mut shop = Shop::new();
    shop.put(str::to_owned);
    shop.wait("плитка", |window| Shop::has_tile(window, NAME));
    let clip = shop.put_on_a_clip();
    shop.put(|text| text.replacen("name = ", "nane = ", 1));
    shop.wait("ошибка", |window| Shop::problem(window).is_some());
    let other = shop.put_on_a_clip();
    assert_eq!(other, clip);
    assert_eq!(shop.drawn(clip), 2, "прежняя версия работает");
}

#[test]
fn an_interrupted_trial_can_be_repeated_from_the_library() {
    let mut shop = Shop::new();
    let refused = Outcome::Refused(Refusal::Interrupted);
    shop.window.app().fake_judge.state().outcome = Some(refused);
    shop.put(str::to_owned);
    shop.wait("отказ", |window| Shop::problem(window).is_some());
    let notice = &shop.window.app().state.last_notice;
    assert!(notice.is_none(), "в монтаже эффекта нет: {notice:?}");
    assert!(
        Shop::has_tile(&shop.window, "flare"),
        "негодная папка видна"
    );

    let passed = Outcome::Passed(EffectCost::BUILT_IN);
    shop.window.app().fake_judge.state().outcome = Some(passed);
    shop.window.harness.get_by_label("flare").click_secondary();
    shop.window.settle();
    shop.window.harness.get_by_label("Check again").click();
    shop.wait("плитка", |window| Shop::has_tile(window, NAME));
}

#[test]
fn the_folder_button_opens_the_folder() {
    static OPENED: Mutex<Vec<std::path::PathBuf>> = Mutex::new(Vec::new());
    let mut shop = Shop::new();
    shop.window.app().folder_opener = |path: &Path, _| {
        OPENED.lock().unwrap().push(path.to_owned());
        Ok(())
    };
    let button = shop.window.harness.get_by_label("Open the effects folder");
    button.click();
    shop.window.settle();
    assert_eq!(*OPENED.lock().unwrap(), [shop.effects()]);
    // Проводника не нашлось, и узнали это не сразу: человеку говорят в одном из следующих кадров.
    shop.window.app().folder_opener = |_, on_answer| {
        on_answer(FolderAnswer::NotStarted(std::io::Error::other(
            "no desktop",
        )));
        Ok(())
    };
    let action = LibraryAction::OpenEffectFolder(EffectPlace::Library);
    shop.window.app().apply_library_actions(vec![action]);
    shop.window.settle();
    let notice = shop.window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("no desktop"), "{notice}");
}
