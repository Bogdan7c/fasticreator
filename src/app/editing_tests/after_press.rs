//! Правило свёрнутого окна: кадр, принявший нажатие, может оказаться последним.
//!
//! Свёрнутому окну стенд после нажатия кадров сам не даёт; проверке, которой они нужны, — открыть меню и щёлкнуть дальше — приходится их просить. Такие кадры обязаны быть пустыми: ничего
//! не заказать, не отменить, не поправить и не записать в настройки. Тогда всё равно, нарисованы они или окно уже свернули.

use crate::{app::EditorApp, workspace::settings::WorkspaceSettings};
use egui::{Event, Ui};
use std::{cell::Cell, rc::Rc, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Watch {
    /// Окно не сворачивают.
    #[default]
    Off,
    /// Сворачивают, а нажатия ещё не было: кадры делают что хотят.
    Waiting,
    /// Нажатие принято: до нового ввода кадры пусты.
    Pressed,
}

/// Одна на окно и его замыкание кадра.
#[derive(Clone, Default)]
pub struct AfterPress {
    watch: Rc<Cell<Watch>>,
    /// Намерение из числа тех, чью правку по `docs/core/pump.md` кладёт само окно.
    is_edit_expected: Rc<Cell<bool>>,
}

impl AfterPress {
    /// Окно с этих пор сворачивают.
    pub fn watch(&self) {
        self.watch.set(Watch::Waiting);
    }

    /// Правку этого намерения кладёт само окно, как только узнает ответ: просить кадры после нажатия всё так же нельзя.
    pub fn expect_edit(&self) {
        self.is_edit_expected.set(true);
    }

    /// Окно больше не сворачивают.
    pub fn stop(&self) {
        self.watch.set(Watch::Off);
    }

    /// Окно развернули после ожидания: про эти кадры спрашивает уже счёт просьб.
    pub fn restored(&self) {
        if self.watch.get() == Watch::Pressed {
            self.watch.set(Watch::Waiting);
        }
    }

    /// Рисует кадр окна и проверяет его, если нажатие уже позади.
    pub fn draw(&self, ui: &mut Ui, app: &mut EditorApp) {
        let (is_press, is_input) = ui.input(|input| {
            let press = input.events.iter().any(is_press);
            let idle = input.events.iter().all(is_idle);
            (press, !idle)
        });
        let is_checked = self.watch.get() == Watch::Pressed && !is_input;
        let before = is_checked.then(|| Seen::of(app));
        app.compose(ui);
        if let Some(Seen {
            asked,
            stops,
            edited,
            settings,
        }) = before
        {
            let ordered = app.controller.asked_after(asked);
            let ordered: Vec<_> = ordered.iter().filter(|name| !is_for_show(name)).collect();
            assert!(
                ordered.is_empty(),
                "кадр после нажатия ещё что-то заказал, а у свёрнутого окна его нет: {ordered:?}"
            );
            assert!(
                self.is_edit_expected.get() || versions(app) == edited,
                "кадр после нажатия ещё что-то поправил, а у свёрнутого окна его нет"
            );
            assert_eq!(
                app.controller.stops_asked(),
                stops,
                "кадр после нажатия ещё что-то отменил, а у свёрнутого окна его нет"
            );
            assert!(
                *app.workspace.home().now() == *settings,
                "кадр после нажатия ещё что-то записал в настройки, а у свёрнутого окна его нет"
            );
        }
        if is_press && self.watch.get() != Watch::Off {
            self.watch.set(Watch::Pressed);
        }
    }
}

/// Действие, которое окно принимает: отпущенная кнопка мыши, нажатая клавиша или прокрутка колеса.
const fn is_press(event: &Event) -> bool {
    matches!(
        event,
        Event::PointerButton { pressed: false, .. }
            | Event::Key { pressed: true, .. }
            | Event::MouseWheel { .. }
    )
}

/// То, что за новым нажатием приходит само и ничего от человека не несёт.
const fn is_idle(event: &Event) -> bool {
    matches!(
        event,
        Event::ModifiersChanged(_) | Event::Key { pressed: false, .. }
    )
}

/// Просьбы, которые нужны только тому, что окно само и показывает: нет окна — не нужны и они. Обе названы в `docs/core/pump.md`.
fn is_for_show(action: &str) -> bool {
    // Числа страницы настроек о форматах этого компьютера и поиск незаконченных записей для вопроса о них.
    matches!(action, "cache.measure" | "voice.find_unfinished")
}

/// Что было перед кадром: по разнице видно, что он что-то сделал.
struct Seen {
    asked: u64,
    stops: u64,
    edited: (String, u64),
    settings: Arc<WorkspaceSettings>,
}

impl Seen {
    fn of(app: &EditorApp) -> Self {
        Self {
            asked: app.controller.asked_times(),
            stops: app.controller.stops_asked(),
            edited: versions(app),
            settings: app.workspace.home().now(),
        }
    }
}

/// Версии ветки и всей работы: по ним видно, что кадр что-то поправил.
fn versions(app: &EditorApp) -> (String, u64) {
    let controller = &app.controller;
    let revision = format!("{:?}", controller.revision());
    (revision, controller.seen_work())
}
