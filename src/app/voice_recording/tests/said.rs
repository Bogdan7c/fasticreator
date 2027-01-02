//! Сказанное цело. Под окном здесь настоящий движок записи: подставные только звук и беды диска, поэтому о каждом отсчёте известно, в каком он файле.
use crate::{
    app::{
        Closing, EditorApp,
        asleep::Calls,
        close::tests::{closes_unseen, opened, opened_again},
        editing_tests::{PATIENCE, Window, seconds},
    },
    model::project::{Clip, TrackKind},
    project_file::load_document,
    test_support::TempDir,
    ui::notices,
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::recording::{
    MicrophoneSign, holder_dies,
    stand::{StandMicrophone, Sulk, Then, samples_in},
};
use media_engine::time::MediaTime;
use std::{
    collections::BTreeSet,
    path::PathBuf,
    time::{Duration, Instant},
};

/// Столько здесь ждут молчащий диск.
const PATIENT_FOR: Duration = Duration::from_millis(200);

/// Говорящий: сколько сказал после отсчёта, столько и обязано остаться.
pub(in crate::app) struct Talker {
    pub stand: StandMicrophone,
    /// Отсчётов от открытия микрофона до конца отсчёта.
    lead_in: usize,
    /// Номера всего сказанного.
    pub said: BTreeSet<usize>,
    /// То из него, что он согласился потерять.
    pub let_go: BTreeSet<usize>,
}

impl Talker {
    /// Ставит окну настоящий движок записи. Отсчёт — столько секунд.
    pub fn at(app: &mut EditorApp, countdown: u32) -> Self {
        let stand = StandMicrophone::hurried(PATIENT_FOR);
        app.microphone = Box::new(stand.clone());
        app.change_settings(|own| own.voice.countdown_seconds = countdown);
        Self {
            stand,
            lead_in: countdown as usize * 1000,
            said: BTreeSet::new(),
            let_go: BTreeSet::new(),
        }
    }

    /// Говорит столько тысячных секунды. `false` — его не слушают.
    pub fn says(&mut self, samples: usize) -> bool {
        let Some((numbers, before)) = self.stand.says(samples) else {
            return false;
        };
        let counted = self.lead_in.saturating_sub(before);
        self.said.extend(numbers.skip(counted));
        true
    }

    /// Ждёт открытого микрофона. Кадров окну при этом не дают.
    pub fn is_heard(&self) {
        let until = Instant::now() + PATIENCE;
        while !self.stand.is_open() {
            assert!(Instant::now() < until, "микрофон так и не открылся");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Чего из сказанного нет ни в одном файле этих папок.
    pub fn missing(&self, folders: &[PathBuf]) -> Vec<usize> {
        let entries = folders.iter().filter_map(|own| std::fs::read_dir(own).ok());
        let files = entries.flatten().map(|entry| entry.unwrap().path());
        let sounds = files.filter(|path| path.extension().is_some_and(|end| end == "wav"));
        let found: BTreeSet<usize> = sounds.flat_map(|path| samples_in(&path)).collect();
        self.said.difference(&found).copied().collect()
    }
}

impl Drop for Talker {
    fn drop(&mut self) {
        // Повисшие потоки держали бы проверку до конца.
        self.stand.disk.change(|own| own.hangs = false);
        self.stand.sulks(Sulk::Nowhere);
    }
}

/// Окно с проектом в файле и говорящий перед ним.
pub(super) struct Stage {
    pub(super) window: Window,
    /// Чем будят цикл событий, пока кадров нет: по часам за закрытием не следит никто.
    pub(super) calls: Calls,
    pub(super) film: PathBuf,
    pub(super) talker: Talker,
    folder: TempDir,
}

impl Stage {
    pub(super) fn new(name: &str, countdown: u32) -> Self {
        let folder = TempDir::new(name);
        let window = opened(&folder);
        Self::around(window, folder, countdown)
    }

    /// Программы не стало, и её запустили снова с тем же проектом.
    pub(super) fn dies_and_starts_again(mut self) -> Self {
        let folders = self.folders();
        let Self {
            window,
            talker,
            folder,
            ..
        } = self;
        drop((window, talker));
        folders.iter().for_each(|own| holder_dies(own));
        let window = opened_again(&folder);
        Self::around(window, folder, 0)
    }

    fn around(
        (mut window, film, calls): (Window, PathBuf, Calls),
        folder: TempDir,
        countdown: u32,
    ) -> Self {
        let app = window.app();
        app.data_folder = Some(folder.file("personal"));
        let talker = Talker::at(app, countdown);
        talker.stand.calls(calls.bell());
        Self {
            window,
            calls,
            film,
            talker,
            folder,
        }
    }

    /// Папка записей проекта и запасная.
    pub(super) fn folders(&mut self) -> Vec<PathBuf> {
        let folders = self.window.app().voice_folders().unwrap();
        [Some(folders.usual), folders.rescued]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Человек нажал запись, и с тех пор окну не дали ни одного кадра.
    pub(super) fn starts_unseen(&mut self) {
        // Нажатие рисует кадры: устройство открывается только после них.
        self.talker.stand.sulks(Sulk::Opening { is_heard: false });
        self.window.press(Modifiers::NONE, Key::R);
        self.talker.stand.sulks(Sulk::Nowhere);
        self.talker.is_heard();
    }

    pub(super) fn voices_in_file(&self) -> Vec<(f64, f64)> {
        let document = load_document(&self.film).unwrap().document;
        let clips = document
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Audio);
        let clips = clips.flat_map(|track| track.clips());
        let voices = clips.filter(|clip| clip.name().starts_with("Voice"));
        voices
            .map(|clip| (clip.start().as_secs_f64(), clip.end().as_secs_f64()))
            .collect()
    }

    pub(super) fn all_is_kept(&mut self) {
        let folders = self.folders();
        let missing = self.talker.missing(&folders);
        assert!(missing.is_empty(), "пропало {}", missing.len());
    }
}

pub(super) fn voices(window: &Window) -> Vec<Clip> {
    let clips = window.clips(TrackKind::Audio).into_iter();
    clips
        .filter(|clip| clip.name().starts_with("Voice"))
        .cloned()
        .collect()
}

/// Микрофон открылся, а кадров окну больше не дали: ни отсчёта, ни записи оно не показало. Говорили, и окно закрыли. Сказанное после отсчёта стоит в проекте; не сказали ничего — нет и файла.
#[test]
fn what_was_said_without_a_single_frame_is_a_take() {
    for (countdown, said) in [(0, 2500), (1, 3500), (1, 800)] {
        let note = format!("отсчёт {countdown}, прозвучало {said}");
        let mut stage = Stage::new("voice-unseen", countdown);
        stage.starts_unseen();
        assert!(stage.talker.says(said));
        let app = stage.window.app();
        assert_ne!(app.close_is_asked(), Closing::PersonDecides, "{note}");
        closes_unseen(app, &stage.calls);
        stage.all_is_kept();
        let spoken = said as f64 / 1000.0 - f64::from(countdown);
        if spoken <= 0.0 {
            assert!(stage.voices_in_file().is_empty(), "{note}");
            let usual = stage.folders().remove(0);
            assert!(std::fs::read_dir(usual).unwrap().next().is_none(), "{note}");
            continue;
        }
        let voices = stage.voices_in_file();
        let [(from, to)] = voices[..] else {
            panic!("{note}: {voices:?}");
        };
        assert_eq!(from, 0.0, "{note}");
        assert!((to - spoken).abs() < 0.05, "{note}: {to}");
    }
}

/// Кадр дали, когда человек уже давно говорит. Дубль начинается с первого его слова, а монтаж под него не пускают: начало речи ушло бы за край клипа.
#[test]
fn a_frame_that_came_late_does_not_cut_the_beginning_off() {
    let mut stage = Stage::new("voice-late", 0);
    stage.starts_unseen();
    stage.talker.says(1000);
    std::thread::sleep(Duration::from_millis(1000));
    for _ in 0..3 {
        stage.window.harness.step();
    }
    assert!(!stage.window.app().state.player.is_playing());
    stage.talker.says(1500);
    stage.window.press(Modifiers::NONE, Key::R);
    stage
        .window
        .wait_until("дубля", |window| !voices(window).is_empty());
    let voices = voices(&stage.window);
    assert_eq!((voices.len(), voices[0].start()), (1, seconds(0.0)));
    let cut = voices[0].source_start().as_secs_f64();
    assert!(cut < 0.000_1, "начало речи ушло за край: {cut}");
    let length = voices[0].end().as_secs_f64();
    assert!((length - 2.5).abs() < 0.1, "{length}");
    stage.all_is_kept();
}

/// Слово короче кадра: клипа из него не выйдет, но и пропасть оно не вправе. Файл остаётся, и человек знает где.
#[test]
fn a_word_shorter_than_a_frame_stays_in_the_folder() {
    let mut stage = Stage::new("voice-short", 0);
    stage.starts_unseen();
    stage.talker.says(5);
    stage.window.press(Modifiers::NONE, Key::R);
    stage.window.wait_until("конца", |window| {
        let app = window.app();
        app.voice.is_none() && app.leaving_voices.is_empty()
    });
    let notice = stage.window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("shorter than one frame"), "{notice}");
    assert!(voices(&stage.window).is_empty());
    stage.all_is_kept();
}

/// Диск проекта замолчал, и окно закрывают. Сказанное ложится в папку спасённых, и окно уходит само: спрашивать не о чем.
#[test]
fn a_silent_disk_is_left_for_the_spare_folder_before_the_window_closes() {
    let mut stage = Stage::new("voice-spare", 0);
    stage.starts_unseen();
    stage.talker.says(1200);
    let usual = stage.folders().remove(0);
    stage.talker.stand.disk.change(|own| {
        own.hangs = true;
        own.hangs_in = Some(usual);
    });
    stage.talker.says(1300);
    let app = stage.window.app();
    assert_eq!(app.close_is_asked(), Closing::Underway);
    closes_unseen(app, &stage.calls);
    stage.all_is_kept();
    assert!(!stage.voices_in_file().is_empty());
}

/// Молчат оба диска. Окно остаётся и говорит, сколько речи ещё в памяти. Остался человек — диск ответил, и дубль на месте; ждать не захотел — окно закрылось, и это его решение.
#[test]
fn a_window_never_takes_the_voice_away_by_itself() {
    for closes in [false, true] {
        let mut stage = Stage::new("voice-held", 0);
        stage.starts_unseen();
        stage.talker.stand.disk.change(|own| own.hangs = true);
        stage.talker.says(7000);
        let app = stage.window.app();
        assert_eq!(app.close_is_asked(), Closing::Underway);
        stage.calls.close_up_to(app, Closing::PersonDecides);
        std::thread::sleep(PATIENT_FOR * 4);
        assert_eq!(
            app.follow_closing(),
            Closing::PersonDecides,
            "закрылось само"
        );
        stage.window.settle();
        let harness = &stage.window.harness;
        harness.get_by_label_contains("7 s of it are not on the disk yet");
        if closes {
            stage.window.click(notices::WORKS_CLOSE_STOP);
            closes_unseen(stage.window.app(), &stage.calls);
            continue;
        }
        stage.talker.stand.disk.change(|own| own.hangs = false);
        closes_unseen(stage.window.app(), &stage.calls);
        stage.all_is_kept();
        let voices = stage.voices_in_file();
        assert!(
            matches!(voices[..], [(_, to)] if (to - 7.0).abs() < 0.05),
            "{voices:?}"
        );
    }
}

/// Компьютер выключают, а диск проекта молчит. Ждать системе некогда: голос ложится в запасную папку раньше, чем программы не станет.
#[test]
fn the_end_of_the_system_session_saves_the_voice_elsewhere() {
    let mut stage = Stage::new("voice-shutdown", 0);
    // Терпение здесь настоящее, десять секунд: столько система не ждёт.
    let stand = StandMicrophone::default();
    stage.window.app().microphone = Box::new(stand.clone());
    stage.talker.stand = stand;
    stage.starts_unseen();
    stage.talker.says(1500);
    let usual = stage.folders().remove(0);
    stage.talker.stand.disk.change(|own| {
        own.hangs = true;
        own.hangs_in = Some(usual);
    });
    stage.talker.says(1500);
    let _ = stage.window.app().end_by_system();
    stage.all_is_kept();
}

/// Система замолчала об устройстве: не открывает его или открыла и повисла на просьбе слушать. Запись кончается в срок. Слушает ли устройство, не знает никто, и знак говорит так и есть, а следующая
/// запись идёт как обычно: система даёт открыть устройство ещё раз. Не даёт — сказано почему. Ответила о прежнем — знак гаснет.
#[test]
fn a_microphone_that_does_not_answer_is_named_and_hinders_nobody() {
    for how in [Sulk::Opening { is_heard: false }, Sulk::Starting] {
        let mut stage = Stage::new("voice-device", 0);
        let app = stage.window.app();
        app.change_settings(|own| own.voice.microphone_answers_within_seconds = 2);
        stage.talker.stand.sulks(how);
        stage.window.press(Modifiers::NONE, Key::R);
        stage
            .window
            .wait_until("срока", |window| window.app().voice.is_none());
        let app = stage.window.app();
        let notice = app.state.last_notice.clone().unwrap();
        assert!(notice.contains("does not answer"), "{notice}");
        assert_eq!(app.microphone(), MicrophoneSign::DoesNotAnswer, "{how:?}");
        assert!(app.window_title().contains("Microphone does not answer"));
        stage.talker.stand.answers_only_anew();
        stage.window.press(Modifiers::NONE, Key::R);
        stage.talker.is_heard();
        assert_eq!(stage.window.app().microphone(), MicrophoneSign::On);
        assert!(stage.talker.says(1000));
        stage.window.press(Modifiers::NONE, Key::R);
        stage
            .window
            .wait_until("дубля", |window| !voices(window).is_empty());
        stage.all_is_kept();
        stage.window.wait_until("конца второй", |window| {
            window.app().leaving_voices.len() == 1
        });
        let app = stage.window.app();
        assert_eq!(app.microphone(), MicrophoneSign::DoesNotAnswer);
        stage.talker.stand.sulks(Sulk::Nowhere);
        stage.window.wait_until("конца", |window| {
            window.app().leaving_voices.is_empty()
        });
        assert_eq!(stage.window.app().microphone(), MicrophoneSign::Off);
    }
}

/// Запись кончена и стоит на монтаже, а система устройства не отпускает. Пока не вышел срок, оно ещё закрывается, и вторую рядом не начать. Вышел — ждать больше нечего, а второго открытия система может
/// и не дать: тогда причина названа.
#[test]
fn a_microphone_that_never_lets_go_keeps_its_sign_but_not_the_words() {
    let mut stage = Stage::new("voice-never", 0);
    stage
        .talker
        .stand
        .waits_for_the_device(Duration::from_millis(1500));
    stage.window.app().microphone = Box::new(stage.talker.stand.clone());
    stage.starts_unseen();
    stage.talker.stand.sulks(Sulk::Closing);
    assert!(stage.talker.says(1000));
    stage.window.press(Modifiers::NONE, Key::R);
    stage
        .window
        .wait_until("дубля", |window| !voices(window).is_empty());
    stage.all_is_kept();
    assert_eq!(stage.window.app().microphone(), MicrophoneSign::On);
    stage.window.press(Modifiers::NONE, Key::R);
    let app = stage.window.app();
    assert!(app.voice.is_none(), "устройство ещё закрывается");
    assert!(app.state.shows_notice(notices::MICROPHONE_STILL_CLOSES));
    stage.window.wait_until("срока", |window| {
        window.app().microphone() == MicrophoneSign::DoesNotAnswer
    });
    // Устройство одно, и прежнее его так и держит.
    stage.talker.stand.answers_only_anew();
    stage.window.press(Modifiers::NONE, Key::R);
    stage.window.wait_until("отказа", |window| {
        let app = window.app();
        app.voice.is_none() && !app.state.shows_notice(notices::MICROPHONE_STILL_CLOSES)
    });
    let notice = stage.window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("No microphone"), "{notice}");
    assert_eq!(
        stage.window.app().microphone(),
        MicrophoneSign::DoesNotAnswer
    );
}

/// Отсчёт лёг на диск, а на сказанном после него диск отказал. Дубля не вышло, есть только файл с отсчётом. Человеку называют и его, и то, чего в нём нет.
#[test]
fn words_lost_behind_a_saved_countdown_are_named() {
    let mut stage = Stage::new("voice-behind-countdown", 1);
    stage.starts_unseen();
    assert!(stage.talker.says(900));
    stage.window.wait_until("отсчёта на диске", |window| {
        window.app().unsaved_voice() == Some(MediaTime::ZERO)
    });
    stage.talker.stand.disk.change(|own| {
        own.bytes_left = Some(0);
        own.then = Then::IsDead;
    });
    assert!(stage.talker.says(1500));
    stage.window.wait_until("конца записи", |window| {
        let app = window.app();
        let is_over = app.voice.is_none() && app.leaving_voices.is_empty();
        is_over && !app.has_unseen_voice_trouble()
    });
    let seen = stage.window.app().words_seen.join(" ");
    for wanted in ["is kept in", "1.50 s of sound is lost"] {
        assert!(seen.contains(wanted), "{wanted}: {seen}");
    }
    assert!(!seen.contains("Export"), "{seen}");
}

/// Под монтаж говорят, а кадр с концом отсчёта пришёл позже первого слова. Монтаж пускают с того места, где он был бы вовремя: сказанное до кадра не уходит за край клипа.
#[test]
fn a_late_frame_lets_the_montage_catch_up() {
    for late in [150, 400] {
        let mut stage = Stage::new("voice-late-montage", 0);
        // Под этот голос и говорят.
        stage.starts_unseen();
        stage.talker.says(9000);
        stage.window.press(Modifiers::NONE, Key::R);
        stage.window.wait_until("первого дубля", |window| {
            !voices(window).is_empty()
        });
        stage.starts_unseen();
        stage.talker.says(1000);
        std::thread::sleep(Duration::from_millis(late));
        stage.window.harness.step();
        stage.window.harness.step();
        let app = stage.window.app();
        assert!(app.state.player.is_playing(), "{late}: монтаж не пустили");
        let at = app.state.player.playhead().as_secs_f64();
        let wanted = late as f64 / 1000.0;
        assert!(at >= wanted - 0.05, "{late}: играют с {at}");
        stage.window.press(Modifiers::NONE, Key::R);
        stage.window.wait_until("второго дубля", |window| {
            let app = window.app();
            app.voice.is_none() && app.leaving_voices.is_empty()
        });
        stage.all_is_kept();
    }
}
