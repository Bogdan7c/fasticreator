//! Запись голоса глазами человека: клавиша, отсчёт, дубль на монтаже и в проигрывателе.
mod former;
pub(in crate::app) mod next_start;
pub(in crate::app) mod said;
mod troubles;

use super::super::editing_tests::{Window, seconds};
use crate::app::Farewell;
use crate::editor::EditorCommand;
use crate::engine::recorder::fake::FakeMicrophone;
use crate::library::CardKey;
use crate::model::project::{Clip, TrackKind, TrackState};
use crate::model::time::Time;
use crate::project_file::load_document;
use crate::session::project::SafePlaces;
use crate::state::last_choice::LastChoice;
use crate::state::voice::{MicrophoneSound, VoiceStage};
use crate::test_support::TempDir;
use crate::ui::notices;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::error::EngineError;
use media_engine::playback::PlaybackPhase;
use media_engine::recording::{RecordingPhase, Take};
use media_engine::time::MediaTime;
use std::path::PathBuf;
use std::time::Duration;

/// Окно с подставным микрофоном и своей папкой записей.
struct Booth {
    window: Window,
    microphone: FakeMicrophone,
    /// Папка живёт столько же, сколько проверка.
    _folder: TempDir,
}

impl Booth {
    fn new() -> Self {
        let mut window = Window::new();
        let folder = TempDir::new("voice-booth");
        window.app().data_folder = Some(folder.path().to_owned());
        let microphone = window.app().fake_microphone.clone();
        Self {
            window,
            microphone,
            _folder: folder,
        }
    }

    fn now(&self) -> f64 {
        self.window.harness.ctx.input(|input| input.time)
    }

    fn stage(&mut self) -> Option<VoiceStage> {
        self.window
            .app()
            .state
            .voice
            .as_ref()
            .map(|voice| voice.stage)
    }

    fn key(&mut self, key: Key) {
        self.window.press(Modifiers::NONE, key);
    }

    fn file(&self) -> PathBuf {
        self.microphone.state().started.last().unwrap().clone()
    }

    /// Нажимает запись; микрофон отвечает сразу. Отдаёт время, когда он включился.
    fn count_down(&mut self) -> f64 {
        self.key(Key::R);
        assert_eq!(self.stage(), Some(VoiceStage::Preparing));
        self.microphone.state().phase = RecordingPhase::Recording;
        self.window.harness.step();
        self.now()
    }

    /// Доводит отсчёт до нуля. Отдаёт время микрофона и время начала.
    fn roll(&mut self) -> (f64, f64) {
        let opened = self.count_down();
        for _ in 0..40 {
            if matches!(self.stage(), Some(VoiceStage::Recording(_))) {
                return (opened, self.now());
            }
            self.window.harness.step();
        }
        panic!("отсчёт не кончился");
    }

    fn speak(&mut self, length: f64, loudness: f32) {
        let until = self.now() + length;
        while self.now() < until {
            let mut state = self.microphone.state();
            state.peaks.extend([loudness; 13]);
            drop(state);
            self.window.harness.step();
        }
    }

    fn take(&mut self, captured_at: f64, length: f64) -> Take {
        let epoch = self.window.app().fake_playback().state().epoch;
        let captured_at = epoch + Duration::from_secs_f64(captured_at);
        Take::whole(self.file(), MediaTime::from_secs_f64(length), captured_at)
    }

    /// Что микрофон отдаст, когда его попросят закончить.
    fn will_give(&mut self, captured_at: f64, length: f64) {
        let take = self.take(captured_at, length);
        self.microphone.state().on_finish = Some(RecordingPhase::Finished(take));
    }

    /// Дубль целиком: с места `at`, длиной `length` после отсчёта.
    fn record(&mut self, at: f64, length: f64) {
        self.window.seek(at);
        let (opened, started) = self.roll();
        self.speak(length, 0.5);
        self.will_give(opened, started - opened + length);
        self.key(Key::R);
        assert_eq!(self.stage(), None, "запись закончена");
    }

    fn voices(&self) -> Vec<&Clip> {
        let clips = self.window.clips(TrackKind::Audio).into_iter();
        clips
            .filter(|clip| clip.name().starts_with("Voice"))
            .collect()
    }

    /// Куски дублей, которые звучат, или те, что выключены.
    fn pieces(&self, enabled: bool) -> Vec<(String, Time, Time)> {
        let voices = self.voices().into_iter();
        let chosen = voices.filter(|clip| clip.enabled() == enabled);
        chosen
            .map(|clip| (clip.name().to_owned(), clip.start(), clip.end()))
            .collect()
    }

    /// Сообщение целиком: строка и подсказка к ней.
    fn notice(&mut self) -> String {
        let state = &self.window.app().state;
        let line = state.last_notice.clone().unwrap();
        match state.notice_detail() {
            Some(detail) => format!("{line}\n{detail}"),
            None => line,
        }
    }
}

fn part(name: &str, from: f64, to: f64) -> (String, Time, Time) {
    (name.to_owned(), seconds(from), seconds(to))
}

#[test]
fn a_take_lands_where_the_montage_was_heard() {
    let mut booth = Booth::new();
    booth.window.seek(2.0);
    let opened = booth.count_down();
    assert_eq!(booth.stage(), Some(VoiceStage::Counting(3)));
    assert!(!booth.window.app().state.player.is_playing(), "ещё отсчёт");
    while matches!(booth.stage(), Some(VoiceStage::Counting(_))) {
        booth.window.harness.step();
    }
    let started = booth.now();
    assert_eq!(started - opened, 3.0);
    booth.speak(2.0, 0.5);
    assert!(booth.window.app().state.player.is_playing());
    // Первый звук файла прозвучал на 40 мс раньше, чем о нём узнала программа.
    booth.will_give(opened - 0.04, 5.54);
    booth.key(Key::Space);

    assert!(
        !booth.window.app().state.player.is_playing(),
        "пробел — это стоп"
    );
    let voices = booth.voices();
    assert_eq!(voices.len(), 1);
    assert_eq!(voices[0].start(), seconds(2.0));
    assert_eq!(voices[0].source_start(), seconds(3.04));
    let end = voices[0].end().as_secs_f64();
    assert!((4.45..=4.5).contains(&end), "{end}");
    assert!(booth.file().exists());

    // Дубль дошёл до проигрывателя, а не только до документа.
    let path = booth.file();
    let heard = |booth: &mut Booth| {
        let fake = booth.window.app().fake_playback().clone();
        let timeline = fake.state().timeline.clone();
        let mut clips = timeline.audio_clips.iter();
        clips.any(|clip| format!("{:?}", clip.segment).contains(path.to_str().unwrap()))
    };
    assert!(heard(&mut booth));
    // Одна отмена убирает и клип, и файл из библиотеки, но не с диска.
    let sources = booth.window.app().document().media_sources().len();
    booth.window.press(Modifiers::CTRL, Key::Z);
    assert!(booth.voices().is_empty() && !heard(&mut booth));
    assert_eq!(
        booth.window.app().document().media_sources().len(),
        sources - 1
    );
    assert!(booth.file().exists());
}

#[test]
fn a_retake_silences_the_previous_one_until_undone() {
    let mut booth = Booth::new();
    booth.record(1.0, 4.0);
    booth.record(2.0, 2.0);
    let names = Booth::pieces;
    assert_eq!(names(&booth, false), [part("Voice 1", 2.0, 4.0)]);
    let sounding = names(&booth, true);
    assert!(
        sounding.contains(&part("Voice 2", 2.0, 4.0)),
        "{sounding:?}"
    );
    assert_eq!(sounding.len(), 3);
    booth.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(names(&booth, true), [part("Voice 1", 1.0, 5.0)]);
    assert!(names(&booth, false).is_empty());
}

#[test]
fn recording_goes_on_after_the_montage_ends() {
    let mut booth = Booth::new();
    booth.record(7.0, 3.0);
    let ends: Vec<_> = booth.voices().iter().map(|clip| clip.end()).collect();
    assert_eq!(ends, [seconds(10.0)]);
    // В самом конце играть нечего: голос пишется в тишине и встаёт туда же.
    booth.window.press(Modifiers::NONE, Key::End);
    let at = booth.window.app().state.player.playhead();
    assert_eq!(at, seconds(10.0));
    let (_, _) = booth.roll();
    assert_eq!(
        booth.window.app().fake_playback().state().phase,
        PlaybackPhase::Paused
    );
    booth.speak(1.0, 0.5);
    booth.key(Key::Escape);
    assert_eq!(
        booth.stage(),
        Some(VoiceStage::Saving),
        "Escape заканчивает, а не выбрасывает"
    );
}

#[test]
fn escape_during_the_countdown_leaves_nothing_behind() {
    let mut booth = Booth::new();
    let opened = booth.count_down();
    let file = booth.file();
    assert!(file.exists());
    booth.will_give(opened, 0.5);
    booth.key(Key::Escape);
    assert_eq!(booth.stage(), None);
    assert_eq!(booth.notice(), notices::RECORDING_CANCELLED);
    assert!(!file.exists() && booth.voices().is_empty());
    // Следующая запись начинается как обычно.
    booth.record(0.0, 1.0);
    assert_eq!(booth.voices().len(), 1);
}

#[test]
fn a_broken_microphone_is_explained() {
    let mut booth = Booth::new();
    booth.key(Key::R);
    let failure = EngineError::Microphone("no device".to_owned());
    booth.microphone.state().phase = RecordingPhase::Failed(failure.clone());
    booth.window.settle();
    assert_eq!(booth.stage(), None);
    assert_eq!(booth.notice(), notices::engine_error_text(&failure));
    // Папки нет: причина тоже названа, а запись не началась.
    booth.window.app().data_folder = None;
    booth.key(Key::R);
    assert_eq!(booth.stage(), None);
    assert!(booth.notice().contains("no folder"), "{}", booth.notice());
}

#[test]
fn an_unplugged_microphone_keeps_what_was_said() {
    let mut booth = Booth::new();
    let (opened, _) = booth.roll();
    booth.speak(1.0, 0.5);
    let mut take = booth.take(opened, 4.0);
    take.interrupted = Some(EngineError::Microphone("unplugged".to_owned()));
    booth.microphone.state().phase = RecordingPhase::Finished(take);
    booth.window.settle();
    assert_eq!(booth.voices().len(), 1);
    assert!(!booth.window.app().state.player.is_playing());
    assert!(
        booth.notice().contains("disconnected"),
        "{}",
        booth.notice()
    );
}

#[test]
fn a_silent_microphone_is_noticed_while_recording() {
    let mut booth = Booth::new();
    booth.roll();
    booth.speak(1.0, 0.0);
    let heard = VoiceStage::Recording(MicrophoneSound::Heard);
    assert_eq!(booth.stage(), Some(heard));
    booth.speak(2.0, 0.0);
    let missing = VoiceStage::Recording(MicrophoneSound::Missing);
    assert_eq!(booth.stage(), Some(missing));
    booth.speak(0.25, 0.4);
    assert_eq!(booth.stage(), Some(heard));
}

#[test]
fn a_microphone_that_goes_quiet_for_good_is_noticed_too() {
    let mut booth = Booth::new();
    booth.roll();
    booth.speak(1.0, 0.5);
    // Громкая речь была последней, а новых данных карта больше не даёт.
    for _ in 0..10 {
        booth.window.harness.step();
    }
    let missing = VoiceStage::Recording(MicrophoneSound::Missing);
    assert_eq!(booth.stage(), Some(missing));
}

#[test]
fn an_edit_after_the_montage_ended_does_not_cut_the_speaker_off() {
    let mut booth = Booth::new();
    booth.window.seek(7.0);
    booth.roll();
    booth.speak(2.0, 0.5);
    let fake = booth.window.app().fake_playback().clone();
    assert_eq!(fake.state().phase, PlaybackPhase::Ended);
    // Так движок отвечает на любую правку, когда монтаж уже доиграл.
    fake.state().phase = PlaybackPhase::Paused;
    booth.speak(1.0, 0.5);
    let heard = VoiceStage::Recording(MicrophoneSound::Heard);
    assert_eq!(booth.stage(), Some(heard));
}

#[test]
fn a_pause_from_outside_ends_the_take() {
    let mut booth = Booth::new();
    booth.roll();
    booth.speak(1.0, 0.5);
    booth.window.app().fake_playback().state().phase = PlaybackPhase::Paused;
    booth.window.settle();
    assert_eq!(booth.stage(), Some(VoiceStage::Saving));
}

#[test]
fn a_window_over_the_editor_ends_the_recording() {
    let mut booth = Booth::new();
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    booth.will_give(opened, started - opened + 1.0);
    booth.window.app().state.set_shortcuts_open(true);
    booth.window.settle();
    assert_eq!(booth.stage(), None);
    assert_eq!(booth.voices().len(), 1);
}

#[test]
fn a_stutter_and_an_older_take_out_of_reach_are_mentioned() {
    let mut booth = Booth::new();
    booth.record(1.0, 3.0);
    assert_eq!(booth.notice(), "Voice 1 recorded.");
    let app = booth.window.app();
    let voice = app.document().tracks().iter().find(|track| {
        let mut clips = track.clips().iter();
        clips.any(|clip| clip.name() == "Voice 1")
    });
    let track = voice.unwrap().id();
    let state = TrackState::Lock(true);
    let command = EditorCommand::SetTrackState { track, state };
    app.controller.apply(command).unwrap();

    booth.window.seek(1.0);
    let (opened, started) = booth.roll();
    booth.speak(1.5, 0.5);
    let fake = booth.window.app().fake_playback().clone();
    let ahead = fake.state().position.as_secs_f64() + 0.2;
    fake.state().position = MediaTime::from_secs_f64(ahead);
    booth.speak(0.5, 0.5);
    booth.will_give(opened, started - opened + 2.0);
    booth.key(Key::R);
    let said = booth.notice();
    assert!(said.contains(notices::RECORDING_STUTTERED), "{said}");
    assert!(said.contains(notices::OLDER_TAKE_SOUNDS), "{said}");
}

#[test]
fn an_open_crop_does_not_hold_the_take_back() {
    let mut booth = Booth::new();
    let video = booth.window.video(0);
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    booth.window.app().state.select_clip(video);
    booth.window.press(Modifiers::SHIFT, Key::C);
    assert!(booth.window.app().state.canvas.crop_subject().is_some());
    booth.will_give(opened, started - opened + 1.0);
    booth.window.click("Stop recording");
    assert_eq!(booth.stage(), None);
    assert_eq!(booth.voices().len(), 1);
}

#[test]
fn undo_waits_and_closing_keeps_the_take() {
    let mut booth = Booth::new();
    booth.window.seek(4.0);
    booth.window.press(Modifiers::CTRL, Key::B);
    booth.window.seek(1.0);
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    booth.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(booth.notice(), notices::RECORDING_FIRST);
    booth.window.assert_pairs(&[(0.0, 4.0), (4.0, 8.0)]);

    booth.will_give(opened, started - opened + 1.5);
    booth.window.app().request_close();
    assert_eq!(booth.stage(), None);
    assert_eq!(
        booth.voices().len(),
        1,
        "дубль в проекте до вопроса о сохранении"
    );
    assert_eq!(booth.voices()[0].end(), seconds(2.5));
}

#[test]
fn the_button_shows_what_it_will_do() {
    let mut booth = Booth::new();
    booth.window.click("Record voice");
    assert_eq!(booth.stage(), Some(VoiceStage::Preparing));
    assert!(
        booth
            .window
            .harness
            .query_by_label("Record voice")
            .is_none()
    );
    booth.window.click("Stop recording");
    assert_eq!(booth.stage(), None);
}

/// Компьютер гасят, пока человек говорит. Сказанное встаёт на монтаж и вместе с ним доходит до копии проекта, а микрофон
/// больше не слушает.
#[test]
fn a_take_survives_the_system_ending_the_window() {
    let mut booth = Booth::new();
    booth.window.seek(1.0);
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    booth.will_give(opened, started - opened + 1.0);
    let places = SafePlaces::within(booth._folder.path());
    let app = booth.window.app();
    app.keep_copies_in(places.clone());
    assert_eq!(app.end_by_system(), Farewell::Done);
    assert!(app.voice.is_none());
    let copy = load_document(&places.untold(&[])[0]).unwrap().document;
    assert_eq!(copy, *app.document());
    let clips = copy.tracks().iter().flat_map(|track| track.clips());
    let voices = clips.filter(|clip| clip.name().starts_with("Voice"));
    assert_eq!(voices.count(), 1);
}

/// Запись закончили, а пока файл дописывался, выбрали карточку. Дубль встал на место, а Delete по-прежнему о карточке.
#[test]
fn a_take_saved_late_does_not_take_the_choice_away() {
    for chooses in [false, true] {
        let mut booth = Booth::new();
        booth.window.seek(2.0);
        let (opened, started) = booth.roll();
        booth.speak(1.0, 0.5);
        booth.key(Key::R);
        assert!(booth.stage().is_some(), "файл ещё дописывают");
        let source = booth.window.app().document().media_sources()[0].id();
        let card = CardKey::Source(source);
        if chooses {
            booth.window.app().state.choose_card(card);
        }
        let take = booth.take(opened, started - opened + 1.0);
        booth.microphone.state().phase = RecordingPhase::Finished(take);
        booth.window.settle();
        assert_eq!(booth.voices().len(), 1, "дубль не встал");
        let last = booth.window.app().state.last_choice();
        let expected = if chooses {
            LastChoice::Card(card)
        } else {
            LastChoice::Clips
        };
        assert_eq!(last, expected);
    }
}

/// Беда случилась ещё на отсчёте: микрофон выдернули или кончилось место. Дубля нет, но записанное не выбрасывают, и человек знает, где оно.
#[test]
fn a_take_interrupted_before_the_start_stays_on_the_disk() {
    let causes = [
        EngineError::Microphone("unplugged".to_owned()),
        EngineError::Output {
            path: "/full".into(),
            reason: "no space left".to_owned(),
        },
    ];
    for cause in causes {
        let mut booth = Booth::new();
        let opened = booth.count_down();
        let mut take = booth.take(opened, 1.0);
        take.interrupted = Some(cause);
        booth.microphone.state().phase = RecordingPhase::Finished(take);
        booth.window.settle();
        assert_eq!((booth.stage(), booth.voices().len()), (None, 0));
        assert!(booth.file().exists(), "записанное выбросили");
        let notice = booth.notice();
        assert!(notice.contains("Voice recordings"), "{notice}");
    }
}

/// Открывают другой проект, пока человек говорит. Сказанное сначала встаёт в прежний, и только потом его закрывают.
#[test]
fn another_project_waits_for_the_take() {
    let mut booth = Booth::new();
    let (opened, started) = booth.roll();
    booth.speak(1.0, 0.5);
    booth.will_give(opened, started - opened + 1.0);
    let choice = crate::ui::file_menu::FileMenuChoice::New;
    booth.window.app().apply_file_choice(choice);
    assert_eq!((booth.stage(), booth.voices().len()), (None, 1));
    assert!(booth.window.app().save.question().is_some());
    assert!(booth.file().exists());
}

/// Папку записей завести не вышло: на её месте файл. Причина названа, а микрофон свободен.
#[test]
fn a_folder_that_cannot_be_made_is_explained() {
    let mut booth = Booth::new();
    std::fs::write(booth._folder.file("Voice recordings"), b"").unwrap();
    booth.key(Key::R);
    booth.window.settle();
    assert_eq!(booth.stage(), None);
    let notice = booth.notice();
    assert!(
        notice.starts_with("Cannot create a file for the recording"),
        "{notice}"
    );
    assert!(booth.microphone.state().started.is_empty());
}
