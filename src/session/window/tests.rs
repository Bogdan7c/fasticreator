//! Порт окна без самого окна: снимок, место показа между кадрами, пределы человека и служба, у которой окна нет.
use super::{
    super::{ClientSettings, project::Asker},
    described, *,
};
use crate::model::time::Time;
use media_engine::recording::MicrophoneSign;
use operations::Content;
use protocol::{
    ObjectId, Place, VariantId,
    window::{
        ChosenObjects, ChosenWords, ClipTool, OpenObjects, PlayerSound, PlayerState, WindowState,
        WindowTools,
    },
};
use serde_json::json;
use std::collections::BTreeSet;

fn state(busy: Option<WindowBusy>) -> WindowState {
    WindowState {
        version: 1,
        place: Place::root(VariantId::MAIN),
        player: PlayerState {
            at: "1s".to_owned(),
            is_playing: true,
            rate: 1.0,
            until: None,
            sound: PlayerSound::Heard,
            is_without_gaps: false,
        },
        range: None,
        chosen: ChosenObjects {
            clips: vec![ObjectId::Clip(3)],
            words: Some(ChosenWords {
                from: "1s".to_owned(),
                to: "2s".to_owned(),
                text: Some("секрет".to_owned()),
            }),
            ..ChosenObjects::default()
        },
        open: OpenObjects::default(),
        tools: WindowTools {
            on_clips: ClipTool::Select,
            on_frame: None,
            links_clips: true,
            closes_gaps: true,
            records_motion_of: None,
        },
        export: None,
        busy,
    }
}

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn walking(rate: f64, end: f64, since: Instant) -> WindowTold {
    WindowTold {
        walk: Some(Walk {
            from: seconds(3.0),
            since,
            rate,
            end: seconds(end),
        }),
        ..standing(None)
    }
}

fn standing(busy: Option<WindowBusy>) -> WindowTold {
    let state = state(busy);
    WindowTold {
        player: state.player.clone(),
        state: Arc::new(state),
        here_since: 1,
        walk: None,
    }
}

/// Место считают заново для каждого чтения, вперёд и назад, и за конец оно не уходит: там показ уже стоит.
#[test]
fn the_playhead_goes_on_between_frames() {
    let since = Instant::now();
    let after = |told: &WindowTold, passed: f64| {
        let now = since + Duration::from_secs_f64(passed);
        let player = told.seen_by(Content::Shown, now).player;
        (player.at, player.is_playing)
    };
    let forward = walking(2.0, 8.0, since);
    assert_eq!(after(&forward, 0.0), ("3s".to_owned(), true));
    assert_eq!(after(&forward, 1.25), ("5.5s".to_owned(), true));
    assert_eq!(after(&forward, 1.000_3), ("5s".to_owned(), true));
    assert_eq!(after(&forward, 60.0), ("8s".to_owned(), false));
    let backward = walking(-1.0, 1.0, since);
    assert_eq!(after(&backward, 1.5), ("1.5s".to_owned(), true));
    assert_eq!(after(&backward, 60.0), ("1s".to_owned(), false));
    // Измерили чуть позже, чем спросили: назад во времени плейхед не прыгает.
    let ahead = walking(1.0, 8.0, since + Duration::from_secs(1));
    assert_eq!(after(&ahead, 0.0), ("3s".to_owned(), true));
}

#[test]
fn texts_and_names_are_hidden_without_the_right() {
    let told = walking(1.0, 8.0, Instant::now());
    let words = |content| {
        let state = told.seen_by(content, Instant::now());
        state.chosen.words.unwrap().text
    };
    assert_eq!(words(Content::Shown).as_deref(), Some("секрет"));
    assert_eq!(words(Content::Hidden), None);
}

/// До первого снимка окно не готово. Занятому отказывают сразу, а указать можно и под рукой: ничего начатого это не касается.
#[test]
fn readiness_is_judged_by_the_last_picture() {
    let desk = Arc::<WindowDesk>::default();
    let port = WindowPort::new(desk.clone(), Arc::default(), Box::new(|| Duration::ZERO));
    let reason = |action| {
        Actions::ready(&port, action)
            .err()?
            .reason
            .map(String::from)
    };
    assert_eq!(reason(PLAY), Some(reasons::WINDOW_NOT_READY.to_owned()));
    let busy = Some(reasons::WINDOW_BUSY.to_owned());
    for doing in [
        WindowBusy::Gesture,
        WindowBusy::Crop,
        WindowBusy::Typing,
        WindowBusy::MotionRecording,
        WindowBusy::Question,
        WindowBusy::VoiceRecording,
    ] {
        desk.tell(standing(Some(doing)));
        // Чью запись останавливают, узнают у неё самой.
        assert_eq!(reason(STOP_RECORDING), None, "{doing:?}");
        for action in [PLAY, PAUSE, SEEK, RECORD] {
            assert_eq!(reason(action), busy, "{action} {doing:?}");
        }
        assert_eq!(reason(POINT), None, "{doing:?}");
    }
    desk.tell(standing(None));
    assert_eq!(reason(PLAY), None);
}

/// Смотревший на снимок до перехода видел другое место. Не назвал снимка — смотрел на нынешний.
#[test]
fn a_picture_of_another_place_is_too_old() {
    let told = WindowTold {
        here_since: 5,
        ..standing(None)
    };
    let here = Ok(Place::root(VariantId::MAIN));
    for version in [None, Some(5), Some(9)] {
        assert_eq!(told.place_seen_at(version), here);
    }
    let refusal = told.place_seen_at(Some(4)).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_MOVED));
    assert_eq!(
        refusal.details["place"],
        json!(Place::root(VariantId::MAIN))
    );
}

/// Что описано, то и разбирают: у каждого действия есть вход, и лишнего поля он не проглотит.
#[test]
fn every_described_action_is_read() {
    let described = described::actions();
    let ids: BTreeSet<&str> = described.iter().map(|own| own.id.as_str()).collect();
    assert_eq!(ids.len(), described.len());
    for action in &described {
        assert!(described::is_action(&action.id), "{}", action.id);
        let broken = WindowWish::read(&action.id, &json!({ "nonsense": 1 })).unwrap_err();
        let reason = broken.reason.as_deref();
        assert_eq!(reason, Some(reasons::MESSAGE_MALFORMED), "{}", action.id);
        let can_move = action.refusals.contains(&reasons::WINDOW_MOVED.to_owned());
        let is_about_place = ![PAUSE, STOP_RECORDING].contains(&action.id.as_str());
        assert_eq!(can_move, is_about_place, "{}", action.id);
        let is_told_busy = action.refusals.contains(&reasons::WINDOW_BUSY.to_owned());
        assert_eq!(is_told_busy, described::waits_for_the_hand(&action.id));
    }
    let unknown = WindowWish::read("window.dance", &json!({})).unwrap_err();
    assert_eq!(unknown.reason.as_deref(), Some(reasons::ACTION_UNKNOWN));
    assert_eq!(WindowWish::read(PAUSE, &Value::Null), Ok(WindowWish::Pause));
}

/// У службы окна нет: в списке этих имён нет, а на прямой вопрос отвечают причиной. Незнакомое имя так и остаётся незнакомым.
#[test]
fn a_service_has_no_window() {
    assert!(Actions::list(&NoWindow).is_empty() && Readings::list(&NoWindow).is_empty());
    let reason = |refusal: Option<Refusal>| refusal?.reason.map(String::from);
    let absent = Some(reasons::WINDOW_ABSENT.to_owned());
    for action in described::actions() {
        assert_eq!(reason(Actions::why_absent(&NoWindow, &action.id)), absent);
    }
    for query in [STATE, VOICE, CONTROLS] {
        assert_eq!(reason(Readings::why_absent(&NoWindow, query)), absent);
    }
    assert!(Actions::why_absent(&NoWindow, "window.dance").is_none());
    assert!(Readings::why_absent(&NoWindow, "window.dance").is_none());
}

/// Как часто рассказывать, решает человек. Нелепое число из файла встаёт на край.
#[test]
fn the_pace_comes_from_the_settings() {
    let usual = ClientSettings::default().of_window();
    assert_eq!(usual.changes, Duration::from_millis(100));
    assert_eq!(usual.playhead, Duration::from_millis(250));
    let set = ClientSettings {
        window_milliseconds: 0,
        playhead_milliseconds: 0,
        ..ClientSettings::default()
    };
    let set = set.of_window();
    assert_eq!(set.changes, Duration::ZERO, "без предела");
    assert_eq!(set.playhead, Duration::from_millis(16));
}

/// Программа, которую пустили к окну.
fn asker() -> Asker {
    let host = crate::session::open(
        crate::model::project::Project::new(Default::default()),
        &ClientSettings::default(),
        Default::default(),
    );
    let session = host.unwrap().session();
    let owner = crate::session::connect_window(&session).unwrap().link;
    Asker {
        allowed: None,
        client: owner.client(),
        operation: protocol::OperationId::new("one").unwrap(),
        project: session.view(owner).unwrap().project,
        place: Place::root(VariantId::MAIN),
    }
}

/// Окно спит: просьбу забирают назад, и потом она не исполнится неожиданно.
#[test]
fn a_wish_nobody_took_is_taken_back() {
    let errands = Errands::for_tests(Duration::from_millis(1));
    let refusal = errands.ask_window(WindowWish::Pause, asker()).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
    assert!(errands.take().is_none());
}

/// Начать успевает кто-то один. Отказали программе — окно начать уже не вправе, даже если просьба у него в руках; начало окно — программа дождётся конца, сколько бы он ни шёл.
#[test]
fn a_wish_in_sight_is_begun_or_refused_but_never_both() {
    let errands = Errands::for_tests(Duration::from_secs(60));
    let ask_for = |within| {
        let wish = WindowWish::Record(RecordVoice::default());
        errands.ask_window_in_sight(wish, asker(), within)
    };
    // Столько хватит и занятой машине, чтобы взяться за просьбу раньше, чем её заберут назад.
    let ask = || ask_for(Duration::from_secs(2));
    let take = || {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(errand) = errands.take() {
                return errand.answer;
            }
            assert!(Instant::now() < until, "просьба не дошла");
            std::thread::yield_now();
        }
    };
    let hidden = |asked: Result<(), Refusal>| {
        assert_eq!(
            asked.unwrap_err().reason.as_deref(),
            Some(reasons::WINDOW_HIDDEN)
        );
    };
    // Никто её не взял, или взял и не успел.
    hidden(ask_for(Duration::from_millis(50)));
    assert_eq!(errands.waiting(), 0);
    std::thread::scope(|scope| {
        let asking = scope.spawn(ask);
        let answer = take();
        hidden(asking.join().unwrap());
        assert!(answer.is_given_up() && !answer.begin(), "поздно");
    });
    // Окно назвало, что мешает: выйдет срок — скажут это, а не общее «не видно».
    std::thread::scope(|scope| {
        let asking = scope.spawn(ask);
        let answer = take();
        answer.is_held_up_by(Some(busy_with(WindowBusy::Question)));
        let refusal = asking.join().unwrap().unwrap_err();
        assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
    });
    std::thread::scope(|scope| {
        let asking = scope.spawn(|| {
            errands.ask_window_in_sight(WindowWish::Pause, asker(), Duration::from_secs(60))
        });
        let answer = take();
        assert!(answer.begin() && !answer.is_given_up());
        answer.give(Ok(()));
        assert_eq!(asking.join().unwrap(), Ok(()));
    });
}

/// Устройство велели закрыть, а оно не отпускает. «Остановлено» программе не говорят: её всё ещё слушают. Отпустило — ответ другой, и ни окна, ни его кадра для этого не было.
#[test]
fn a_device_that_does_not_let_go_is_not_called_stopped() {
    let desk = Arc::<WindowDesk>::default();
    desk.tell(standing(Some(WindowBusy::VoiceRecording)));
    let errands = Arc::new(Errands::for_tests(Duration::from_millis(50)));
    let port = WindowPort::new(desk.clone(), errands.clone(), Box::new(|| Duration::ZERO));
    let Asker {
        client,
        operation,
        project,
        ..
    } = asker();
    let asked = Asked {
        client,
        operation,
        project,
        variant: VariantId::MAIN,
        frozen: Vec::new(),
        remembered: None,
        files: Vec::new(),
        rights: Vec::new(),
        warrant: None,
        jobs_at_most: 1,
    };
    let own = asked.client;
    let held = HeldVoice::by(asked.operation.clone(), move |client| client == own);
    desk.holds_voice(&held);
    let is_on = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let light = Arc::clone(&is_on);
    held.listens(DeviceSigns {
        light: Arc::new(
            move || match light.load(std::sync::atomic::Ordering::SeqCst) {
                true => MicrophoneSign::On,
                false => MicrophoneSign::Off,
            },
        ),
        speech: Arc::new(|| false),
    });
    let stops = || port.perform(&asked, STOP_RECORDING, &Value::Null);
    assert_eq!(
        stops().map(drop),
        Err(busy_with(WindowBusy::VoiceRecording))
    );
    assert!(held.is_stopped());
    is_on.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(stops().is_ok());
    assert_eq!(errands.waiting(), 0, "окна об этом не просят");
}
