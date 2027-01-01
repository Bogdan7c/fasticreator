//! Речь монтажа текстом: от первого нажатия до перехода к фразе щелчком.
use super::editing_tests::{Window, seconds};
use super::*;
use crate::engine::{
    models::fake::FakeModels,
    speech::fake::{FakeSpeech, Wanted},
};
use crate::library::LibraryTab;
use crate::state::transcript::TranscriptStage;
use egui_kittest::kittest::Queryable as _;
use media_engine::error::EngineError;
use media_engine::test_support::spoken;
use media_engine::time::MediaTime;
use media_engine::transcript::{Reach, SpeechProgress, Transcripts};
use model_store::{Presence, StoreError};

/// Самая точная модель: её предлагают сразу.
pub(super) const BEST: &str = "whisper-large-v3";
const FAST: &str = "whisper-large-v3-turbo";
/// Модель, которая находит слова: одна на все.
pub(super) const WORDS: &str = "omniasr-ctc-300m";

/// Окно на вкладке Captions. На монтаже запись `talk.mp4`, первые восемь секунд.
pub(super) fn window(presence: Presence) -> (Window, FakeSpeech, FakeModels) {
    let mut window = Window::new();
    let (speech, models) = (
        window.app().fake_speech.clone(),
        window.app().fake_models.clone(),
    );
    window.app().puts_model(BEST, presence);
    window.app().puts_model(WORDS, presence);
    window.app().state.library.select_tab(LibraryTab::Subtitles);
    // За готовым текстом служба сходит сама, как только вкладку открыли.
    window.wait_until("первого заказа", |_| {
        !speech.state().wanted.is_empty()
    });
    window.settle();
    if presence == Presence::Ready {
        waits_to_transcribe(&mut window);
    }
    (window, speech, models)
}

/// О моделях на диске окно узнаёт от своей службы. Пока не узнало, кнопки нет, и щёлкать не по чему.
pub(super) fn waits_to_transcribe(window: &mut Window) {
    // Ждут кнопку под нынешней подписью: в проверке другого вида слова на кнопках подменены, а окно о моделях всё равно узнаёт.
    let caption = crate::widgets::words::said("Transcribe");
    let is_offered = |window: &mut Window| window.harness.query_by_label(&caption).is_some();
    window.wait_until("окно знает о моделях", is_offered);
}

fn is_shown(window: &Window, text: &str) -> bool {
    window.harness.query_by_label_contains(text).is_some()
}

fn waits_for(window: &mut Window, text: &str) {
    window.wait_until(text, |window| is_shown(window, text));
}

fn wait_to_listen(window: &mut Window, speech: &FakeSpeech) {
    window.wait_until("слушают всё", |_| {
        last_order(speech).reach == Reach::Everything
    });
}

fn last_order(speech: &FakeSpeech) -> Wanted {
    speech.state().wanted.last().unwrap().clone()
}

pub(super) fn say(speech: &FakeSpeech, phrases: &[(&str, f64)]) {
    let phrases = phrases.iter();
    let spoken = phrases.map(|(text, start)| spoken(text, *start, 2.0));
    let file = ("/tmp/talk.mp4".into(), spoken.collect());
    speech.state().transcripts = Transcripts::from_iter([file]);
}

/// Весь путь новичка: модели нет, одно нажатие качает её и сразу начинает слушать.
#[test]
fn one_click_downloads_the_model_and_listens() {
    let (mut window, speech, models) = window(Presence::Absent);
    assert!(is_shown(&window, "The model is downloaded once (4.4 GB)"));
    // Без просьбы ничего не слушают: берут только готовое с диска.
    assert_eq!(last_order(&speech).reach, Reach::Stored);
    assert!(models.started().is_empty());

    window.click("Download and transcribe");
    models.bring(BEST, 1_200_000_000);
    waits_for(&mut window, "1.2 GB of 4.4 GB");
    assert_eq!(last_order(&speech).reach, Reach::Stored);

    // Следом тем же ходом идёт модель слов: полоса не начинается заново.
    models.finish(BEST, Ok(()));
    models.bring(WORDS, 650_000_000);
    waits_for(&mut window, "3.7 GB of 4.4 GB");
    assert_eq!(last_order(&speech).reach, Reach::Stored);
    models.finish(WORDS, Ok(()));
    wait_to_listen(&mut window, &speech);
    let order = last_order(&speech);
    assert_eq!(order.reach, Reach::Everything);
    assert_eq!(order.listener.model, BEST);
    assert_eq!(order.listener.files.file_name().unwrap(), BEST);
    assert_eq!(order.listener.words.unwrap().file_name().unwrap(), WORDS);
    assert_eq!(order.needs.len(), 1);
    assert_eq!(order.needs[0].source.to_str(), Some("/tmp/talk.mp4"));
    assert_eq!(order.needs[0].end, MediaTime::from_secs_f64(8.0));

    speech.state().progress = Some(SpeechProgress::Working(0.429));
    window.settle();
    assert!(is_shown(&window, "Transcribing: 42%"));
    // Строки появляются, не дожидаясь конца работы.
    say(&speech, &[("Привет, это первая фраза", 1.0)]);
    window.settle();
    assert!(is_shown(&window, "Привет, это первая фраза"));
    speech.state().progress = Some(SpeechProgress::Ready);
    window.settle();
    assert!(!is_shown(&window, "Transcri"));
}

/// Окно свернули посреди скачивания, и кадров у него нет. Расшифровка всё равно начинается сама, как только модели встали на место.
#[test]
fn a_minimized_window_still_begins_to_listen() {
    let (mut window, speech, models) = window(Presence::Absent);
    window.click("Download and transcribe");
    models.finish(BEST, Ok(()));
    models.finish(WORDS, Ok(()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while last_order(&speech).reach != Reach::Everything {
        assert!(
            std::time::Instant::now() < deadline,
            "без кадров окна не начали"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(last_order(&speech).listener.words.is_some());
}

/// Скачивание остановили общей кнопкой, а не на вкладке. Причина тут одна, и человек её знает: вкладка снова спокойна, и слушать ничего не ждёт.
#[test]
fn a_download_stopped_elsewhere_leaves_the_tab_calm() {
    let (mut window, speech, models) = window(Presence::Absent);
    window.click("Download and transcribe");
    models.wait_for(BEST);
    window.settle();
    let fetching = window.app().state.works.first().unwrap().number;
    window.app().stop_awaited(fetching);
    waits_for(&mut window, "Download and transcribe");
    window.wait_until("обе просьбы кончились", |window| {
        window.app().state.works.is_empty()
    });
    assert_eq!(window.app().state.transcript.stage, TranscriptStage::Idle);
    assert_eq!(last_order(&speech).reach, Reach::Stored);
    assert!(!window.app().engine_ports.speech().listens());
}

/// Пока модель качалась, открыли другой проект. Скачивание доходит до конца, а слушать новый проект никто не просил.
#[test]
fn a_download_does_not_listen_to_another_project() {
    let (mut window, speech, models) = window(Presence::Absent);
    window.click("Download and transcribe");
    models.wait_for(BEST);
    let film = window.app().document().clone();
    window.app().replace_document(film, DocumentOrigin::New);
    models.finish(BEST, Ok(()));
    models.finish(WORDS, Ok(()));
    window.app().state.library.select_tab(LibraryTab::Subtitles);
    waits_for(&mut window, "Transcribe");
    window.wait_until("работ не осталось", |window| {
        window.app().state.works.is_empty()
    });
    let asked = |state: &Wanted| state.reach == Reach::Everything;
    assert!(!speech.state().wanted.iter().any(asked));
    assert!(!window.app().engine_ports.speech().listens());
}

/// Текст был услышан раньше, чем появилась модель слов: его видно сразу, а слова ищут по
/// просьбе.
#[test]
fn an_old_text_can_get_its_words() {
    let (mut window, speech, models) = window(Presence::Ready);
    window.app().puts_model(WORDS, Presence::Absent);
    window.app().state.library.select_tab(LibraryTab::Media);
    window.settle();
    window.app().state.library.select_tab(LibraryTab::Subtitles);
    say(&speech, &[("давно услышанное", 1.0)]);
    speech.state().progress = Some(SpeechProgress::Ready);
    window.settle();
    assert!(is_shown(&window, "давно услышанное"));
    assert!(is_shown(&window, "one more download (1.3 GB)"));
    window.click("Download and find words");
    models.finish(WORDS, Ok(()));
    wait_to_listen(&mut window, &speech);
    let order = last_order(&speech);
    assert_eq!(order.reach, Reach::Everything);
    assert!(order.listener.words.is_some());
    assert!(!is_shown(&window, "find words"));
}

/// Модель ещё качают, а расшифровку велели остановить из другой программы. Модель встала на место — и слушать само не начинается ничего.
#[test]
fn a_stop_during_the_download_is_not_forgotten() {
    use crate::session::services::media::speech::{STOP, StopInput};
    let (mut window, speech, models) = window(Presence::Absent);
    window.click("Download and transcribe");
    models.wait_for(BEST);
    let stop = window.app().controller.order(STOP, &StopInput {});
    window.wait_until("остановили", |window| {
        window.app().controller.work_state(&stop).is_over()
    });
    models.finish(BEST, Ok(()));
    models.finish(WORDS, Ok(()));
    // Почему не начали, сказано, а начать снова можно.
    waits_for(&mut window, "Try again");
    window.settle();
    assert_eq!(last_order(&speech).reach, Reach::Stored);
}

/// Отменённое скачивание бросают сразу, а продолжается оно с того же места.
#[test]
fn a_cancelled_download_can_be_resumed() {
    let (mut window, speech, models) = window(Presence::Absent);
    window.click("Download and transcribe");
    models.wait_for(BEST);
    models.put(BEST, Presence::Partial { bytes: 1_000_000 });
    window.click("Cancel");
    models.wait_for_quiet();
    assert_eq!(last_order(&speech).reach, Reach::Stored);
    // Что часть уже скачана, окно узнаёт после взгляда на диск: до него кнопка зовётся по-прежнему.
    waits_for(&mut window, "Resume download");
    window.click("Resume download");
    let failure = StoreError::Network {
        file: "model".into(),
        reason: "timeout".into(),
    };
    models.finish(BEST, Err(failure));
    waits_for(&mut window, "check the internet connection");
    window.click("Try again");
    models.wait_for(BEST);
}

/// Щелчок по фразе ставит курсор на её начало, а фразы едут вместе с клипами.
#[test]
fn a_phrase_leads_to_its_place_even_after_editing() {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    speech.state().progress = Some(SpeechProgress::Ready);
    say(&speech, &[("первая", 1.0), ("вторая", 5.0)]);
    window.settle();
    window.click("вторая");
    let playhead = |window: &mut Window| window.app().state.player.playhead();
    assert_eq!(playhead(&mut window), seconds(5.0));

    // Три секунды отрезаны от начала: первой фразы больше нет, вторая сдвинулась.
    window.seek(3.0);
    window.press(egui::Modifiers::ALT, egui::Key::OpenBracket);
    assert!(!is_shown(&window, "первая"));
    window.click("вторая");
    assert_eq!(playhead(&mut window), seconds(2.0));
}

/// Щелчок по слову ведёт к самому слову, а не к началу фразы.
#[test]
fn a_word_leads_to_its_own_moment() {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    speech.state().progress = Some(SpeechProgress::Ready);
    say(&speech, &[("первое второе", 1.0)]);
    window.settle();
    let row = window.harness.get_by_label("первое второе").rect();
    // Два слова у левого края строки: второе начинается примерно через пятьдесят точек.
    let click = |window: &mut Window, x: f32| {
        let at = egui::pos2(row.left() + x, row.center().y);
        window.click_at(at, egui::PointerButton::Primary, egui::Modifiers::NONE);
        window.app().state.player.playhead()
    };
    assert_eq!(click(&mut window, 58.0 + 70.0), seconds(2.0));
    assert_eq!(click(&mut window, 58.0 + 10.0), seconds(1.0));
    // Время слева относится ко всей фразе.
    window.seek(4.0);
    assert_eq!(click(&mut window, 10.0), seconds(1.0));
}

/// После неудачи видеокарту не мучают при каждой правке: ждут, когда попросят снова.
#[test]
fn a_failure_waits_for_the_next_request() {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    wait_to_listen(&mut window, &speech);
    let failure = EngineError::Neural("нет памяти".into());
    speech.state().progress = Some(SpeechProgress::Failed(failure));
    waits_for(&mut window, "could not run on the graphics card");
    let asked = speech.state().wanted.len();
    window.seek(3.0);
    window.press(egui::Modifiers::CTRL, egui::Key::B);
    window.settle();
    assert_eq!(speech.state().wanted.len(), asked);
    window.click("Try again");
    window.wait_until("новой попытки", |_| {
        speech.state().wanted.len() > asked
    });
    assert_eq!(last_order(&speech).reach, Reach::Everything);
    window.wait_until("прежняя причина забыта", |window| {
        !is_shown(window, "could not run")
    });
}

/// Другая модель останавливает работу прежней и запоминается; тексты у каждой свои.
#[test]
fn another_model_is_chosen_from_the_menu() {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    window.click("Whisper large v3");
    window
        .harness
        .get_by_label_contains("Twice as fast")
        .click();
    window.settle();
    window.wait_until("другую модель", |_| {
        last_order(&speech).listener.model == FAST
    });
    assert_eq!(last_order(&speech).reach, Reach::Stored);
    waits_for(&mut window, "The model is downloaded once (1.6 GB)");
    let settings = window.app().workspace.settings();
    assert_eq!(settings.speech_model.as_deref(), Some(FAST));
}

/// Другой проект о распознавании не просил: работа прежнего останавливается.
#[test]
fn another_project_starts_calm() {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    speech.state().progress = Some(SpeechProgress::Working(0.5));
    say(&speech, &[("прежний проект", 1.0)]);
    window.settle();
    assert!(is_shown(&window, "прежний проект"));
    let document = crate::model::project::Project::new(Default::default());
    window.app().replace_document(document, DocumentOrigin::New);
    window.app().state.library.select_tab(LibraryTab::Subtitles);
    window.settle();
    assert!(!is_shown(&window, "прежний проект"));
    assert!(is_shown(&window, "Put a clip with speech"));
    window.wait_until("ничего не слушают", |_| {
        last_order(&speech).reach == Reach::Stored
    });
}

/// Пока вкладка закрыта и ни о чём не просили, диск не трогают.
#[test]
fn a_closed_tab_asks_for_nothing() {
    let mut window = Window::new();
    let speech = window.app().fake_speech.clone();
    window.seek(3.0);
    window.press(egui::Modifiers::CTRL, egui::Key::B);
    assert!(speech.state().wanted.is_empty());
    assert_eq!(window.app().state.transcript.stage, TranscriptStage::Idle);
}

#[test]
fn search_keeps_only_matching_phrases() {
    let (mut window, speech, _) = window(Presence::Ready);
    say(&speech, &[("Про котов", 1.0), ("Про собак", 5.0)]);
    window.app().state.library.query.search = "КОТ".into();
    window.settle();
    assert!(is_shown(&window, "Про котов"));
    assert!(!is_shown(&window, "Про собак"));
    window.app().state.library.query.search = "рыба".into();
    window.settle();
    assert!(is_shown(&window, "Nothing found."));
}
