//! Речь монтажа на вкладке Captions: приглашение, скачивание модели и готовый текст.
use super::{Evidence, evidence, evidence_at_work, harness_with, settle};
use crate::app::EditorApp;
use crate::editor::DocumentOrigin;
use crate::library::LibraryTab;
use crate::model::fixtures::FixtureId;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed};
use crate::model::time::{Time, TimeRange};
use crate::spoken::WordKey;
use crate::state::player::TransportAction;
use crate::state::speech_selection::WordSpan;
use crate::test_support::DirectEdits;
use egui::Vec2;
use egui_kittest::{Harness, kittest::Queryable as _};
use media_engine::test_support::spoken;
use media_engine::time::{MediaRange, MediaTime};
use media_engine::transcript::{SpeechProgress, Spoken, Transcripts};
use model_store::Presence;

pub(super) fn gallery(mode: Evidence) {
    let mut ui = window("dark", Presence::Absent);
    evidence(&mut ui, "transcript-invitation", mode);
    ui.get_by_label("Download and transcribe").click();
    settle(&mut ui);
    let models = ui.state().fake_models.clone();
    models.bring("whisper-large-v3", 1_240_000_000);
    let is_told = |ui: &Harness<'_, EditorApp>| ui.query_by_label_contains("1.2 GB of").is_some();
    while !is_told(&ui) {
        settle(&mut ui);
    }
    settle(&mut ui);
    evidence_at_work(&mut ui, "transcript-download", mode);
    let mut ui = heard_window("dark");
    evidence_at_work(&mut ui, "transcript", mode);
    ui.get_by_label("Whisper large v3").click();
    settle(&mut ui);
    evidence_at_work(&mut ui, "speech-model-menu", mode);
    let mut ui = heard_window("light");
    evidence_at_work(&mut ui, "light-transcript", mode);
    captions(mode);
    by_text("dark", "speech-cut", mode);
    by_text("light", "light-speech-cut", mode);
    pauses("dark", "speech-pauses", mode);
    pauses("light", "light-speech-pauses", mode);
}

/// Паузы и запинки: одну уже вырезали, одну решили не трогать, остальные ждут.
fn pauses(theme: &str, name: &str, mode: Evidence) {
    let mut ui = heard_window(theme);
    let said = [
        (0.1, 0.9, "So we finally made it"),
        (1.9, 0.8, "to the top."),
        (3.9, 0.9, "The view is"),
        (6.0, 0.8, "worth every single step."),
        (7.5, 0.4, "Look!"),
    ];
    let at = MediaTime::from_secs_f64;
    let spoken = said.map(|(start, length, text)| Spoken {
        hums: Some(if text == "The view is" {
            vec![MediaRange::new(at(5.1), at(5.6))]
        } else {
            Vec::new()
        }),
        ..spoken(text, start, length)
    });
    let speech = ui.state().fake_speech.clone();
    let file = ("/media/talk.mp4".into(), spoken.to_vec());
    speech.state().transcripts = Transcripts::from_iter([file]);
    speech.state().progress = Some(SpeechProgress::Ready);
    settle(&mut ui);
    ui.get_by_label("Pauses").click();
    settle(&mut ui);
    let press = |ui: &mut Harness<'static, EditorApp>, label: &str| {
        ui.get_by_label(label).click();
        settle(ui);
    };
    press(&mut ui, "Pause 1.2 s");
    press(&mut ui, "Shorten");
    press(&mut ui, "Hesitations (experimental)");
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, name, mode);
}

/// Монтаж по тексту: слово вырезано, выделены слова по обе стороны от него. Для тёмной темы ещё
/// и поле, в котором слово исправляют.
fn by_text(theme: &str, name: &str, mode: Evidence) {
    let mut ui = heard_window(theme);
    let select = |ui: &mut Harness<'static, EditorApp>, words: [usize; 2]| {
        let state = &mut ui.state_mut().state;
        let line = &state.transcript.lines[1];
        let [anchor, head] = words.map(|word| WordKey::of(&line.words[word]));
        state.choose_words(WordSpan { anchor, head });
        settle(ui);
    };
    select(&mut ui, [2, 3]);
    ui.get_by_label("Cut").click();
    settle(&mut ui);
    select(&mut ui, [1, 4]);
    ui.remove_cursor();
    settle(&mut ui);
    // Речь ещё слушают: о работе говорит полоса внизу.
    evidence_at_work(&mut ui, name, mode);
    if theme == "dark" {
        select(&mut ui, [9, 9]);
        ui.get_by_label("Correct").click();
        settle(&mut ui);
        ui.remove_cursor();
        settle(&mut ui);
        evidence_at_work(&mut ui, "speech-correction", mode);
    }
}

/// Речь услышана вся: выбор субтитров, а потом они на монтаже и вид одного из них в инспекторе.
fn captions(mode: Evidence) {
    let mut ui = heard_window("dark");
    let speech = ui.state().fake_speech.clone();
    speech.state().progress = Some(SpeechProgress::Ready);
    settle(&mut ui);
    ui.get_by_label("Create captions").click();
    settle(&mut ui);
    evidence(&mut ui, "captions-menu", mode);
    ui.get_by_label_contains("A few words").click();
    settle(&mut ui);
    let document = ui.state().document();
    let caption = document.captions().nth(3).unwrap().id();
    ui.state_mut().state.select_clip(caption);
    ui.remove_cursor();
    settle(&mut ui);
    evidence(&mut ui, "captions-made", mode);
}

fn window(theme: &str, presence: Presence) -> Harness<'static, EditorApp> {
    let settings = format!("version = 2\ntheme = \"{theme}\"\n");
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 780.0), &settings);
    let app = ui.state_mut();
    app.replace_document(talk(), DocumentOrigin::New);
    for model in ["whisper-large-v3", "omniasr-ctc-300m"] {
        app.puts_model(model, presence);
    }
    app.state.library.select_tab(LibraryTab::Subtitles);
    settle(&mut ui);
    ui
}

/// Восемь секунд рассказа на камеру. Имена файлов в демонстрационном наборе не ведут никуда, а
/// слушать можно только файл.
fn talk() -> Project {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let eight = Time::try_from_secs_f64(8.0).unwrap();
    let source =
        MediaSourceSpec::new("Lighthouse.mp4", streams, eight).with_path("/media/talk.mp4");
    let media = project.add_source(source).unwrap();
    let range = TimeRange::new(Time::ZERO, eight).unwrap();
    let clip = ClipSpec::media("Lighthouse.mp4", media, range, Time::ZERO, Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project.insert_media(clip, place).unwrap();
    project
}

/// Часть речи уже услышана, курсор стоит на второй фразе.
fn heard_window(theme: &str) -> Harness<'static, EditorApp> {
    let mut ui = window(theme, Presence::Ready);
    ui.get_by_label("Transcribe").click();
    settle(&mut ui);
    let speech = ui.state().fake_speech.clone();
    let needs = speech.state().wanted.last().unwrap().needs.clone();
    let need = needs.first().unwrap();
    let phrases = [
        (
            0.2,
            "Good morning! Today we are walking up to the old lighthouse.",
            false,
        ),
        (
            1.4,
            "The wind is strong, so stay close to the rocks.",
            false,
        ),
        (2.4, "[…] somewhere behind that hill, I think.", true),
        (3.2, "And here is the view we came for.", false),
    ];
    let from = need.start.as_secs_f64();
    let spoken = phrases.map(|(start, text, is_doubtful)| Spoken {
        is_doubtful,
        ..spoken(text, from + start, 0.9)
    });
    let file = (need.source.clone(), spoken.to_vec());
    speech.state().transcripts = Transcripts::from_iter([file]);
    speech.state().progress = Some(SpeechProgress::Working(0.42));
    settle(&mut ui);
    let second = ui.state().state.transcript.lines[1].start;
    ui.state_mut()
        .apply_transport_action(TransportAction::Seek(second));
    ui.remove_cursor();
    settle(&mut ui);
    ui
}
