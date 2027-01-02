//! Чужая программа и живое окно: видит, что в нём открыто, выбрано и играет, и просит указать, пустить, остановить. Всё идёт
//! настоящей дорогой: отдельное подключение по локальному каналу, порт окна, кадр окна, та же функция, что у руки человека.
//!
//! | Модуль | О чём проверки |
//! | --- | --- |
//! | `controls` | Где стоит управление, которым делают действие, и подсветка этого управления |
//! | `pointing` | Подсветка и подпись: выбранного человеком они не меняют, а по Show выбирает он сам |
//! | `places` | Другое место: советует программа, переходит человек; просьба о месте, из которого он ушёл |
//! | `playing` | Показ: пустить, остановить, встать на время, проба без пауз |
//! | `hand` | Рука важнее: жест, обрезка, набор, вопрос, запись голоса и движения, и нажатое раньше просьбы |
//! | `news` | Чтение без кадров, новости и их предел |
//! | `screen` | Принято, посчитано и показано порознь; измерители громкости те же, что у человека |
//! | `voice` | Запись голоса по просьбе программы |
//! | `variants` | Подсветка рядом с работой веток: отметки, панель «Take changes», меню |
mod controls;
#[cfg(unix)]
#[path = "../../../tests/service/dialogs.rs"]
mod dialogs;
mod hand;
mod news;
mod places;
mod playing;
mod pointing;
mod screen;
mod variants;
mod voice;

use super::super::{
    EditorApp,
    door_tests::Bench,
    editing_tests::{Window, seconds},
};
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{ids::ClipId, project::TrackKind},
};
use client::{Client, Error};
use egui_kittest::kittest::Queryable as _;
use protocol::{
    Decision, Grant, ObjectId, Right, Scope,
    window::{PointTarget, WindowState},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Окно с дверью и программа, которой можно править и управлять показом.
struct Desk {
    bench: Bench,
    client: Client,
}

impl Desk {
    /// Видео со звуком, разрезанное на 4-й секунде: два клипа картинки и два звука. Ничего не выбрано, плейхед в начале.
    fn new() -> Self {
        let mut window = Window::new();
        window.seek(4.0);
        window.press(egui::Modifiers::CTRL, egui::Key::B);
        window.app().state.select_nothing();
        window.seek(0.0);
        Self::around(window)
    }

    fn around(window: Window) -> Self {
        let mut bench = Bench::around(window);
        let client = bench.helper();
        Self { bench, client }
    }

    fn app(&mut self) -> &mut EditorApp {
        self.bench.window.app()
    }

    fn window(&mut self) -> &mut Window {
        &mut self.bench.window
    }

    fn run(&mut self, command: EditorCommand) {
        let app = self.app();
        app.apply_actions(vec![EditorAction::Command(command)]);
        self.window().settle();
    }

    fn act(&mut self, action: &str, input: Value) -> Result<Value, Error> {
        self.bench.act(&self.client, action, input)
    }

    /// Просьба уже стоит в очереди, а кадра ещё не было: `meanwhile` — что случилось в этот миг.
    fn queued<T: Send>(
        &mut self,
        ask: impl FnOnce(Client) -> T + Send,
        meanwhile: impl FnOnce(&mut Self),
    ) -> T {
        let errands = self.app().errands.clone();
        let client = self.client.clone();
        std::thread::scope(|scope| {
            let asking = scope.spawn(|| ask(client));
            let until = Instant::now() + PATIENCE;
            while errands.waiting() == 0 {
                assert!(Instant::now() < until, "просьба не дошла");
                std::thread::sleep(Duration::from_millis(1));
            }
            meanwhile(self);
            self.window().settle();
            asking.join().unwrap()
        })
    }

    /// Просьба, которую обязаны исполнить.
    fn done(&mut self, action: &str, input: Value) {
        let done = self.act(action, input.clone());
        assert_eq!(done.unwrap(), Value::Null, "{action} {input}");
    }

    /// Имя причины отказа.
    fn refused(&mut self, action: &str, input: Value) -> String {
        let refusal = self.refusal(action, input);
        refusal.reason.map(String::from).unwrap_or_default()
    }

    fn refusal(&mut self, action: &str, input: Value) -> protocol::Refusal {
        let error = self.act(action, input.clone()).unwrap_err();
        let refusal = error.refusal().cloned();
        refusal.unwrap_or_else(|| panic!("{action} {input}: {error}"))
    }

    /// Снимок глазами программы. Окно при этом не рисует: чтение его не ждёт.
    fn state(&self) -> WindowState {
        self.client.window().unwrap()
    }

    /// Указывает на это, и окно успевает нарисовать подпись.
    fn point(&mut self, at: Value, why: &str) {
        self.done("window.point_at", json!({ "at": at, "why": why }));
        self.window().settle();
    }

    /// Есть ли на экране такая кнопка или место.
    fn is_shown(&self, label: &str) -> bool {
        let harness = &self.bench.window.harness;
        harness.query_all_by_label(label).next().is_some()
    }

    /// Есть ли на экране подпись с такими словами.
    fn reads(&self, words: &str) -> bool {
        let harness = &self.bench.window.harness;
        harness.query_all_by_label_contains(words).next().is_some()
    }

    /// Рисует кадр за кадром, пока это не случится.
    fn until(&mut self, late: &str, is_done: impl Fn(&mut Self) -> bool) {
        let until = Instant::now() + PATIENCE;
        while !is_done(self) {
            assert!(Instant::now() < until, "{late}");
            self.window().harness.step();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn video(&mut self, index: usize) -> ClipId {
        self.window().video(index)
    }

    fn count(&self, kind: TrackKind) -> usize {
        self.bench.window.clips(kind).len()
    }
}

/// Всё, что в окне выбрано, открыто и показано, кроме идущего само: показа и гаснущего сообщения. К этому относятся клавиши человека.
fn everything_but_time(app: &EditorApp) -> Vec<String> {
    let mut state = app.state.clone();
    state.notify("");
    state.player = Default::default();
    state.pointing = Default::default();
    // Что из выбранного нарисовано, решает место показа: увели курсор с клипа — его маски на кадре нет. Два начала кадра это забывают.
    state.begin_frame();
    state.begin_frame();
    let all = format!("{state:#?} {:#?}", app.controller.view());
    all.lines().map(str::to_owned).collect()
}

fn clip(id: ClipId) -> ObjectId {
    ObjectId::Clip(id.value())
}

fn grant(right: Right) -> Grant {
    Grant {
        right,
        decision: Decision::Allow,
        scope: Scope::default(),
    }
}

/// Снимок без счётчика: им рука и просьба различаться вправе.
fn uncounted(state: WindowState) -> WindowState {
    WindowState {
        version: 0,
        ..state
    }
}
