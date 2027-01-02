//! Монтажные операции так, как их вызывает человек: клавишей, кнопкой, щелчком и меню.

use super::EditorApp;
use crate::config::AppConfig;
use crate::editor::{DocumentOrigin, EditorAction, EditorCommand};
use crate::library::CardKey;
use crate::model::creative::EffectKind;
use crate::model::effects::BuiltInEffect;
use crate::model::ids::ClipId;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{
    Clip, ClipMotion, ClipSpec, MediaPlace, NewTrackPlace, Project, Speed, TrackKind,
};
use crate::model::time::{Time, TimeRange, TimeSpan};
use crate::shelves::ShelvesHome;
use crate::state::player::TransportAction;
use crate::state::timeline::TimelineTool;
use crate::test_support::DirectEdits;
use crate::workspace::SettingsHome;
use after_press::AfterPress;
use egui::{Key, Modifiers, Pos2, Vec2};
use egui_kittest::{
    Harness, Node,
    kittest::{NodeT as _, Queryable as _},
};
use std::time::{Duration, Instant};

mod after_press;

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
pub(super) const PATIENCE: Duration = Duration::from_secs(60);

pub(super) fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Чем занято окно, пока проверка чего-нибудь ждёт.
#[derive(Default)]
enum Waits {
    /// Рисует кадр за кадром.
    #[default]
    Drawing,
    /// Свёрнуто, и кадров у него нет. Внутри — сколько раз оно так стояло.
    Minimized(usize),
}

pub(super) struct Window {
    pub(super) harness: Harness<'static, EditorApp>,
    waits: Waits,
    /// Стережёт кадры после нажатия, пока окно сворачивают.
    after_press: AfterPress,
    /// После нажатия свёрнутому окну кадров не давали: следующее действие человека сперва их нарисует.
    owes_frames: bool,
}

/// Сколько всё должно простоять, чтобы считать это концом: служба берётся за своё не в тот же миг, когда её позвали.
const CALM: Duration = Duration::from_millis(100);

impl Window {
    pub(super) fn around(harness: Harness<'static, EditorApp>) -> Self {
        let (waits, after_press) = (Waits::default(), AfterPress::default());
        Self {
            harness,
            waits,
            after_press,
            owes_frames: false,
        }
    }

    /// С этих пор окно, пока чего-нибудь ждут, стоит свёрнутым. Заказанное начинают только тогда: быстрая работа успела бы кончиться и при окне.
    pub(super) fn minimizes_to_wait(&mut self) {
        self.waits = Waits::Minimized(0);
        self.after_press.watch();
        self.app().controller.holds_works(true);
    }

    /// Правку того, что сейчас делают, кладёт само окно: см. [`AfterPress::expect_edit`].
    pub(super) fn expects_own_edit(&mut self) {
        self.after_press.expect_edit();
    }

    /// Больше его не сворачивают.
    pub(super) fn stays_open(&mut self) {
        self.waits = Waits::Drawing;
        self.after_press.stop();
        self.app().controller.holds_works(false);
    }

    /// Сколько раз его за это время сворачивали.
    pub(super) fn times_minimized(&self) -> usize {
        match self.waits {
            Waits::Drawing => 0,
            Waits::Minimized(times) => times,
        }
    }

    /// Окно, которое сворачивают, стоит свёрнутым, пока все работы не кончатся. Ответ — сколько раз оно к этому мигу просило. Развернут его, и просить заново ему будет нечего.
    fn rest_minimized(&mut self, what: &str) -> Option<u64> {
        let Waits::Minimized(times) = &mut self.waits else {
            return None;
        };
        *times += 1;
        self.app().controller.holds_works(false);
        let deadline = Instant::now() + PATIENCE;
        let mut moved_at = Instant::now();
        while moved_at.elapsed() < CALM {
            let unfinished = self.app().controller.unfinished_works();
            if !unfinished.is_empty() {
                moved_at = Instant::now();
            }
            assert!(
                Instant::now() < deadline,
                "в свёрнутом окне не кончается: {what}: {unfinished:#?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        self.app().controller.holds_works(true);
        self.after_press.restored();
        Some(self.app().controller.asked_times())
    }

    /// Развёрнутое окно показало, что вышло, а заново ничего не заказало.
    fn has_asked_no_more(&mut self, asked: Option<u64>, what: &str) {
        if let Some(asked) = asked {
            let now = self.app().controller.asked_times();
            assert_eq!(now, asked, "работу довёл до конца только кадр окна: {what}");
        }
    }

    /// Видео со звуком от нуля до восьмой секунды.
    pub(super) fn new() -> Self {
        Self::with_first_seconds(8.0)
    }

    /// То же окно, но настройки у него эти.
    pub(super) fn with_settings(settings: SettingsHome) -> Self {
        let app = EditorApp::for_tests_with_settings(AppConfig::default(), settings);
        Self::of(app, 8.0)
    }

    /// То же окно, но полки у него эти.
    pub(super) fn with_shelves(shelves: ShelvesHome) -> Self {
        let settings = SettingsHome::in_memory();
        let app = EditorApp::for_tests_with_homes(AppConfig::default(), settings, shelves);
        Self::of(app, 8.0)
    }

    /// То же окно, но кеш у него в этой папке.
    pub(super) fn with_cache(home: std::path::PathBuf) -> Self {
        let mut services = super::services::EngineServices::for_tests();
        services.cache_care = crate::engine::cache_care::CacheCare::of(home);
        let homes = (SettingsHome::in_memory(), ShelvesHome::in_memory());
        let app = EditorApp::build(
            AppConfig::default(),
            Project::new(Default::default()),
            homes,
            services,
        );
        Self::of(app.unwrap(), 8.0)
    }

    /// Начало двадцатисекундного файла заданной длины.
    fn with_first_seconds(length: f64) -> Self {
        Self::of(EditorApp::for_tests(AppConfig::default()), length)
    }

    fn of(mut app: EditorApp, length: f64) -> Self {
        let mut document = Project::new(Default::default());
        let streams = MediaStreams {
            video: true,
            audio: true,
        };
        let media = document
            .add_source(
                MediaSourceSpec::new("talk.mp4", streams, seconds(20.0)).with_path("/tmp/talk.mp4"),
            )
            .unwrap();
        let range = TimeRange::new(Time::ZERO, seconds(length)).unwrap();
        let spec = ClipSpec::media("talk.mp4", media, range, Time::ZERO, Speed::NORMAL);
        document
            .insert_media(spec, MediaPlace::NewTrack(NewTrackPlace::Bottom))
            .unwrap();
        app.replace_document(document, DocumentOrigin::New);
        // Настоящее окно читает настройки кадра и движений при запуске.
        app.follow_path_settings();
        app.follow_motion_settings();
        let after_press = AfterPress::default();
        let watched = after_press.clone();
        let draw = move |ui: &mut egui::Ui, app: &mut EditorApp| watched.draw(ui, app);
        let harness = Harness::builder()
            // Видеокарту он займёт, только если картинку попросят.
            .renderer(crate::painter::snapshots::renderer())
            .with_size(Vec2::new(1360.0, 780.0))
            .build_ui_state(draw, app);
        crate::theme::fonts::install(&harness.ctx);
        let mut window = Self {
            after_press,
            ..Self::around(harness)
        };
        window.settle();
        window
    }

    pub(super) fn settle(&mut self) {
        self.owes_frames = false;
        for _ in 0..3 {
            self.harness.step();
        }
        self.await_door();
    }

    /// Дверь отвечает окну из своих потоков: ждут, пока всё, о чём просили, не сделано и не показано.
    pub(super) fn await_door(&mut self) {
        let deadline = Instant::now() + PATIENCE;
        while !self.app().is_door_at_rest() {
            assert!(Instant::now() < deadline, "дверь не ответила окну");
            std::thread::sleep(Duration::from_millis(1));
            self.harness.step();
        }
    }

    /// Отдаёт окну сложенные в очередь щелчок или клавишу. У окна, которое сворачивают, это один шаг: кадр с отпусканием последний.
    pub(super) fn deliver(&mut self) {
        if matches!(self.waits, Waits::Minimized(_)) {
            self.harness.step();
        }
        self.after_press();
    }

    /// Кадры вслед за нажатием. У окна, которое сворачивают, их нет: нажатие могло быть последним. Нарисуют их, только когда человеку понадобится увидеть, что открылось, — перед следующим действием
    /// ([`Self::catch_up`]).
    fn after_press(&mut self) {
        self.after_release(Self::settle);
    }

    /// То же для помощника, которому после нажатия нужно больше кадров, чем обычно: сколько, говорит `draw`.
    pub(super) fn after_release(&mut self, draw: fn(&mut Self)) {
        match self.waits {
            Waits::Drawing => draw(self),
            Waits::Minimized(_) => self.owes_frames = true,
        }
    }

    /// Человек продолжает: значит, окно не свернули, и то, что открылось прошлым нажатием, нарисовано.
    pub(super) fn catch_up(&mut self) {
        if self.owes_frames {
            self.settle();
        }
    }

    /// Рисует кадры, пока все файлы, о которых просили, не лягут в проект или не кончатся отказом.
    pub(super) fn wait_for_files(&mut self) {
        self.wait_until("файлы прочитаны", |window| {
            window.app().asked_works.is_empty()
        });
    }

    /// Рисует кадры, пока не сбудется: работу делает другой поток, и когда он кончит, кадрам неизвестно.
    pub(super) fn wait_until(&mut self, what: &str, is_so: impl Fn(&mut Self) -> bool) {
        let asked = self.rest_minimized(what);
        let deadline = Instant::now() + PATIENCE;
        self.settle();
        while !is_so(self) {
            assert!(Instant::now() < deadline, "так и не дождались: {what}");
            std::thread::sleep(Duration::from_millis(2));
            self.settle();
        }
        self.has_asked_no_more(asked, what);
    }

    /// Ждёт, не рисуя ни одного кадра: окно свёрнуто. Документ при этом виден таким, какой он есть. Ждут здесь конца всех работ — помощнику кеша надо сказать, чем кончать свои: сам он молчит, а за файлы, которые лежат на
    /// диске, служба берётся без просьбы.
    pub(super) fn wait_while_minimized(
        &mut self,
        what: &str,
        is_so: impl Fn(&mut EditorApp) -> bool,
    ) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let app = self.app();
            app.controller.look();
            if is_so(app) {
                return;
            }
            if Instant::now() >= deadline {
                let unfinished = self.app().controller.unfinished_works();
                panic!("в свёрнутом окне так и нет: {what}; не кончилось: {unfinished:#?}");
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(super) fn app(&mut self) -> &mut EditorApp {
        self.harness.state_mut()
    }

    /// Клавиша в самом ближайшем кадре: [`press`](Self::press) сперва рисует ещё один.
    pub(super) fn press_at_once(&mut self, key: Key) {
        self.catch_up();
        // Неотпущенную клавишу egui в другой раз принял бы за автоповтор.
        let events = [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        self.harness.input_mut().events.extend(events);
        self.deliver();
    }

    pub(super) fn press(&mut self, modifiers: Modifiers, key: Key) {
        self.catch_up();
        self.harness.key_press_modifiers(modifiers, key);
        self.deliver();
    }

    /// Щелчок, сразу после которого окно сворачивают: последний его кадр — тот, где отпустили кнопку.
    pub(super) fn click_and_minimize(&mut self, label: &str) {
        self.catch_up();
        self.harness.get_by_label(label).click();
        // Один шаг раздаёт щелчок по кадрам и ни одного не добавляет.
        self.harness.step();
    }

    pub(super) fn click(&mut self, label: &str) {
        self.catch_up();
        self.harness.get_by_label(label).click();
        self.deliver();
    }

    /// Открывает вкладку инспектора: такие же подписи бывают и в библиотеке, но она слева.
    /// Нажимает первую кнопку с такой подписью. Подпись строки рядом с ней не в счёт.
    pub(super) fn click_control(&mut self, label: &str) {
        self.catch_up();
        {
            let nodes = self.harness.get_all_by_label(label);
            let is_words =
                |node: &Node<'_>| node.accesskit_node().role() == egui::accesskit::Role::Label;
            let mut controls = nodes.filter(|node| !is_words(node));
            controls.next().unwrap().click();
        }
        self.deliver();
    }

    pub(super) fn open_inspector_tab(&mut self, label: &str) {
        self.catch_up();
        let role = egui::accesskit::Role::Button;
        let tabs = self.harness.get_all_by_role_and_label(role, label);
        let tab = tabs.max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()));
        tab.expect("вкладка инспектора").click();
        self.deliver();
    }

    pub(super) fn seek(&mut self, at: f64) {
        self.app()
            .apply_transport_action(TransportAction::Seek(seconds(at)));
        self.settle();
    }

    pub(super) fn clips(&self, kind: TrackKind) -> Vec<&Clip> {
        self.harness
            .state()
            .document()
            .tracks()
            .iter()
            .filter(|track| track.kind() == kind)
            .flat_map(|track| track.clips())
            .collect()
    }

    pub(super) fn spans(&self, kind: TrackKind) -> Vec<(f64, f64)> {
        self.clips(kind)
            .iter()
            .map(|clip| (clip.start().as_secs_f64(), clip.end().as_secs_f64()))
            .collect()
    }

    /// Картинка и звук стоят одинаково.
    pub(super) fn assert_pairs(&self, expected: &[(f64, f64)]) {
        assert_eq!(self.spans(TrackKind::Video), expected, "картинка");
        assert_eq!(self.spans(TrackKind::Audio), expected, "звук");
    }

    pub(super) fn video(&self, index: usize) -> ClipId {
        self.clips(TrackKind::Video)[index].id()
    }

    /// Точка дорожки видео в момент проекта: по краям нарисованных клипов.
    pub(super) fn point_at(&self, at: f64) -> Pos2 {
        let chips: Vec<egui::Rect> = self
            .harness
            .get_all_by_label_contains("talk.mp4")
            .map(|node| node.rect())
            // Имя файла есть и в библиотеке, и в инспекторе — они в верхней половине окна.
            .filter(|rect| rect.top() > 440.0)
            .collect();
        let top = chips.iter().map(|rect| rect.top()).fold(f32::MAX, f32::min);
        let row: Vec<_> = chips.iter().filter(|rect| rect.top() == top).collect();
        let left = row.iter().map(|rect| rect.left()).fold(f32::MAX, f32::min);
        let right = row.iter().map(|rect| rect.right()).fold(0.0, f32::max);
        let spans = self.spans(TrackKind::Video);
        let (start, end) = (spans[0].0, spans[spans.len() - 1].1);
        let x = left + (right - left) * ((at - start) / (end - start)) as f32;
        Pos2::new(x, row[0].center().y)
    }

    pub(super) fn click_at(&mut self, at: Pos2, button: egui::PointerButton, modifiers: Modifiers) {
        self.catch_up();
        self.harness.event(egui::Event::ModifiersChanged(modifiers));
        self.harness.event(egui::Event::PointerMoved(at));
        self.harness.step();
        for pressed in [true, false] {
            self.harness.event(egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers,
            });
            self.harness.step();
        }
        self.harness
            .event(egui::Event::ModifiersChanged(Modifiers::NONE));
        self.after_press();
    }
}

pub(super) const PRIMARY: egui::PointerButton = egui::PointerButton::Primary;
const SECONDARY: egui::PointerButton = egui::PointerButton::Secondary;

#[test]
fn trimming_keys_cut_to_the_playhead_and_close_the_gap() {
    let mut window = Window::new();
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    window.assert_pairs(&[(0.0, 4.0), (4.0, 8.0)]);

    window.seek(5.0);
    window.press(Modifiers::ALT, Key::OpenBracket);
    window.assert_pairs(&[(0.0, 4.0), (4.0, 7.0)]);
    let playhead = window.app().state.player.playhead();
    assert_eq!(playhead, seconds(4.0), "кадр под курсором остался тем же");

    window.seek(3.0);
    window.app().state.clear_selection();
    window.press(Modifiers::ALT, Key::CloseBracket);
    window.assert_pairs(&[(0.0, 3.0), (3.0, 6.0)]);
}

#[test]
fn redo_key_repeats_instead_of_undoing_again() {
    let mut window = Window::new();
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 8.0)]);
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    window.assert_pairs(&[(0.0, 4.0), (4.0, 8.0)]);
}

#[test]
fn blade_cuts_where_clicked_and_stays_in_hand() {
    let mut window = Window::new();
    window.press(Modifiers::NONE, Key::B);
    for at in [2.0, 6.0] {
        let point = window.point_at(at);
        window.click_at(point, PRIMARY, Modifiers::NONE);
    }
    assert_eq!(window.app().state.timeline.tool, TimelineTool::Split);
    let spans = window.spans(TrackKind::Video);
    assert_eq!(spans.len(), 3);
    assert_eq!(spans, window.spans(TrackKind::Audio));
    let frame = 1.0 / 30.0;
    for (cut, expected) in [(spans[0].1, 2.0), (spans[1].1, 6.0)] {
        assert!((cut - expected).abs() < 2.0 * frame, "{cut} ≠ {expected}");
        let frames = cut / frame;
        assert!((frames - frames.round()).abs() < 1e-6, "разрез вне кадра");
    }
    window.press(Modifiers::NONE, Key::A);
    assert_eq!(window.app().state.timeline.tool, TimelineTool::Select);
}

#[test]
fn delete_key_removes_every_selected_clip_and_the_gap_menu_closes_the_hole() {
    let mut window = Window::new();
    for at in [2.0, 4.0, 6.0] {
        window.seek(at);
        window.press(Modifiers::CTRL, Key::B);
    }
    // Без магнита дыра остаётся.
    window.app().state.timeline.toggle_main_magnet();
    let selected = [window.video(1), window.video(2)];
    window.app().state.set_selection(&selected, false);
    window.press(Modifiers::NONE, Key::Delete);
    window.assert_pairs(&[(0.0, 2.0), (6.0, 8.0)]);

    let hole = window.point_at(4.0);
    window.click_at(hole, SECONDARY, Modifiers::NONE);
    window.click("Close gap");
    window.assert_pairs(&[(0.0, 2.0), (2.0, 4.0)]);

    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 2.0), (2.0, 4.0), (4.0, 6.0), (6.0, 8.0)]);
}

#[test]
fn shift_delete_closes_the_gap_even_without_the_magnet() {
    let mut window = Window::new();
    window.seek(3.0);
    window.press(Modifiers::CTRL, Key::B);
    window.app().state.timeline.toggle_main_magnet();
    let first = window.video(0);
    window.app().state.select_clip(first);
    window.press(Modifiers::SHIFT, Key::Delete);
    window.assert_pairs(&[(0.0, 5.0)]);
}

#[test]
fn detached_audio_is_edited_alone_and_can_be_linked_back() {
    let mut window = Window::new();
    let video = window.video(0);
    window.app().state.select_clip(video);
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::L);
    let sound = window.clips(TrackKind::Audio)[0].id();
    assert_eq!(window.app().state.selection().clips(), [sound]);
    assert!(!window.app().document().has_link(video));

    window.app().state.set_selection(&[video, sound], false);
    window.press(Modifiers::CTRL, Key::L);
    assert_eq!(window.app().document().linked_partners(video), [sound]);
}

#[test]
fn mirror_button_toggles_and_rotation_wraps_around() {
    let mut window = Window::new();
    let video = window.video(0);
    window.app().state.select_clip(video);
    let effects = |window: &Window| -> Vec<EffectKind> {
        let clip = window.clips(TrackKind::Video)[0];
        let instances = clip.effects().instances();
        instances
            .iter()
            .map(|effect| effect.kind().clone())
            .collect()
    };
    window.click("Mirror");
    assert!(matches!(
        &effects(&window)[..],
        [kind] if *kind == EffectKind::from(BuiltInEffect::FlipHorizontal)
    ));
    window.click("Mirror");
    assert!(effects(&window).is_empty());

    let mut angles = Vec::new();
    for _ in 0..4 {
        window.click("Rotate 90°");
        angles.push(window.clips(TrackKind::Video)[0].style().rotation);
    }
    assert_eq!(angles, [90.0, -180.0, -90.0, 0.0]);
}

#[test]
fn pasted_attributes_change_the_look_but_not_the_cut() {
    let mut window = Window::new();
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    let [first, second] = [window.video(0), window.video(1)];
    let mut style = window.app().document().clip(first).unwrap().style().clone();
    style.opacity = 40.0;
    window
        .app()
        .apply_actions(vec![EditorAction::Command(EditorCommand::SetClipStyle {
            clip: first,
            style: style.clone(),
        })]);
    window.app().state.select_clip(first);
    window.press(Modifiers::CTRL, Key::C);
    window.app().state.select_clip(second);
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::V);
    assert_eq!(
        window.app().document().clip(second).unwrap().style(),
        &style
    );
    window.assert_pairs(&[(0.0, 4.0), (4.0, 8.0)]);
}

#[test]
fn arrows_walk_over_the_cuts() {
    let mut window = Window::new();
    window.seek(3.0);
    window.press(Modifiers::CTRL, Key::B);
    let mut visited = Vec::new();
    for key in [Key::ArrowDown, Key::ArrowUp, Key::ArrowUp] {
        window.press(Modifiers::NONE, key);
        visited.push(window.app().state.player.playhead().as_secs_f64());
    }
    assert_eq!(visited, [8.0, 3.0, 0.0]);
}

#[test]
fn clip_is_switched_off_reversed_and_frozen_from_the_keyboard() {
    let mut window = Window::new();
    let video = window.video(0);
    window.app().state.select_clip(video);
    window.press(Modifiers::NONE, Key::V);
    assert!(
        window
            .clips(TrackKind::Video)
            .iter()
            .all(|clip| !clip.enabled())
    );
    assert!(
        window
            .clips(TrackKind::Audio)
            .iter()
            .all(|clip| !clip.enabled())
    );
    let playing = window.app().fake_playback().state().timeline.clone();
    let shown: usize = playing
        .visual_tracks
        .iter()
        .map(|track| track.clips.len())
        .sum();
    assert_eq!(
        (shown, playing.audio_clips.len()),
        (0, 0),
        "клип ещё играет"
    );
    window.press(Modifiers::NONE, Key::V);

    window.press(Modifiers::CTRL, Key::R);
    let motions = |window: &Window, kind| -> Vec<ClipMotion> {
        window
            .clips(kind)
            .iter()
            .map(|clip| clip.motion())
            .collect()
    };
    assert_eq!(motions(&window, TrackKind::Video), [ClipMotion::Reverse]);
    assert_eq!(motions(&window, TrackKind::Audio), [ClipMotion::Reverse]);

    window.seek(3.0);
    window.press(Modifiers::ALT, Key::F);
    assert_eq!(
        window.spans(TrackKind::Video),
        [(0.0, 3.0), (3.0, 5.0), (5.0, 10.0)]
    );
    assert_eq!(window.spans(TrackKind::Audio), [(0.0, 3.0), (5.0, 10.0)]);
    assert_eq!(motions(&window, TrackKind::Video)[1], ClipMotion::Hold);
    let frozen = window.video(1);
    assert!(window.app().state.is_clip_selected(frozen));

    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 8.0)]);
    assert_eq!(motions(&window, TrackKind::Video), [ClipMotion::Forward]);
}

#[test]
fn inspector_switch_plays_the_clip_backward() {
    let mut window = Window::new();
    let video = window.video(0);
    window.app().state.select_clip(video);
    window.settle();
    // Подпись строки называется так же, как сам переключатель за ней.
    let switch = |window: &Window, act: fn(&egui_kittest::Node<'_>)| {
        let found = window.harness.get_all_by_label("Play backward").last();
        act(&found.expect("в инспекторе нет переключателя"));
    };
    switch(&window, |node| node.scroll_to_me());
    window.settle();
    switch(&window, |node| node.click());
    window.settle();
    let clip = window.clips(TrackKind::Video)[0];
    assert_eq!(clip.motion(), ClipMotion::Reverse);
}

#[test]
fn library_material_is_placed_by_keys_and_the_playhead_follows() {
    let mut window = Window::new();
    let media = window.app().document().media_sources()[0].id();
    window.press(Modifiers::NONE, Key::E);
    window.assert_pairs(&[(0.0, 8.0)]);
    assert!(
        window.app().state.last_notice.is_some(),
        "отказ без причины"
    );

    window.app().state.choose_card(CardKey::Source(media));
    window.press(Modifiers::NONE, Key::E);
    window.assert_pairs(&[(0.0, 8.0), (8.0, 28.0)]);
    assert_eq!(window.app().state.player.playhead(), seconds(28.0));

    window.seek(2.0);
    window.press(Modifiers::NONE, Key::W);
    window.assert_pairs(&[(0.0, 2.0), (2.0, 22.0), (22.0, 28.0), (28.0, 48.0)]);
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 8.0), (8.0, 28.0)]);
}

#[test]
fn card_menu_connects_the_material_above() {
    let mut window = Window::new();
    let card = window
        .harness
        .get_all_by_label_contains("talk.mp4")
        .map(|node| node.rect())
        .find(|rect| rect.top() < 440.0)
        .expect("карточка не нарисована");
    window.click_at(
        card.center(),
        egui::PointerButton::Secondary,
        Modifiers::NONE,
    );
    window.click("Connect above");
    let pictures = window.spans(TrackKind::Video);
    assert_eq!(pictures, [(0.0, 20.0), (0.0, 8.0)], "новое видео не сверху");
}

/// Тянет мышью от одного момента дорожки до другого и отпускает.
fn drag_between(window: &mut Window, from: f64, to: f64, modifiers: Modifiers) {
    let (start, end) = (window.point_at(from), window.point_at(to));
    let event = |window: &mut Window, event| {
        window.harness.event(event);
        window.harness.step();
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers,
    };
    event(window, egui::Event::ModifiersChanged(modifiers));
    event(window, egui::Event::PointerMoved(start));
    event(window, button(start, true));
    for step in 1..=4 {
        let at = start + (end - start) * (step as f32 / 4.0);
        event(window, egui::Event::PointerMoved(at));
    }
    event(window, button(end, false));
    event(window, egui::Event::ModifiersChanged(Modifiers::NONE));
    window.settle();
}

/// Склейки на второй и шестой секунде, инструмент подрезки в руке.
fn window_with_trim_tool() -> Window {
    let mut window = Window::new();
    for at in [2.0, 6.0] {
        window.seek(at);
        window.press(Modifiers::CTRL, Key::B);
    }
    window.press(Modifiers::NONE, Key::T);
    // Курсор и склейки не притягивают: проверяется само движение.
    window.app().state.timeline.snapping = false;
    window
}

fn assert_near(actual: &[(f64, f64)], expected: &[(f64, f64)]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (actual, expected) in actual.iter().zip(expected) {
        let gap = (actual.0 - expected.0)
            .abs()
            .max((actual.1 - expected.1).abs());
        assert!(gap < 0.1, "{actual:?} вместо {expected:?}");
    }
}

#[test]
fn trim_tool_rolls_the_cut_with_the_mouse_as_one_undo_step() {
    let mut window = window_with_trim_tool();
    drag_between(&mut window, 2.0, 3.5, Modifiers::NONE);
    let spans = window.spans(TrackKind::Video);
    assert_near(&spans, &[(0.0, 3.5), (3.5, 6.0), (6.0, 8.0)]);
    assert_eq!(spans, window.spans(TrackKind::Audio));
    let frames = spans[0].1 * 30.0;
    assert!((frames - frames.round()).abs() < 1e-6, "склейка вне кадра");
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 2.0), (2.0, 6.0), (6.0, 8.0)]);
}

#[test]
fn trim_tool_slips_the_footage_and_alt_slides_the_clip() {
    let mut window = window_with_trim_tool();
    drag_between(&mut window, 3.0, 4.0, Modifiers::NONE);
    window.assert_pairs(&[(0.0, 2.0), (2.0, 6.0), (6.0, 8.0)]);
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let start = window.clips(kind)[1].source_start().as_secs_f64();
        assert!((start - 1.0).abs() < 0.1, "{kind:?}: {start}");
    }
    // До упора: в начале материала ничего не осталось.
    drag_between(&mut window, 2.5, 5.5, Modifiers::NONE);
    assert_eq!(window.clips(TrackKind::Video)[1].source_start(), Time::ZERO);

    drag_between(&mut window, 4.0, 5.0, Modifiers::ALT);
    let spans = window.spans(TrackKind::Video);
    assert_near(&spans, &[(0.0, 3.0), (3.0, 7.0), (7.0, 8.0)]);
    assert_eq!(spans, window.spans(TrackKind::Audio));
}

#[test]
fn rolled_cut_sticks_to_the_playhead() {
    let mut window = window_with_trim_tool();
    window.app().state.timeline.snapping = true;
    window.seek(4.0);
    drag_between(&mut window, 2.0, 3.97, Modifiers::NONE);
    window.assert_pairs(&[(0.0, 4.0), (4.0, 6.0), (6.0, 8.0)]);
}

#[test]
fn clip_slid_with_alt_sticks_to_the_playhead() {
    let mut window = window_with_trim_tool();
    window.app().state.timeline.snapping = true;
    window.seek(3.0);
    drag_between(&mut window, 4.0, 4.96, Modifiers::ALT);
    window.assert_pairs(&[(0.0, 3.0), (3.0, 7.0), (7.0, 8.0)]);
}

#[test]
fn comma_and_period_nudge_the_clip_or_its_footage() {
    let mut window = window_with_trim_tool();
    let middle = window.video(1);
    window.app().state.select_clip(middle);
    window.press(Modifiers::SHIFT, Key::Comma);
    let start = window.clips(TrackKind::Video)[1].source_start();
    assert_eq!(
        start.as_secs_f64(),
        2.0 + 10.0 / 30.0,
        "материал не сдвинулся"
    );
    window.press(Modifiers::NONE, Key::A);
    window.press(Modifiers::NONE, Key::Period);
    let frame = 1.0 / 30.0;
    let spans = window.spans(TrackKind::Video);
    assert_eq!(spans[1], (2.0 + frame, 6.0 + frame));
    assert_eq!(spans, window.spans(TrackKind::Audio));
}

/// Курсор ровно на склейке показывает первый кадр правого клипа — его и замораживаем.
#[test]
fn freeze_frame_works_exactly_on_a_cut() {
    let mut window = Window::new();
    window.seek(3.0);
    window.press(Modifiers::CTRL, Key::B);
    window.press(Modifiers::ALT, Key::F);
    let video = window.clips(TrackKind::Video);
    let motions: Vec<ClipMotion> = video.iter().map(|clip| clip.motion()).collect();
    let expected = [ClipMotion::Forward, ClipMotion::Hold, ClipMotion::Forward];
    assert_eq!(motions, expected);
    assert_eq!(video[1].start(), seconds(3.0));
    assert_eq!(video[1].source_start(), seconds(3.0));
}

/// Обрезка, открытая клавишей, — такой же жест, как открытая кнопкой: `Escape` из неё выходит.
#[test]
fn escape_leaves_the_crop_opened_from_the_keyboard() {
    use crate::state::canvas::CanvasMode;
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.press(Modifiers::SHIFT, Key::C);
    assert_eq!(window.app().state.canvas.mode(), CanvasMode::Crop);
    assert!(window.app().controller.gesture_active());
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(window.app().state.canvas.mode(), CanvasMode::Transform);
    assert!(!window.app().controller.gesture_active());
    assert!(!window.app().controller.can_undo());
}

/// Окно потеряло фокус или свернулось. Открытую обрезку это не принимает: подтвердить за человека наполовину натянутую рамку нельзя.
#[test]
fn a_lost_window_does_not_accept_the_open_crop() {
    use crate::state::canvas::CanvasMode;
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.press(Modifiers::SHIFT, Key::C);
    window.app().finish_abandoned_drag();
    assert_eq!(window.app().state.canvas.mode(), CanvasMode::Crop);
    assert!(window.app().controller.gesture_active());
}

/// Пока открыта обрезка, чужая правка не попадает в её жест: обрезка заканчивается первой.
/// Отмена при этом отменяет саму обрезку, Enter принимает её, смена клипа закрывает.
#[test]
fn the_open_crop_never_swallows_other_edits() {
    use crate::state::canvas::CanvasMode;
    let mut window = Window::new();
    let clip = window.video(0);
    let count = window.app().document().clip_count();
    for (modifiers, key) in [
        (Modifiers::CTRL, Key::Z),
        (Modifiers::NONE, Key::Enter),
        (Modifiers::SHIFT, Key::C),
    ] {
        window.app().state.select_clip(clip);
        window.press(Modifiers::SHIFT, Key::C);
        assert_eq!(window.app().state.canvas.mode(), CanvasMode::Crop);
        window.press(modifiers, key);
        assert_eq!(window.app().state.canvas.mode(), CanvasMode::Transform);
        assert!(!window.app().controller.gesture_active(), "{key:?}");
    }

    window.press(Modifiers::SHIFT, Key::C);
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.app().document().clip_count() < count);
    assert!(window.app().controller.can_undo());
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(window.app().document().clip_count(), count);

    window.app().state.select_clip(clip);
    window.press(Modifiers::SHIFT, Key::C);
    window.app().state.set_selection(&[], false);
    window.settle();
    assert_eq!(window.app().state.canvas.mode(), CanvasMode::Transform);
    assert!(!window.app().controller.gesture_active());
}

/// На самом конце монтажа виден последний кадр: его клип можно обрезать и двигать.
#[test]
fn the_last_clip_is_editable_at_the_very_end() {
    use crate::state::canvas::CanvasMode;
    let mut window = Window::new();
    let last = window.clips(TrackKind::Video).last().unwrap().id();
    let end = window.app().document().content_duration();
    window
        .app()
        .apply_transport_action(crate::state::player::TransportAction::Seek(end));
    assert_eq!(window.app().state.player.playhead(), end);
    window.app().state.select_clip(last);
    window.press(Modifiers::SHIFT, Key::C);
    assert_eq!(window.app().state.canvas.mode(), CanvasMode::Crop);
}

/// Дубль встаёт в конец, а скопированное раньше остаётся в буфере.
#[test]
fn duplicate_leaves_the_clipboard_alone() {
    let mut window = window_with_trim_tool();
    let (short, long) = (window.video(0), window.video(1));
    window.app().state.select_clip(short);
    window.press(Modifiers::CTRL, Key::C);
    window.app().state.select_clip(long);
    window.press(Modifiers::CTRL, Key::D);
    assert_eq!(
        window.app().state.last_notice.as_deref(),
        Some("Duplicated.")
    );
    let end = window.app().document().content_duration().as_secs_f64();
    window.seek(end);
    window.press(Modifiers::CTRL, Key::V);
    let pasted = window.app().document().content_duration().as_secs_f64() - end;
    assert!(
        (pasted - 2.0).abs() < 0.1,
        "вставился не тот клип: {pasted}"
    );
}

/// Целый ролик двигать внутри клипа некуда: инструмент говорит об этом, а не молчит.
#[test]
fn trim_tool_explains_a_clip_without_spare_footage() {
    let mut window = Window::with_first_seconds(20.0);
    window.press(Modifiers::NONE, Key::T);
    drag_between(&mut window, 8.0, 10.0, Modifiers::NONE);
    let notice = window.app().state.last_notice.clone().unwrap_or_default();
    assert!(notice.contains("no more footage"), "{notice}");
}

/// Копия в середине монтажа раздвигает его вместе со звуком, а не отказывается вставать.
#[test]
fn paste_in_the_middle_opens_space_and_moves_the_playhead() {
    let mut window = window_with_trim_tool();
    let pair = [TrackKind::Video, TrackKind::Audio].map(|kind| window.clips(kind)[0].id());
    window.app().state.set_selection(&pair, false);
    window.press(Modifiers::CTRL, Key::C);
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::V);
    window.assert_pairs(&[(0.0, 2.0), (2.0, 4.0), (4.0, 6.0), (6.0, 8.0), (8.0, 10.0)]);
    let playhead = window.app().state.player.playhead().as_secs_f64();
    assert!((playhead - 6.0).abs() < 0.05, "{playhead}");
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 2.0), (2.0, 6.0), (6.0, 8.0)]);
}

/// Масштаб с клавиатуры держит курсор на том же месте экрана, а сам интерфейс не растёт.
#[test]
fn keyboard_zoom_scales_only_the_timeline_around_the_playhead() {
    let mut window = Harness::builder()
        .with_size(crate::app::tests::HEADLESS_WINDOW)
        .build_ui_state(
            |ui, app: &mut EditorApp| app.compose(ui),
            EditorApp::for_tests(AppConfig::default()),
        );
    window.step();
    let end = window.state().document().content_duration();
    let playhead = Time::from_ticks(end.ticks() / 4);
    window
        .state_mut()
        .apply_transport_action(TransportAction::Seek(playhead));
    let view = |window: &Harness<'_, EditorApp>| {
        let app = window.state();
        let project = TimeSpan::of_project(app.document().content_duration());
        let view = app
            .state
            .timeline
            .view(project, app.state.timeline.body_width());
        (view.x_for_time(playhead), view.pixels_per_second())
    };
    let (place, mut scale) = view(&window);
    let interface = window.ctx.zoom_factor();
    assert!(place > 50.0, "курсор стоит не у края: {place}");
    for (key, closer) in [(Key::Equals, true), (Key::Plus, true), (Key::Minus, false)] {
        window.key_press_modifiers(Modifiers::CTRL, key);
        window.step();
        window.step();
        let (after, next) = view(&window);
        assert!((after - place).abs() < 1.0, "{key:?}: {place} → {after}");
        assert_eq!(next > scale, closer, "{key:?}");
        assert_eq!(window.ctx.zoom_factor(), interface);
        scale = next;
    }
}

/// Отменили удаление: вернувшаяся пара выделена, и следующая команда работает с ней.
#[test]
fn clips_brought_back_by_undo_are_selected() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.app().document().clip(clip).is_none());
    window.press(Modifiers::CTRL, Key::Z);
    let selected = window.app().state.selection().clips().len();
    assert_eq!(selected, 2, "картинка и её звук");
    assert!(window.app().state.is_clip_selected(clip));
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.app().document().clip(clip).is_none());
}

/// Цвет с одного плана на другой: Ctrl+C, выбрать клип, Ctrl+Alt+V. Место второго плана прежнее.
#[test]
fn effects_travel_by_the_keyboard() {
    let mut window = Window::new();
    let from = window.video(0);
    window.app().state.select_clip(from);
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    let to = window.video(1);
    window.app().state.select_clip(from);
    window
        .app()
        .add_effect_to_selection(crate::model::effects::BuiltInEffect::Correction.into());
    window.settle();
    window.press(Modifiers::CTRL, Key::C);
    window.app().state.select_clip(to);
    window.settle();
    let clip = |window: &Window| {
        let document = window.harness.state().controller.document();
        document.clip(to).unwrap().clone()
    };
    let before = clip(&window);
    window.press(Modifiers::CTRL | Modifiers::ALT, Key::V);
    let after = clip(&window);
    assert_eq!(after.effects().instances().len(), 1);
    assert_eq!(after.start(), before.start());
    assert_eq!(after.style(), before.style());
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(clip(&window), before);
}
