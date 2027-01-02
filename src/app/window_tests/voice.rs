//! Запись голоса по просьбе программы. Микрофон здесь подставной, а дорога та же, что у кнопки: отсчёт, показ, дубль на монтаже.
mod last_word;
/// Те же правила о микрофоне, проверенные случайными действиями.
mod lives;
/// Сказанное цело, что бы ни случилось с диском, устройством и окном.
mod said_lives;

use super::*;
use crate::{
    app::voice_recording::StartedBy,
    disk_news::deaf::Deaf,
    engine::recorder::fake::FakeMicrophone,
    session::door::{Access, DoorAction, Level},
    test_support::TempDir,
    workspace::SettingsHome,
};
use egui::{Key, Modifiers, vec2};
use gpu::FrameFate;
use kernel::{DiskFiles, Rights, reasons};
use media_engine::{
    error::EngineError,
    recording::{RecordingPhase, Take},
    time::MediaTime,
};
use protocol::{
    ConnectorId, Grant,
    window::{VoiceRecordingEnd, VoiceRecordingStage, WindowBusy},
};
use std::time::{SystemTime, UNIX_EPOCH};

/// Окно с микрофоном и программа, которой его открыли.
struct Studio {
    desk: Desk,
    /// Коннектор программы: его права и меняют.
    connector: ConnectorId,
    microphone: FakeMicrophone,
    _folder: TempDir,
}

impl Studio {
    fn new() -> Self {
        Self::at(Desk::new())
    }

    fn at(mut desk: Desk) -> Self {
        let (client, connector) = desk.bench.helper_with([Right::Microphone]);
        desk.client = client;
        let folder = TempDir::new("asked-voice");
        desk.app().data_folder = Some(folder.path().to_owned());
        let microphone = desk.app().fake_microphone.clone();
        Self {
            desk,
            connector,
            microphone,
            _folder: folder,
        }
    }

    /// Владелец отбирает у программы всё, что было сверх ступени `edit`, то есть микрофон.
    fn take_microphone_away(&mut self) {
        self.sets_rights([]);
    }

    fn give_microphone_back(&mut self) {
        self.sets_rights([Right::Microphone]);
    }

    /// Микрофон и всё остальное открыты на столько секунд от нынешней: срок считают по календарю, целыми секундами.
    fn microphone_for(&mut self, seconds: u64) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let access = Access {
            until: Some(now.as_secs() + seconds),
            ..Access::usual(Level::Edit)
        };
        self.applies(access.grants_with([Right::Microphone]));
    }

    fn sets_rights(&mut self, more: impl IntoIterator<Item = Right>) {
        self.applies(Access::usual(Level::Edit).grants_with(more));
    }

    fn applies(&mut self, grants: Vec<Grant>) {
        let host = self.desk.app().controller.host().clone();
        host.set_rights(&self.connector, Rights::read(&DiskFiles, grants));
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

impl Studio {
    /// Что система говорит об окне: свёрнуто ли оно и не закрыто ли целиком другими.
    fn system_says(&mut self, is_minimized: bool, is_occluded: bool) {
        let input = self.desk.window().harness.input_mut();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.minimized = Some(is_minimized);
        viewport.occluded = Some(is_occluded);
        self.step();
    }
}

/// Сколько секунд ждать подписи на экране.
fn waits_for_sight(seconds: u32) -> Studio {
    let mut studio = Studio::new();
    let app = studio.desk.app();
    app.change_settings(|own| own.voice.seen_within_seconds = seconds);
    studio
}

impl Studio {
    /// Программа просит записать голос, а `meanwhile` решает, какие кадры достанутся окну. Сам стенд не рисует ни одного.
    fn asks_while(&mut self, meanwhile: impl FnOnce(&mut Self)) -> Result<Value, Error> {
        let client = self.desk.client.clone();
        let errands = self.desk.app().errands.clone();
        std::thread::scope(|scope| {
            let asking = scope.spawn(move || client.act("voice.record", json!({})));
            let until = Instant::now() + PATIENCE;
            while errands.waiting() == 0 && !asking.is_finished() {
                assert!(Instant::now() < until, "просьба не дошла");
                std::thread::sleep(Duration::from_millis(1));
            }
            meanwhile(self);
            asking.join().unwrap()
        })
    }

    fn was_never_listened_to(&mut self) {
        // Кадры вернулись, а отказанная просьба уже не оживёт.
        for _ in 0..5 {
            self.step();
        }
        assert!(
            self.microphone.state().started.is_empty(),
            "микрофон включали"
        );
        assert!(self.desk.app().asked_voice.is_none());
        assert_eq!(
            (self.stage(), self.last()),
            (VoiceRecordingStage::Idle, None)
        );
        assert_eq!(self.desk.state().busy, None);
    }
}

fn is_hidden(asked: &Result<Value, Error>) -> bool {
    let refusal = asked.as_ref().err().and_then(Error::refusal);
    refusal.is_some_and(|refusal| refusal.reason.as_deref() == Some(reasons::WINDOW_HIDDEN))
}

/// Окно свернули с панели задач, и система ему об этом не сказала, только кадров больше не даёт: ни одного, или одного, в котором подпись нарисована, а на экран не попала. Микрофон не включают, а программе отвечают в
/// срок, хотя окно и ответить не может.
#[test]
fn a_window_without_frames_never_opens_the_microphone() {
    for frames in [0, 1] {
        let mut studio = waits_for_sight(1);
        let began = Instant::now();
        let asked = studio.asks_while(|studio| {
            for _ in 0..frames {
                studio.step();
                assert!(
                    studio.desk.app().asked_voice.is_some(),
                    "подпись нарисована"
                );
            }
        });
        assert!(is_hidden(&asked), "{frames}: {asked:?}");
        assert!(
            began.elapsed() >= Duration::from_secs(1),
            "срок из настроек"
        );
        // Кадров всё нет, а программа уже читает правду: записи не будет, и новая просьба ждёт показа, а не конца прежней.
        assert_eq!(studio.stage(), VoiceRecordingStage::Idle, "{frames}");
        assert_eq!(studio.desk.state().busy, None, "{frames}");
        let again = studio.desk.client.act("voice.record", json!({}));
        assert!(is_hidden(&again), "{frames}: {again:?}");
        studio.was_never_listened_to();
        if frames > 0 {
            let notice = studio.desk.app().state.last_notice.clone().unwrap();
            assert!(notice.contains("Helper asked") && notice.contains("stayed off"));
        }
        // Окно вернулось: та же просьба теперь исполнена.
        studio.desk.done("voice.record", json!({}));
        assert!(studio.microphone.is_microphone_open());
    }
}

/// Окно рисует кадр за кадром, а показа ни одного из них не было: стоят в очереди, выброшены, или спросить о них не у кого. Подпись человек увидел бы, вернувшись, но до этого его не слушают.
#[test]
fn frames_that_never_reach_the_screen_prove_nothing() {
    for fate in [FrameFate::Queued, FrameFate::Dropped, FrameFate::Unknown] {
        let mut studio = waits_for_sight(1);
        studio.desk.app().stand_screen.fate = fate;
        let microphone = studio.microphone.clone();
        let refusal = studio.desk.refused("voice.record", json!({}));
        assert_eq!(refusal, reasons::WINDOW_HIDDEN, "{fate:?}");
        assert!(microphone.state().started.is_empty());
        studio.was_never_listened_to();

        // Рука этого не ждёт: человек и так смотрит в окно.
        studio.desk.window().press(Modifiers::NONE, Key::R);
        assert_eq!(microphone.state().started.len(), 1);
    }
}

/// Пока подпись идёт на экран, видно, кто просит, микрофон выключен, а Escape или R отменяют запись так же, как на отсчёте.
#[test]
fn the_sign_comes_first_and_the_person_may_say_no() {
    for key in [Key::Escape, Key::R] {
        // Отказ по сроку здесь ни при чём, и занятая машина не должна успеть до него.
        let mut studio = waits_for_sight(30);
        studio.desk.app().stand_screen.fate = FrameFate::Queued;
        // Просьбы одной программы идут по очереди, и своё же чтение ждало бы ответа. Смотрит другая.
        let sees = vec![grant(Right::ReadProject)];
        let watcher = studio.desk.bench.guest("Watcher", sees);
        let asked = studio.asks_while(|studio| {
            studio.step();
            let told = watcher.voice_recording().unwrap();
            assert_eq!(told.stage, VoiceRecordingStage::Preparing);
            assert!(!told.is_microphone_open);
            let busy = watcher.window().unwrap().busy;
            assert_eq!(busy, Some(WindowBusy::VoiceRecording));
            let notice = studio.desk.app().state.last_notice.clone().unwrap();
            assert!(notice.contains("Helper"), "{notice}");
            studio.desk.window().press(Modifiers::NONE, key);
            let app = studio.desk.app();
            assert!(app.asked_voice.is_none(), "{key:?} не отменяет");
            assert!(app.voice.is_none(), "{key:?} начинает запись");
        });
        assert_eq!(asked.unwrap(), Value::Null, "{key:?}");
        assert_eq!(studio.last(), Some(VoiceRecordingEnd::Cancelled));
        assert_eq!(studio.stage(), VoiceRecordingStage::Idle);
        assert!(studio.microphone.state().started.is_empty());
    }
}

/// Кадры свёрнутому окну система может и давать, а человек отсчёта не видит. Микрофон при нём не включают, и программе названа причина.
#[test]
fn a_hidden_window_does_not_open_the_microphone() {
    let mut studio = Studio::new();
    for (is_minimized, is_occluded) in [(true, false), (false, true)] {
        studio.system_says(is_minimized, is_occluded);
        assert_eq!(
            studio.desk.refused("voice.record", json!({})),
            "window.hidden"
        );
        assert!(studio.microphone.state().started.is_empty());
        assert!(!studio.desk.app().state.microphone.is_lit());
    }
    studio.system_says(false, false);
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    // Свернули посреди записи: она идёт, а знак о ней остаётся в заголовке.
    studio.system_says(true, false);
    for _ in 0..20 {
        studio.step();
    }
    assert_eq!(studio.stage(), VoiceRecordingStage::Recording);
    assert!(studio.microphone.is_microphone_open());
    let app = studio.desk.app();
    assert!(app.window_title().contains("Microphone is on"));
    // Устройство закрылось без единого кадра окна, и знака больше нет.
    studio.microphone.state().is_asked_to_close = true;
    let app = studio.desk.app();
    assert_eq!(app.window_title(), app.config.copy.app_name);
}

/// Окно свернули кнопкой в его шапке. Wayland о свёрнутом окне молчит, и знает об этом только сама кнопка. Вернулось оно сразу с клавиатурой — ни одного кадра без неё не было, а окно всё равно
/// перед человеком.
#[test]
fn a_window_put_away_by_its_button_is_hidden_until_it_is_back() {
    let mut studio = Studio::new();
    studio.desk.window().harness.input_mut().focused = false;
    studio.desk.app().window_is_put_away();
    studio.step();
    assert_eq!(
        studio.desk.refused("voice.record", json!({})),
        "window.hidden"
    );
    studio.desk.app().window_is_put_away();
    studio.desk.window().harness.input_mut().focused = true;
    studio.step();
    studio.desk.done("voice.record", json!({}));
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

/// Право программы отобрали посреди записи: микрофон выключается сам, и на монтаж от её имени ничего не встаёт, а сказанное лежит в
/// папке записей. Возвращённое право прежней записи не оживляет.
#[test]
fn a_program_that_loses_the_microphone_is_not_recorded_further() {
    let mut studio = Studio::new();
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    studio.will_give(6.0);
    studio.take_microphone_away();
    studio.give_microphone_back();
    studio.steps_until(VoiceRecordingStage::Idle);
    let Some(VoiceRecordingEnd::Failed { refusal }) = studio.last() else {
        panic!("записи не видно конца: {:?}", studio.last());
    };
    assert_eq!(
        refusal.missing_right, None,
        "право уже вернули: {refusal:?}"
    );
    assert_eq!(studio.takes(), 0, "дубль встал без права");
    let notice = studio.desk.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("lost its right"), "{notice}");

    // Отобрали ещё на отсчёте — сказано ничего не было.
    studio.desk.done("voice.record", json!({}));
    studio.microphone.state().phase = RecordingPhase::Recording;
    studio.steps_until(VoiceRecordingStage::Counting);
    studio.take_microphone_away();
    studio.steps_until(VoiceRecordingStage::Idle);
    assert_eq!(studio.last(), Some(VoiceRecordingEnd::Cancelled));
    assert_eq!(studio.takes(), 0);
}

/// Свёрнутому окну кадров не дают, а микрофон всё равно закрывается: и когда право отобрали, и когда вышел его срок. Настоящий микрофон спрашивает об этом из своего потока
/// (`media-engine`, `a_cutoff_closes_the_microphone_without_anyone_asking`), здесь проверено, что окно дало ему, чем спрашивать.
#[test]
fn the_microphone_closes_without_a_frame_of_the_window() {
    let mut studio = Studio::new();
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    assert!(studio.microphone.is_microphone_open());
    studio.take_microphone_away();
    assert!(!studio.microphone.is_microphone_open(), "право отобрали");

    let mut studio = Studio::new();
    // С запасом: отсчёт под нагрузкой не должен сам выйти за срок.
    studio.microphone_for(6);
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    assert!(studio.microphone.is_microphone_open());
    let patience = Instant::now() + Duration::from_secs(20);
    while studio.microphone.is_microphone_open() {
        assert!(Instant::now() < patience, "срок вышел, а микрофон открыт");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Программу отключили в соседнем окне, а новость об этом потерялась. Пока она пишет голос, права сверяют каждую секунду, и микрофон закрывается почти сразу, а не когда до списка дойдёт редкий
/// взгляд. Кадров окно всё это время не рисует.
#[test]
fn a_program_turned_off_in_another_window_is_not_listened_to() {
    let home = TempDir::new("voice-elsewhere");
    let file = home.file("workspace.toml");
    std::fs::write(&file, "version = 2\n").unwrap();
    let window = || Window::with_settings(SettingsHome::at(file.clone()));
    let mut studio = Studio::at(Desk::around(window()));
    let mut elsewhere = window();
    let _lost = Deaf::lost(home.path());
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    studio.will_give(6.0);
    assert!(studio.microphone.is_microphone_open());
    let off = DoorAction::Disconnect(studio.connector.clone());
    elsewhere.app().door.carry_out(off).unwrap();
    let began = Instant::now();
    while studio.microphone.is_microphone_open() {
        assert!(began.elapsed() < Duration::from_secs(5), "всё ещё слушают");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Спросить, как идёт запись, программе уже не дадут: смотрят само окно.
    studio.desk.window().wait_until("конца записи", |window| {
        window.app().voice.is_none()
    });
    assert_eq!(studio.takes(), 0, "дубль встал без права");
}

/// Диск задумался, окно записи не дождалось, а право отобрали, пока файл дописывался: позже на монтаж он не встаёт.
#[test]
fn a_take_the_disk_held_past_the_right_is_kept_aside() {
    let mut studio = Studio::new();
    studio.desk.done("voice.record", json!({}));
    studio.counts_down();
    studio.microphone.state().holds_on = true;
    let app = studio.desk.app();
    app.last_work.ends_within(Duration::ZERO);
    app.keep_voice_take_now();
    assert_eq!(app.leaving_voices.len(), 1);
    studio.take_microphone_away();
    studio.microphone.state().holds_on = false;
    let path = studio.microphone.state().started.last().unwrap().clone();
    let take = Take::whole(path, MediaTime::from_secs_f64(6.0), Instant::now());
    studio.microphone.state().phase = RecordingPhase::Finished(take);
    for _ in 0..200 {
        studio.step();
        if studio.desk.app().leaving_voices.is_empty() {
            break;
        }
    }
    assert!(studio.desk.app().leaving_voices.is_empty());
    assert_eq!(studio.takes(), 0, "дубль встал без права");
    assert!(matches!(
        studio.last(),
        Some(VoiceRecordingEnd::Failed { .. })
    ));
    let notice = studio.desk.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("lost its right"), "{notice}");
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
    assert!(matches!(voice.unwrap().started_by(), StartedBy::Person));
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
