//! Запись голоса по просьбе программы. Микрофон здесь подставной, а дорога та же, что у кнопки: отсчёт, показ, дубль на монтаже.
use super::*;
use crate::{
    app::voice_recording::StartedBy, engine::recorder::fake::FakeMicrophone, test_support::TempDir,
};
use egui::{Key, Modifiers};
use kernel::reasons;
use media_engine::{
    error::EngineError,
    recording::{RecordingPhase, Take},
    time::MediaTime,
};
use protocol::window::{VoiceRecordingEnd, VoiceRecordingStage, WindowBusy};

/// Окно с микрофоном и программа, которой его открыли.
struct Studio {
    desk: Desk,
    microphone: FakeMicrophone,
    _folder: TempDir,
}

impl Studio {
    fn new() -> Self {
        let mut desk = Desk::new();
        desk.client = desk.bench.helper_with([Right::Microphone]).0;
        let folder = TempDir::new("asked-voice");
        desk.app().data_folder = Some(folder.path().to_owned());
        let microphone = desk.app().fake_microphone.clone();
        Self {
            desk,
            microphone,
            _folder: folder,
        }
    }

    fn step(&mut self) {
        self.desk.window().harness.step();
    }

    fn stage(&self) -> VoiceRecordingStage {
        self.desk.client.voice_recording().unwrap().stage
    }

    /// Микрофон включился, и отсчёт дошёл до конца.
    fn counts_down(&mut self) {
        self.microphone.state().phase = RecordingPhase::Recording;
        self.steps_until(VoiceRecordingStage::Recording);
    }

    fn steps_until(&mut self, stage: VoiceRecordingStage) {
        for _ in 0..200 {
            if self.stage() == stage {
                return;
            }
            self.step();
        }
        panic!("не дождались: {stage:?}, а {:?}", self.stage());
    }

    /// Что отдаст микрофон, когда его остановят: столько секунд от этого мига.
    fn will_give(&mut self, length: f64) {
        let path = self.microphone.state().started.last().unwrap().clone();
        let take = Take::whole(path, MediaTime::from_secs_f64(length), Instant::now());
        self.microphone.state().on_finish = Some(RecordingPhase::Finished(take));
    }

    fn last(&self) -> Option<VoiceRecordingEnd> {
        self.desk.client.voice_recording().unwrap().last
    }

    fn takes(&mut self) -> usize {
        let clips = self.desk.bench.window.clips(TrackKind::Audio).into_iter();
        clips
            .filter(|clip| clip.name().starts_with("Voice"))
            .count()
    }
}

/// Программа начинает и заканчивает запись, и дубль стоит на монтаже. Человек видит, кто включил микрофон, а программа — уровень и номер клипа.
#[test]
fn a_program_records_a_take_in_plain_sight() {
    let mut studio = Studio::new();
    assert_eq!(studio.stage(), VoiceRecordingStage::Idle);
    studio.desk.done("voice.record", json!({}));
    assert_eq!(studio.stage(), VoiceRecordingStage::Preparing);
    let notice = studio.desk.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("Helper"), "{notice}");
    assert_eq!(studio.desk.state().busy, Some(WindowBusy::VoiceRecording));

    studio.counts_down();
    assert!(
        studio.desk.app().state.player.is_playing(),
        "говорят под монтаж"
    );
    studio.microphone.state().peaks.extend([0.1, 0.6, 0.2]);
    studio.step();
    let told = studio.desk.client.voice_recording().unwrap();
    assert_eq!((told.level, told.from.as_deref()), (Some(0.6), Some("0s")));
    assert_eq!((told.is_microphone_open, told.lost), (true, None));
    // Пропажу программа видит тогда же, когда и человек.
    studio.microphone.state().lost.by_card = MediaTime::from_secs_f64(0.5);
    studio.step();
    let told = studio.desk.client.voice_recording().unwrap();
    assert_eq!(told.lost.as_deref(), Some("0.5s"));

    studio.will_give(6.0);
    studio.desk.done("voice.stop", Value::Null);
    studio.steps_until(VoiceRecordingStage::Idle);
    let Some(VoiceRecordingEnd::Placed { clip, interrupted }) = studio.last() else {
        panic!("дубля нет: {:?}", studio.last());
    };
    assert_eq!((studio.takes(), interrupted), (1, None));
    let ObjectId::Clip(number) = clip else {
        panic!("дубль — это клип: {clip:?}");
    };
    let document = studio.desk.app().document();
    let own = document.clip(ClipId::from_value(number)).unwrap();
    assert!(own.name().starts_with("Voice"), "{}", own.name());
}

/// Остановили во время отсчёта — отменили, как и кнопкой. Лишняя остановка ничего не меняет.
#[test]
fn stopping_the_countdown_leaves_nothing() {
    let mut studio = Studio::new();
    studio.desk.done("voice.stop", Value::Null);
    studio.desk.done("voice.record", json!({}));
    studio.microphone.state().phase = RecordingPhase::Recording;
    studio.steps_until(VoiceRecordingStage::Counting);
    studio.desk.done("voice.stop", Value::Null);
    assert_eq!(studio.stage(), VoiceRecordingStage::Idle);
    assert_eq!(studio.last(), Some(VoiceRecordingEnd::Cancelled));
    assert_eq!(studio.takes(), 0);
}

/// Рука важнее. Свою запись человек заканчивает сам, а начатую программой обрывает так же, как свою.
#[test]
fn the_person_owns_the_microphone() {
    let mut studio = Studio::new();
    studio.desk.window().press(Modifiers::NONE, Key::R);
    for action in ["voice.record", "voice.stop"] {
        let refusal = studio.desk.refusal(action, Value::Null);
        assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
        assert_eq!(
            refusal.details["doing"],
            json!("voice_recording"),
            "{action}"
        );
    }
    let voice = studio.desk.app().voice.as_ref();
    assert_eq!(*voice.unwrap().started_by(), StartedBy::Person);
    studio.desk.window().press(Modifiers::NONE, Key::Escape);
    assert_eq!(studio.stage(), VoiceRecordingStage::Idle);

    studio.desk.done("voice.record", json!({}));
    studio.desk.window().press(Modifiers::NONE, Key::Escape);
    assert!(
        studio.desk.app().voice.is_none(),
        "Escape останавливает и чужую"
    );
    assert_eq!(studio.last(), Some(VoiceRecordingEnd::Cancelled));

    // Поверх открыто окно, и кнопки записи под ним не видно.
    studio.desk.app().open_settings();
    studio.step();
    assert_eq!(
        studio.desk.refused("voice.record", json!({})),
        reasons::WINDOW_BUSY
    );
    assert!(studio.desk.app().voice.is_none());
}

/// Микрофон открывают отдельным правом: ни управлять показом, ни править для этого мало. Негде хранить или сломан микрофон — причина названа.
#[test]
fn a_recording_that_cannot_be_is_refused_or_explained() {
    let mut studio = Studio::new();
    let allowed = studio.desk.client.clone();
    studio.desk.client = studio.desk.bench.guest(
        "Watcher",
        vec![grant(Right::ReadProject), grant(Right::EditDirectly)],
    );
    let refusal = studio.desk.refusal("voice.record", json!({}));
    assert_eq!(refusal.missing_right, Some(Right::Microphone));
    assert!(studio.microphone.state().started.is_empty());

    // Как идёт чужая запись, видно и без микрофона, а остановить её нельзя.
    let watcher = std::mem::replace(&mut studio.desk.client, allowed);
    studio.desk.done("voice.record", json!({}));
    let allowed = std::mem::replace(&mut studio.desk.client, watcher);
    assert_eq!(studio.stage(), VoiceRecordingStage::Preparing);
    assert_eq!(
        studio.desk.refused("voice.stop", Value::Null),
        reasons::WINDOW_BUSY
    );
    studio.desk.client = allowed;
    studio.desk.done("voice.stop", Value::Null);
    assert_eq!(studio.stage(), VoiceRecordingStage::Idle);

    studio.desk.done("voice.record", json!({}));
    let broken = EngineError::Microphone("no device".to_owned());
    studio.microphone.state().phase = RecordingPhase::Failed(broken);
    studio.steps_until(VoiceRecordingStage::Idle);
    let Some(VoiceRecordingEnd::Failed { refusal }) = studio.last() else {
        panic!("неудачи не видно: {:?}", studio.last());
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::ENGINE_FAILED));

    studio.desk.app().data_folder = None;
    assert_eq!(
        studio.desk.refused("voice.record", json!({})),
        reasons::VOICE_NO_PLACE
    );
}
