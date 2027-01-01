#![allow(clippy::unwrap_used)]
//! Помощь проверкам, которым важно, что служба решила о масках, и сама кнопка «Cut out».
use crate::{
    app::{
        EditorApp,
        editing_tests::Window,
        object_desk::tests::{click, is_shown, middle, ready, ready_in, start_picking},
    },
    engine::{cache_care::CacheKind, mask_making::fake::MakingProgress},
    session::services::objects::masks::{FilmState, cover::COVER, cut_out::CUT_OUT},
    state::{player::PreviewStatus, settings_window::SettingsPage},
    test_support::TempDir,
    ui::editor_request::EditorActionRequest,
};
use egui::Modifiers;
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    cutouts::{Check, Manner},
    error::EngineError,
    render::LayerIssue,
    timeline::CutoutNeed,
};
use std::time::{Duration, Instant};

/// Службы узнали обо всём, что уже случилось, и взялись за то, за что берутся. Спрашивают их кругами: круг, начатый после просьбы, видит всё, что было до неё.
pub(in crate::app) fn heard(window: &mut Window) {
    window.settle();
    for _ in 0..2 {
        let rounds = |window: &mut Window| {
            let masks = window.app().engine_ports.objects().masks();
            [masks.cutouts.rounds(), masks.covers.rounds()]
        };
        let before = rounds(window);
        // Просьба никому: она только будит того, кто спрашивает службы.
        window.app().engine_ports.afresh().service("nobody");
        window.wait_until("службы услышали", |window| {
            let now = rounds(window);
            now[0] > before[0] && now[1] > before[1]
        });
    }
    window.wait_until("службы взялись", |window| {
        let app = window.app();
        let works = app.engine_ports.works();
        let state = app.fake_masks.state();
        let is_settled = |action, is_making| is_making || !works.is_making(action);
        is_settled(CUT_OUT, !state.cutting.is_empty())
            && is_settled(COVER, !state.veiling.is_empty())
    });
}

/// Что вырезают прямо сейчас.
pub(in crate::app) fn cutting(window: &mut Window) -> Option<(CutoutNeed, Manner)> {
    heard(window);
    window.app().fake_masks.state().cutting.first().cloned()
}

/// Всё, что нужно маскам монтажа, одно за другим, как это делает служба.
pub(in crate::app) fn all_needs(window: &mut Window) -> Vec<CutoutNeed> {
    let before = window.app().fake_masks.state().progress.clone();
    heard(window);
    {
        let mut state = window.app().fake_masks.state();
        state.progress = Some(MakingProgress::Ready);
    }
    heard(window);
    window.app().fake_masks.state().begun.clear();
    window.app().engine_ports.afresh().all();
    heard(window);
    let needs = {
        let mut state = window.app().fake_masks.state();
        state.progress = before;
        std::mem::take(&mut state.begun)
    };
    // Дальше всё идёт как шло.
    window.app().engine_ports.afresh().all();
    heard(window);
    needs
}

/// Так идёт счёт, и окно это показывает.
pub(in crate::app) fn makes(window: &mut Window, progress: MakingProgress, shows: &str) {
    heard(window);
    window.app().fake_masks.state().progress = Some(progress);
    window.wait_until(shows, |window| is_shown(window, shows));
}

/// Счёт кончен.
pub(in crate::app) fn finishes(window: &mut Window) {
    heard(window);
    window.app().fake_masks.state().progress = Some(MakingProgress::Ready);
    window.wait_until("готовой маски", |window| {
        !is_shown(window, "Cutting out")
    });
}

/// Велённое видно в общей полосе и останавливается оттуда. Остановил человек — сама служба за эту маску не берётся, хотя за остальные берётся сразу; попросил — берётся снова.
#[test]
fn a_stopped_mask_is_left_until_asked_again() {
    let (mut window, _) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    let failure = EngineError::NothingToTrack;
    makes(
        &mut window,
        MakingProgress::Failed(failure),
        "The object was not found",
    );
    window.app().fake_masks.state().progress = Some(MakingProgress::Working(0.3));
    window.click("Try again");
    window.wait_until("новой попытки", |window| {
        is_shown(window, "Cutting out… 15%") || is_shown(window, "Cutting out… 30%")
    });
    // Велённое и собственный почин службы — одна работа, и останавливать нужно одну.
    assert_eq!(window.app().fake_masks.state().cutting.len(), 1);
    let stop = "Stop: Cutting out an object";
    window.wait_until("кнопки в общей полосе", |window| {
        window.harness.query_by_label(stop).is_some()
    });
    window.click(stop);
    window.wait_until("остановки", |window| {
        window.app().cutouts.awaited.is_empty()
    });
    assert_eq!(cutting(&mut window), None);
    assert!(!is_shown(&window, "Cutting out"));
    window.click("Cut out");
    window.wait_until("новой просьбы", |window| {
        is_shown(window, "Cutting out")
    });
    assert!(cutting(&mut window).is_some());
}

/// Велённую маску остановила чужая программа, а окно свёрнуто, и кадров у него нет. Служба её отпускает и сама заново не берётся.
#[test]
fn a_mask_stopped_elsewhere_is_left_without_frames_too() {
    let (mut window, _) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    window.app().fake_masks.state().progress =
        Some(MakingProgress::Failed(EngineError::NothingToTrack));
    window.wait_until("неудачи", |window| {
        is_shown(window, "The object was not found")
    });
    window.app().fake_masks.state().progress = Some(MakingProgress::Working(0.3));
    window.click("Try again");
    window.wait_until("новой попытки", |window| {
        is_shown(window, "Cutting out…")
    });
    let (of, work) = {
        let own = &window.app().cutouts.awaited[0];
        (own.of, own.work.clone())
    };
    window.wait_until("билета с работой", |_| work.is_placed());
    let job = work.job().unwrap();
    window.app().controller.cancel_job(job);
    let state = |app: &EditorApp| app.cutout_state(of);
    window.wait_while_minimized("остановки", |app| {
        app.controller.work_state(&work).is_over() && state(app) == Some(FilmState::Waiting)
    });
    let until = Instant::now() + Duration::from_millis(300);
    window.wait_while_minimized("покоя", |app| {
        assert_eq!(state(app), Some(FilmState::Waiting), "взялась снова");
        Instant::now() > until
    });
    window.settle();
    assert_eq!(cutting(&mut window), None);
}

/// Сами за маски не берутся, а готовая испортилась. Готовой её больше не называют: видна кнопка, и вырезает снова человек.
#[test]
fn a_damaged_mask_shows_its_button_when_nothing_starts_by_itself() {
    let (mut window, _) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    finishes(&mut window);
    window
        .app()
        .change_settings(|chosen| chosen.object_masks.start_at_once = false);
    heard(&mut window);
    assert!(!is_shown(&window, "Cut out"));
    let clip = window.app().document().tracks()[0].clips()[0].id();
    let damaged = LayerIssue {
        clip: clip.value(),
        error: EngineError::FilmDamaged("/cache/film".into()),
    };
    window.app().fake_playback().state().issues = vec![damaged];
    window.app().fake_masks.state().progress = Some(MakingProgress::Working(0.3));
    window.seek(1.0);
    window.app().fake_playback().state().issues = Vec::new();
    window.wait_until("кнопки", |window| is_shown(window, "Cut out"));
    assert_eq!(cutting(&mut window), None, "само ничего не началось");
    window.click("Cut out");
    window.wait_until("новой просьбы", |window| {
        is_shown(window, "Cutting out")
    });
    let (_, how) = cutting(&mut window).unwrap();
    assert_eq!(how.check, Check::EveryFrame);
    finishes(&mut window);
}

/// Показ не прочёл кадр готовой маски. Картинка при этом цела, как могла, поэтому плеер ни на что не жалуется, а у маски снова строка счёта.
#[test]
fn a_mask_damaged_on_the_disk_is_counted_again_in_front_of_the_person() {
    let (mut window, _) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    finishes(&mut window);
    heard(&mut window);
    window.app().fake_masks.state().progress = Some(MakingProgress::Working(0.3));
    let sees = |window: &mut Window, issues: Vec<LayerIssue>| {
        window.app().fake_playback().state().issues = issues;
    };
    let damaged = LayerIssue {
        clip: 1,
        error: EngineError::FilmDamaged("/cache/film".into()),
    };
    sees(&mut window, vec![damaged]);
    window.seek(1.0);
    window.wait_until("нового счёта", |window| {
        is_shown(window, "Cutting out…")
    });
    let (_, how) = cutting(&mut window).unwrap();
    assert_eq!(how.check, Check::EveryFrame);
    assert_eq!(window.app().state.last_notice, None);
    let status = window.app().state.player.preview_status();
    assert_ne!(status, PreviewStatus::Failed);
    sees(&mut window, Vec::new());
    finishes(&mut window);
}

/// Кеш очистили в настройках, пока маску вырезали. Полки у уборки и у службы одни, поэтому вырезают сначала: иначе «готово» сказали бы о файле, которого уже нет.
#[test]
fn clearing_the_cache_while_a_mask_is_cut_begins_it_anew() {
    let home = TempDir::new("cleared-under-a-mask");
    let films = home.path().join(CacheKind::Cutouts.folder());
    std::fs::create_dir_all(&films).unwrap();
    let film = films.join("00000000000000aa");
    std::fs::write(&film, vec![0; 2_500_000]).unwrap();
    let (mut window, _) = ready_in(Window::with_cache(home.path().to_owned()));
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    assert!(cutting(&mut window).is_some());
    let begun = |window: &mut Window| window.app().fake_masks.state().begun.len();
    let before = begun(&mut window);

    let context = window.harness.ctx.clone();
    let open = EditorActionRequest::OpenSettings;
    window.app().invoke_editor_action(open, &context);
    window.app().state.settings.page = SettingsPage::Storage;
    window.wait_until("кнопки очистки", |window| {
        window.harness.query_by_label("Clear").is_some()
    });
    window.click("Clear");
    window.wait_until("очистки", |_| !film.exists());
    window.wait_until("нового начала", |window| begun(window) > before);
    window.app().state.settings.close();
    finishes(&mut window);
}
