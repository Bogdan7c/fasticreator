//! Щёлкнули и закрыли, а список не записался: окно не уходит молча. Надписи названы здесь словами, как их читает человек.
use super::*;
use crate::app::{asleep::Calls, close::Closing};
use std::{
    fs::{File, Permissions},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::Duration,
};

/// Окно с раскрытой карточкой программы; настройки и список коннекторов — в своей папке.
struct Opened {
    home: TempDir,
    bench: Bench,
}

impl Opened {
    fn new() -> Self {
        let home = TempDir::new("door-closing");
        let file = home.file("workspace.toml");
        std::fs::write(&file, "version = 2\n").unwrap();
        let mut bench = Bench::around(Window::with_settings(SettingsHome::at(file)));
        bench.helper_with([]);
        open_page(&mut bench.window);
        press(&mut bench.window, "Change…");
        Self { home, bench }
    }

    fn settings(&self) -> PathBuf {
        let file = self.home.file("workspace.toml");
        file.parent().unwrap().to_path_buf()
    }

    fn can_write(&self, is_so: bool) {
        let mode = if is_so { 0o700 } else { 0o500 };
        std::fs::set_permissions(self.settings(), Permissions::from_mode(mode)).unwrap();
    }

    /// Просит закрыть и рисует кадры, пока закрытие не решится или не остановится на вопросе.
    fn closes(&mut self) {
        let window = &mut self.bench.window;
        let _asked = window.app().close_is_asked();
        window.settle();
        window.settle();
    }

    fn is_closed(&mut self) -> bool {
        self.bench.window.app().close == CloseState::Complete
    }
}

/// Настоящий щелчок, после которого записи не ждут.
fn press_and_do_not_wait(window: &mut Window, label: &str) {
    let place = window.harness.get_by_label(label).rect().center();
    window.harness.event(egui::Event::PointerMoved(place));
    window.harness.step();
    for pressed in [true, false] {
        window.harness.event(egui::Event::PointerButton {
            pos: place,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        window.harness.step();
    }
}

/// «Export: No» не записалось: закрытие спрашивает, «Stay» оставляет окно, «Close Anyway» закрывает.
#[test]
fn a_taking_that_was_not_written_is_asked_about_before_closing() {
    let mut opened = Opened::new();
    opened.can_write(false);
    press(&mut opened.bench.window, "No");
    opened.can_write(true);
    assert!(
        is_shown(&opened.bench.window, "Not saved"),
        "у строки не сказано"
    );
    opened.closes();
    assert!(!opened.is_closed(), "окно ушло молча");
    assert!(is_shown(&opened.bench.window, "Connections are not saved"));
    press(&mut opened.bench.window, "Stay");
    assert!(!opened.is_closed());
    assert!(!is_shown(&opened.bench.window, "Connections are not saved"));
    opened.closes();
    assert!(!opened.is_closed(), "после «Stay» спрашивают снова");
    press(&mut opened.bench.window, "Close Anyway");
    assert!(opened.is_closed());
}

/// Щёлкнули и закрыли, пока список занят: окно ждёт записи и закрывается само, без вопроса.
#[test]
fn closing_waits_for_the_write_and_then_goes() {
    let mut opened = Opened::new();
    let lock = opened.settings().join("connectors.lock");
    let lock = File::options().write(true).open(lock).unwrap();
    lock.lock().unwrap();
    let window = &mut opened.bench.window;
    press_and_do_not_wait(window, "No");
    let _asked = window.app().close_is_asked();
    window.harness.step();
    assert!(!opened.is_closed(), "запись ещё не кончилась");
    drop(lock);
    let window = &mut opened.bench.window;
    window.settle();
    window.settle();
    assert!(opened.is_closed(), "записано, а окно стоит");
}

/// Свёрнутому окну кадров не дают. Записи, которая затянулась, ждут свой срок и спрашивают; записалась раньше — закрывают сами.
#[test]
fn closing_without_frames_ends_by_itself() {
    for (held_for, ends) in [
        (Duration::from_millis(300), Closing::Done),
        (Duration::from_secs(10), Closing::PersonDecides),
    ] {
        let mut opened = Opened::new();
        let calls = Calls::to(opened.bench.window.app());
        let lock = opened.settings().join("connectors.lock");
        let lock = File::options().write(true).open(lock).unwrap();
        lock.lock().unwrap();
        press_and_do_not_wait(&mut opened.bench.window, "No");
        let holder = std::thread::spawn(move || {
            std::thread::sleep(held_for.min(Duration::from_secs(4)));
            drop(lock);
        });
        let app = opened.bench.window.app();
        assert_eq!(app.close_is_asked(), Closing::Underway);
        let closing = calls.close_until(app, |closing| closing != Closing::Underway);
        assert_eq!(closing, ends);
        holder.join().unwrap();
    }
}
