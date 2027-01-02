//! Кто и когда решает, что микрофон включат: имя программы нарисовано и показано, а последнее слово — у того, кто открывает устройство. Мир здесь меняют посередине, и кадров окну не дают.
use super::*;
use crate::{
    app::{Closing, tests::text_center, voice_recording::tests::said::Talker},
    export::RunEvent,
};
use media_engine::recording::stand::Sulk;

/// В таком окне от плеера остаётся полоска.
const SQUEEZED: egui::Vec2 = vec2(480.0, 200.0);

const TURNS_ON: &str = "Helper: Turning on the microphone…";

impl Studio {
    /// Есть ли эти слова в последнем кадре: на самой картинке, а не в чьих-то полях.
    fn paints(&mut self, words: &str) -> bool {
        let output = self.desk.window().harness.output();
        text_center(&output.shapes, words).is_some()
    }

    /// Просьба, на которую отвечают без кадра: рисовать его здесь некому.
    fn stops_unseen(&self, by: &Client) {
        assert_eq!(by.act("voice.stop", Value::Null).unwrap(), Value::Null);
    }

    fn was_opened(&self) -> bool {
        self.microphone.state().was_opened
    }

    fn reason_of_failure(&self) -> Option<String> {
        match self.last() {
            Some(VoiceRecordingEnd::Failed { refusal }) => refusal.reason.map(String::from),
            _ => None,
        }
    }
}

/// Экспорт кончился в том же кадре, в котором программа попросила микрофон, и занял строку сообщений. Имя стоит на самой плашке записи, и включают микрофон после того кадра, где его нарисовали.
#[test]
fn the_name_is_painted_before_the_microphone_opens() {
    let folder = TempDir::new("voice-over-export");
    // Проект здесь свой, и программа приходит уже к нему.
    let mut window = Window::new();
    window.app().gets_ready_to_export();
    let mut studio = Studio::at(Desk::around(window));
    studio
        .desk
        .app()
        .change_settings(|own| own.voice.seen_within_seconds = 30);
    studio.desk.window().click("Export");
    let app = studio.desk.app();
    app.export_ui.set_output(&folder.file("film.mp4"));
    app.export_ui.accept();
    studio.desk.window().click("Export video");
    studio.desk.app().waits_for_exports();
    studio.desk.window().settle();
    studio.desk.window().press(Modifiers::NONE, Key::Escape);
    assert!(!studio.desk.app().export_ui.is_open());
    let asked = studio.asks_while(|studio| {
        studio.desk.app().fake_exports.send(RunEvent::Finished);
        studio.desk.app().waits_for_exports();
        studio.step();
        let notice = studio.desk.app().state.last_notice.clone().unwrap();
        assert!(notice.contains("Exported"), "{notice}");
        assert!(studio.paints(TURNS_ON), "имени на экране нет");
        assert!(studio.microphone.state().started.is_empty());
        studio.step();
        assert!(studio.was_opened());
    });
    assert_eq!(asked.unwrap(), Value::Null);
    // И дальше, до конца записи, видно, кто слушает.
    studio.microphone.state().phase = RecordingPhase::Recording;
    studio.steps_until(VoiceRecordingStage::Counting);
    studio.step();
    assert!(studio.paints("Helper: The microphone is on"));
}

/// Плеер сжали так, что имя на плашке не помещается. Ждать нечего, и программе сразу называют причину, а не молчат до срока. Раздвинули окно — микрофон включается.
#[test]
fn a_name_that_does_not_fit_is_a_reason_of_its_own() {
    let mut studio = waits_for_sight(30);
    let access = Access::usual(Level::Edit);
    let grants = access.grants_with([Right::Microphone]);
    studio.desk.client = studio.desk.bench.guest(&"W".repeat(60), grants);
    let roomy = studio.desk.window().harness.ctx.viewport_rect().size();
    studio.desk.window().harness.set_size(SQUEEZED);
    studio.desk.window().settle();
    let began = Instant::now();
    assert_eq!(
        studio.desk.refused("voice.record", json!({})),
        reasons::VOICE_NAME_HIDDEN
    );
    assert!(began.elapsed() < Duration::from_secs(20), "ждали срока");
    let notice = studio.desk.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("does not fit"), "{notice}");
    studio.was_never_listened_to();
    studio.desk.window().harness.set_size(roomy);
    studio.desk.window().settle();
    studio.desk.done("voice.record", json!({}));
    assert!(studio.microphone.is_microphone_open());
}

/// Кадры идут и показаны, имя нарисовано, а сверху лежит меню. Такой кадр ничего не доказывает, и причину называют ту, что есть: окно на месте, его заняли.
#[test]
fn a_covered_name_does_not_open_the_microphone() {
    let mut studio = waits_for_sight(1);
    studio.desk.app().stand_screen.covers_the_name = true;
    let refusal = studio.desk.refusal("voice.record", json!({}));
    assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
    assert_eq!(refusal.details["doing"], json!("question"));
    studio.was_never_listened_to();
    studio.desk.app().stand_screen.covers_the_name = false;
    studio.desk.done("voice.record", json!({}));
    assert!(studio.was_opened());
}

/// Кадр с именем нарисован, пока система говорит, что окно закрыто другими (`system_says` рисует его сам). Очередь показа его приняла и закончила, а человек его не видел: ждут кадра, который нарисуют уже перед ним.
#[test]
fn a_frame_drawn_behind_other_windows_proves_nothing() {
    let mut studio = waits_for_sight(30);
    let asked = studio.asks_while(|studio| {
        studio.step();
        // Единственный кадр на виду до экрана не дошёл.
        studio.desk.app().stand_screen.fate = FrameFate::Dropped;
        studio.system_says(false, true);
        studio.desk.app().stand_screen.fate = FrameFate::Completed;
        studio.system_says(false, false);
        assert!(studio.microphone.state().started.is_empty());
        studio.step();
        assert!(studio.was_opened());
    });
    assert_eq!(asked.unwrap(), Value::Null);
}

/// Драйвер не говорит, что стало с кадром. Это не «окно скрыто»: причина своя, её слышит и человек, а рукой он пишет как обычно.
#[test]
fn a_driver_that_confirms_nothing_is_named() {
    let mut studio = Studio::new();
    studio.desk.app().stand_screen.confirms = false;
    assert_eq!(
        studio.desk.refused("voice.record", json!({})),
        reasons::WINDOW_UNCONFIRMED
    );
    let notice = studio.desk.app().state.last_notice.clone().unwrap();
    assert!(
        notice.contains("Helper") && notice.contains("video driver"),
        "{notice}"
    );
    studio.was_never_listened_to();
    studio.desk.window().press(Modifiers::NONE, Key::R);
    assert!(studio.microphone.is_microphone_open());
}

/// Подпись отправлена, а остановку программа прислала вторым соединением раньше, чем окно узнало о показе. Микрофон не включают вовсе.
#[test]
fn a_stop_wins_over_the_sign_that_is_on_its_way() {
    let mut studio = waits_for_sight(30);
    let second = studio.desk.bench.same_helper();
    let asked = studio.asks_while(|studio| {
        studio.step();
        studio.stops_unseen(&second);
        studio.step();
    });
    assert_eq!(asked.unwrap(), Value::Null);
    assert!(studio.microphone.state().started.is_empty());
    assert_eq!(studio.last(), Some(VoiceRecordingEnd::Cancelled));
    assert_eq!(studio.stage(), VoiceRecordingStage::Idle);
}

/// Обе просьбы пришли, пока окно кадров не рисовало: сперва записать, потом остановить. Разбирают их подряд, и до микрофона дело не доходит.
#[test]
fn a_stop_that_waits_behind_the_wish_wins_too() {
    let mut studio = waits_for_sight(30);
    let second = studio.desk.bench.same_helper();
    let asked = studio.asks_while(|studio| {
        let errands = studio.desk.app().errands.clone();
        std::thread::scope(|scope| {
            let stopping = scope.spawn(|| second.act("voice.stop", Value::Null));
            let until = Instant::now() + PATIENCE;
            while errands.waiting() < 2 {
                assert!(Instant::now() < until, "остановка не дошла");
                std::thread::sleep(Duration::from_millis(1));
            }
            for _ in 0..3 {
                studio.step();
            }
            assert_eq!(stopping.join().unwrap().unwrap(), Value::Null);
        });
    });
    assert_eq!(asked.unwrap(), Value::Null);
    assert!(studio.microphone.state().started.is_empty());
    assert_eq!(studio.last(), Some(VoiceRecordingEnd::Cancelled));
}

/// Что случилось, пока диск заводил файл.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meanwhile {
    Nothing,
    Stopped,
    RightTaken,
    TooLong,
}

/// Окно уже всё проверило, а диск задумался. За это время программа передумала, право у неё отобрали или показ устарел. Решает тот, кто открывает устройство, в последний миг и без кадра окна.
#[test]
fn the_last_word_belongs_to_the_one_who_opens_the_device() {
    use Meanwhile::{Nothing, RightTaken, Stopped, TooLong};
    for meanwhile in [Nothing, Stopped, RightTaken, TooLong] {
        let mut studio = waits_for_sight(if meanwhile == TooLong { 1 } else { 30 });
        let second = studio.desk.bench.same_helper();
        studio.microphone.state().is_disk_stuck = true;
        studio.desk.done("voice.record", json!({}));
        assert!(!studio.microphone.is_microphone_open() && !studio.was_opened());
        match meanwhile {
            Nothing => {}
            Stopped => studio.stops_unseen(&second),
            RightTaken => studio.take_microphone_away(),
            TooLong => std::thread::sleep(Duration::from_millis(1100)),
        }
        studio.microphone.state().is_disk_stuck = false;
        let is_open = studio.microphone.is_microphone_open();
        assert_eq!(is_open, meanwhile == Nothing, "{meanwhile:?}");
        assert_eq!(studio.was_opened(), is_open, "{meanwhile:?}");
        if is_open {
            continue;
        }
        studio.steps_until(VoiceRecordingStage::Idle);
        assert!(!studio.was_opened(), "{meanwhile:?}");
        assert_eq!(studio.takes(), 0);
        if meanwhile == TooLong {
            let reason = studio.reason_of_failure();
            assert_eq!(reason.as_deref(), Some(reasons::VOICE_TOO_LATE));
            let notice = studio.desk.app().state.last_notice.clone().unwrap();
            assert!(notice.contains("stayed off"), "{notice}");
        } else {
            let last = studio.last();
            assert_eq!(last, Some(VoiceRecordingEnd::Cancelled), "{meanwhile:?}");
        }
    }
}

/// Окно свернули посреди записи, кадров у него нет, а программа говорит «стоп». Ответ приходит, когда микрофон уже закрыт, и чтение говорит то же. Дубль встаёт с первым кадром, один раз и одним
/// шагом отмены.
#[test]
fn a_stop_closes_the_microphone_without_a_frame() {
    let mut studio = Studio::new();
    let second = studio.desk.bench.same_helper();
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    studio.will_give(6.0);
    assert!(
        studio
            .desk
            .client
            .voice_recording()
            .unwrap()
            .is_microphone_open
    );
    studio.stops_unseen(&second);
    assert!(!studio.microphone.is_microphone_open());
    let told = studio.desk.client.voice_recording().unwrap();
    assert_eq!(told.stage, VoiceRecordingStage::Saving);
    assert!(!told.is_microphone_open);
    assert_eq!(studio.takes(), 0, "кадра ещё не было");

    studio.steps_until(VoiceRecordingStage::Idle);
    assert!(matches!(
        studio.last(),
        Some(VoiceRecordingEnd::Placed {
            interrupted: None,
            ..
        })
    ));
    assert_eq!(studio.takes(), 1);
    assert!(!studio.desk.app().state.player.is_playing());
    studio.desk.window().press(Modifiers::CTRL, Key::Z);
    assert_eq!(studio.takes(), 0, "дубль — один шаг");
    // Останавливать больше нечего, и ответ от этого не портится.
    studio.desk.done("voice.stop", Value::Null);
}

/// Микрофон открылся, а кадров окну больше не дали: ни отсчёта, ни записи оно не показало. Программа при этом слушала по-настоящему. Остановила — сказанное после отсчёта стоит на монтаже, и чтение
/// говорит «сохраняется», а не «отменено». Отобрали право — оно лежит в папке записей. Не сказали ничего — нет ни дубля, ни файла.
#[test]
fn what_a_program_heard_without_a_frame_is_never_cancelled() {
    for (countdown, said, by_right) in [
        (0, 2500, false),
        (1, 3500, false),
        (0, 2500, true),
        (1, 600, false),
    ] {
        let note = format!("отсчёт {countdown}, прозвучало {said}, право {by_right}");
        let mut studio = Studio::new();
        let second = studio.desk.bench.same_helper();
        let mut talker = Talker::at(studio.desk.app(), countdown);
        // Пока просьбу исполняют, кадры ещё есть: устройство открывается только после них.
        talker.stand.sulks(Sulk::Opening { is_heard: false });
        studio.desk.done("voice.record", json!({}));
        talker.stand.sulks(Sulk::Nowhere);
        talker.is_heard();
        assert!(talker.says(said));
        let is_spoken = said > countdown as usize * 1000;
        if by_right {
            studio.take_microphone_away();
            let until = Instant::now() + PATIENCE;
            while talker.stand.is_open() {
                assert!(Instant::now() < until, "{note}: всё ещё слушают");
                std::thread::sleep(Duration::from_millis(1));
            }
        } else {
            studio.stops_unseen(&second);
            assert!(!talker.stand.is_open(), "{note}");
            let told = second.voice_recording().unwrap();
            let stage = if is_spoken {
                VoiceRecordingStage::Saving
            } else {
                VoiceRecordingStage::Idle
            };
            assert_eq!(
                (told.stage, told.is_microphone_open),
                (stage, false),
                "{note}"
            );
        }
        studio.steps_until(VoiceRecordingStage::Idle);
        let last = studio.last();
        let is_as_promised = match &last {
            Some(VoiceRecordingEnd::Placed { interrupted, .. }) => {
                is_spoken && !by_right && interrupted.is_none()
            }
            Some(VoiceRecordingEnd::Failed { .. }) => by_right,
            Some(VoiceRecordingEnd::Cancelled) => !is_spoken,
            _ => false,
        };
        assert!(is_as_promised, "{note}: {last:?}");
        assert_eq!(
            studio.takes(),
            usize::from(is_spoken && !by_right),
            "{note}"
        );
        let folders = studio.desk.app().voice_folders().unwrap();
        assert!(
            talker
                .missing(std::slice::from_ref(&folders.usual))
                .is_empty(),
            "{note}"
        );
        // Ненужный файл убирает сама запись, и кадра для этого тоже не нужно.
        let is_sound =
            |file: &std::fs::DirEntry| file.path().extension().is_some_and(|end| end == "wav");
        let files = || {
            let files = std::fs::read_dir(&folders.usual).unwrap();
            files.filter(|own| is_sound(own.as_ref().unwrap())).count()
        };
        let until = Instant::now() + PATIENCE;
        while files() != usize::from(is_spoken) {
            assert!(Instant::now() < until, "{note}: файлов {}", files());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Запись человека программа не останавливает ни кадром, ни без него.
#[test]
fn a_stop_never_touches_the_recording_of_the_person() {
    let mut studio = Studio::new();
    studio.desk.window().press(Modifiers::NONE, Key::R);
    studio.counts_down();
    let refusal = studio.desk.refusal("voice.stop", Value::Null);
    assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
    assert!(studio.microphone.is_microphone_open());
    assert_eq!(studio.stage(), VoiceRecordingStage::Recording);
}

/// Свёрнутое окно закрывают, пока программа пишет голос. Микрофон закрыт раньше, чем дошло до вопросов, а сказанное уже на монтаже.
#[test]
fn closing_a_minimized_window_closes_the_microphone() {
    let mut studio = Studio::new();
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    studio.will_give(6.0);
    let closing = studio.desk.app().close_is_asked();
    assert_eq!(closing, Closing::PersonDecides, "проект не сохранён");
    assert!(!studio.microphone.is_microphone_open());
    assert_eq!(studio.takes(), 1);
}
