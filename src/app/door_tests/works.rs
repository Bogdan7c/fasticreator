//! Службы, когда за одним проектом и человек, и чужая программа: заказывают одно и то же, видят работу друг друга и не мешают друг другу.
use super::*;
use crate::{
    editor::DocumentOrigin,
    library::LibraryTab,
    model::sound_care::LoudnessTarget,
    model::{
        ids::{MediaId, TrackId},
        project::Project,
    },
    session::works::fake::{ENDLESS, older_spoken_film_from, spoken_film, spoken_film_from, voice},
    state::{player::TransportAction, track_tool::NetworkView, works::WorkStage},
    ui::{file_menu::FileMenuChoice, left_library::TranscriptAction},
};
use client::protocol::{Job, JobState, Refusal};

const HOLDER: &str = "edgetam";
const SURFACES: &str = "da3-base";

/// Окно с монтажом, в котором говорит голос.
fn with_a_voice() -> Bench {
    let mut bench = Bench::new();
    let app = bench.window.app();
    app.replace_document(spoken_film().0, DocumentOrigin::New);
    bench.window.settle();
    bench
}

fn master(bench: &mut Bench) -> f64 {
    let settings = bench.window.app().document().settings();
    settings.audio().master().db()
}

fn notice(bench: &mut Bench) -> String {
    bench
        .window
        .app()
        .state
        .last_notice
        .clone()
        .unwrap_or_default()
}

/// Просьбу окна составляют в стороне. Ждёт, пока из неё выйдет работа.
fn wait_for_balance(client: &Client) {
    let deadline = Instant::now() + PATIENCE;
    let is_balance = |job: &Job| job.kind == "sound.balance";
    while !client.situation().unwrap().jobs.iter().any(is_balance) {
        assert!(Instant::now() < deadline, "баланс так и не заказан");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Ждёт, пока работа этого рода кончится в ядре. Кадров окна не даёт.
fn wait_for_end(client: &Client, kind: &str) {
    let deadline = Instant::now() + PATIENCE;
    let is_over = |job: &Job| job.kind == kind && job.state.is_over();
    while !client.situation().unwrap().jobs.iter().any(is_over) {
        assert!(
            Instant::now() < deadline,
            "работа {kind} так и не кончилась"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Чужая программа правит сам монтаж: от голоса остаётся первая его половина.
fn shortens(client: &Client, clip: u64) {
    let revision = client.situation().unwrap().revision;
    let edit = client.edit(Place::root(VariantId(1)), revision);
    let input = json!({ "clip": format!("clip:{clip}"), "edge": "end", "at": "6s" });
    edit.command("clip.trim", input).send().unwrap();
}

/// Программа заказывает баланс, человек тем временем ставит метку: остаётся и то, и другое, а его `Ctrl+Z` чужого не снимает.
#[test]
fn a_person_goes_on_while_a_program_balances() {
    let mut bench = with_a_voice();
    let helper = bench.helper();
    let before = master(&mut bench);
    let job = helper.order("sound.balance", json!({ "loudness": -16.0 }));
    mark_by_hand(bench.window.app(), 1.0);
    let done = helper.wait_for_job(job.unwrap().job, |_| ()).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    bench.window.settle();
    let after = master(&mut bench);
    assert_ne!(after, before, "чужой баланс на экране");
    assert_eq!(bench.markers(), 1);
    bench.window.app().apply_actions(vec![EditorAction::Undo]);
    bench.window.settle();
    assert_eq!(bench.markers(), 0);
    assert_eq!(master(&mut bench), after);
}

/// Готовое ждёт руки, а под рукой чужая программа укорачивает голос: посчитанное устарело, и окно само считает заново. Человек ждал баланса
/// того, что звучит теперь.
#[test]
fn the_window_balances_again_what_sounds_different_now() {
    let mut bench = with_a_voice();
    let helper = bench.helper();
    let app = bench.window.app();
    let voice = app.document().tracks()[0].clips()[0].id().value();
    app.controller.begin_gesture().unwrap();
    app.balance_sound(LoudnessTarget::Podcast);
    wait_for_balance(&helper);
    shortens(&helper, voice);
    bench.window.settle();
    assert!(bench.window.app().state.balance_progress.is_some());
    drop(bench.window.app().controller.cancel_gesture());
    bench.window.wait_until("баланс", |window| {
        window.app().state.balance_progress.is_none()
    });
    let said = notice(&mut bench);
    assert!(said.starts_with("Sound balanced at -1"), "{said}");
}

/// Открыли другой проект: расчёт для прежнего ничего в нём не меняет и ничего о себе не говорит.
#[test]
fn another_project_forgets_the_balance() {
    let mut bench = with_a_voice();
    let app = bench.window.app();
    app.controller.begin_gesture().unwrap();
    app.balance_sound(LoudnessTarget::Podcast);
    app.replace_document(spoken_film().0, DocumentOrigin::New);
    let before = master(&mut bench);
    let said = notice(&mut bench);
    for _ in 0..20 {
        bench.window.settle();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bench.window.app().state.balance_progress, None);
    assert_eq!(master(&mut bench), before);
    assert_eq!(notice(&mut bench), said);
}

/// Человек нажал «скачать», а программа просит то же: качают один раз, полосу видит человек, и готово у обоих. Окну о скачанном чужим
/// отдельно говорить не надо.
#[test]
fn one_download_serves_the_person_and_the_program() {
    let mut bench = Bench::new();
    let helper = bench.helper_with([Right::Network]).0;
    let models = bench.window.app().fake_models.clone();
    let input = json!({ "models": [HOLDER, SURFACES] });
    let ordered = helper.order("models.fetch", input).unwrap();
    models.wait_for(HOLDER);
    let app = bench.window.app();
    app.tracking_network.fetch(&app.controller);
    bench.window.settle();
    models.bring(HOLDER, 23_000_000);
    let is_shown = |window: &mut Window| {
        let network = &window.app().state.track_tool.network;
        matches!(network, NetworkView::Downloading { done, .. } if *done > 0)
    };
    models.bring(HOLDER, 30_000_000);
    bench.window.wait_until("доля у человека", |window| {
        models.put(HOLDER, model_store::Presence::Partial { bytes: 30_000_000 });
        models.bring(HOLDER, 30_000_000);
        is_shown(window)
    });
    models.finish(HOLDER, Ok(()));
    models.finish(SURFACES, Ok(()));
    let done = helper.wait_for_job(ordered.job, |_| ()).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }));
    bench.window.wait_until("готово у человека", |window| {
        window.app().state.track_tool.network == NetworkView::Settled
    });
    assert_eq!(models.started(), [HOLDER, SURFACES]);
}

/// Модели скачала программа, а человек ни о чём не просил: предложение скачать уходит само.
#[test]
fn a_model_fetched_by_a_program_is_ready_for_the_person() {
    let mut bench = Bench::new();
    let helper = bench.helper_with([Right::Network]).0;
    let models = bench.window.app().fake_models.clone();
    let network = |window: &mut Window| window.app().state.track_tool.network.clone();
    let offered = network(&mut bench.window);
    assert!(
        matches!(offered, NetworkView::Missing { .. }),
        "{offered:?}"
    );
    let input = json!({ "models": [HOLDER, SURFACES] });
    helper.order("models.fetch", input).unwrap();
    models.finish(HOLDER, Ok(()));
    models.finish(SURFACES, Ok(()));
    bench.window.wait_until("сети на месте", |window| {
        network(window) == NetworkView::Settled
    });
}

/// Скачивать модели программе разрешает человек, переключателем на странице Connections. Забрал право — следующий заказ не возьмут, а
/// начатое по нему скачивание остановлено.
#[test]
fn the_person_lets_a_program_download_models() {
    const MODELS: &str = "Download models";
    let mut bench = Bench::new();
    let (helper, _) = bench.helper_with([]);
    let models = bench.window.app().fake_models.clone();
    let app = bench.window.app();
    app.open_settings();
    app.state.settings.page = SettingsPage::Connections;
    bench.window.settle();
    bench.window.click("Change…");
    let toggle = |bench: &mut Bench| {
        let words = bench.window.harness.get_all_by_label(MODELS).next();
        words.unwrap().scroll_to_me();
        bench.window.settle();
        bench.window.click_control(MODELS);
        bench.window.settle();
    };
    let order = || helper.order("models.fetch", json!({ "models": [HOLDER] }));
    let missing = |bench: Result<client::Ordered, Error>| {
        let error = bench.unwrap_err();
        error.refusal().unwrap().missing_right
    };
    assert_eq!(missing(order()), Some(Right::Network));
    toggle(&mut bench);
    let job = order().unwrap().job;
    models.wait_for(HOLDER);
    let known = &bench.window.app().door_view().connectors[0];
    assert_eq!(known.access.as_ref().unwrap().level, Level::Edit);
    toggle(&mut bench);
    models.wait_for_quiet();
    let ended = helper.wait_for_job(job, |_| ()).unwrap();
    assert!(!matches!(ended.state, JobState::Done { .. }), "{ended:?}");
    assert_eq!(missing(order()), Some(Right::Network));
}

/// Владелец останавливает чужую работу, и программа узнаёт об этом.
#[test]
fn the_person_stops_the_work_of_a_program() {
    let mut bench = Bench::new();
    let helper = bench.helper_with([Right::Network]).0;
    let models = bench.window.app().fake_models.clone();
    let ordered = helper.order("models.fetch", json!({ "models": [HOLDER] }));
    let job = ordered.unwrap().job;
    models.wait_for(HOLDER);
    let app = bench.window.app();
    let (session, person) = app.controller.line_for_reading();
    session.cancel_job(person, job).unwrap();
    let ended: Job = helper.wait_for_job(job, |_| ()).unwrap();
    assert_eq!(ended.state, JobState::Cancelled);
    models.wait_for_quiet();
}

/// Файл пропал с диска, и нашла его чужая программа: окно больше не зовёт его потерянным.
#[test]
fn a_file_found_by_a_program_is_not_lost_for_the_window() {
    let (mut bench, helper, media, found) = with_a_lost_file();
    assert_eq!(lost(&mut bench), [media]);
    let input = json!({ "media": format!("media:{}", media.value()), "path": found });
    let ordered = helper.order("media.source.relink", input).unwrap();
    let done = helper.wait_for_job(ordered.job, |_| ()).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    bench.window.wait_until("файл на месте", |window| {
        window.app().save.unresolved_sources().is_empty()
    });
    let shown = bench.window.app().document().media_source(media).unwrap();
    assert_eq!(
        shown.asset_path(),
        std::fs::canonicalize(&found).unwrap().to_str()
    );
}

/// Замена кончилась посреди кадра, когда новости окно уже прочитало. Пока документ окна показывает прежний файл, о готовом не говорят.
#[test]
fn a_relink_is_not_told_before_the_window_shows_it() {
    let (mut bench, helper, media, found) = with_a_lost_file();
    bench.window.app().request_relink(media, &found);
    // Кадров нет: окно о конце работы не читает, а служба его доводит.
    wait_for_end(&helper, "media.source.relink");
    bench.window.app().follow_relinks();
    assert_ne!(notice(&mut bench), "Media relinked.");
    bench.window.wait_until("файл проверен", |window| {
        window.app().relinks.is_empty()
    });
    assert_eq!(notice(&mut bench), "Media relinked.");
    let shown = bench.window.app().document().media_source(media).unwrap();
    assert_eq!(
        shown.asset_path(),
        std::fs::canonicalize(&found).unwrap().to_str()
    );
}

/// Человек нашёл файл сам: та же служба, те же слова.
#[test]
fn a_person_finds_a_lost_file() {
    let mut bench = with_a_voice();
    let app = bench.window.app();
    let media = app.document().media_sources()[0].id();
    let found = bench.folder.file("found.wav");
    std::fs::copy(voice(), &found).unwrap();
    bench.window.app().request_relink(media, &found);
    bench.window.wait_until("файл проверен", |window| {
        window.app().relinks.is_empty()
    });
    assert_eq!(notice(&mut bench), "Media relinked.");
    let shown = bench.window.app().document().media_source(media).unwrap();
    assert_eq!(
        shown.asset_path(),
        std::fs::canonicalize(&found).unwrap().to_str()
    );
    // Одна запись истории: отмена возвращает прежний файл.
    bench.window.app().apply_actions(vec![EditorAction::Undo]);
    let shown = bench.window.app().document().media_source(media).unwrap();
    assert_eq!(shown.asset_path(), voice().to_str());
}

/// Файл нашли в соседней ветке. На экране ветка, где его путь прежний, и там он по-прежнему потерян, а в соседней — на месте.
#[test]
fn a_file_found_in_another_variant_is_still_lost_here() {
    let (mut bench, helper, media, found) = with_a_lost_file();
    let made = helper
        .act("variant.make", json!({ "name": "Aside" }))
        .unwrap();
    let aside = made["id"].as_u64().unwrap();
    let input =
        json!({ "media": format!("media:{}", media.value()), "path": found, "variant": aside });
    let ordered = helper.order("media.source.relink", input).unwrap();
    let done = helper.wait_for_job(ordered.job, |_| ()).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    bench.window.settle();
    assert_eq!(lost(&mut bench), [media]);
    assert!(bench.window.app().show_variant(VariantId(aside)));
    bench.window.settle();
    assert!(lost(&mut bench).is_empty());
}

/// Окно не успевало за новостями, и конец скачивания среди них пропал. Модель у окна всё равно есть.
#[test]
fn a_lost_piece_of_news_does_not_hide_a_model() {
    let mut bench = Bench::new();
    let helper = bench.helper_with([Right::Network]).0;
    let models = bench.window.app().fake_models.clone();
    let network = |window: &mut Window| window.app().state.track_tool.network.clone();
    let input = json!({ "models": [HOLDER, SURFACES] });
    let ordered = helper.order("models.fetch", input).unwrap();
    models.finish(HOLDER, Ok(()));
    models.finish(SURFACES, Ok(()));
    helper.wait_for_job(ordered.job, |_| ()).unwrap();
    news_are_lost(&mut bench);
    assert_eq!(network(&mut bench.window), NetworkView::Settled);
}

/// Диск с моделями перестал отвечать посреди работы. Окно спрашивает не его, а память службы: предложение, скачивание, отмена и расшифровка не
/// ждут ни мгновения, а ожил диск — узнаёт и окно.
#[test]
fn a_dead_disk_with_models_does_not_freeze_the_window() {
    let mut bench = Bench::new();
    bench.window.settle();
    let models = bench.window.app().fake_models.clone();
    let network = |window: &mut Window| window.app().state.track_tool.network.clone();
    let looks = models.wait_for_look(0);
    models.freeze(true);
    let app = bench.window.app();
    app.engine_ports.known_models().ask_to_look();
    models.wait_for_look(looks);
    app.state.library.select_tab(LibraryTab::Subtitles);
    app.tracking_network.fetch(&app.controller);
    for _ in 0..20 {
        bench.window.settle();
    }
    assert!(matches!(
        network(&mut bench.window),
        NetworkView::Downloading { .. }
    ));
    let app = bench.window.app();
    app.apply_transcript_action(TranscriptAction::Start);
    app.apply_transcript_action(TranscriptAction::Stop);
    app.tracking_network.stop_fetching(&app.controller);
    bench.window.settle();
    assert!(matches!(
        network(&mut bench.window),
        NetworkView::Missing { .. }
    ));
    models.put(HOLDER, model_store::Presence::Ready);
    models.put(SURFACES, model_store::Presence::Ready);
    models.freeze(false);
    bench.window.app().engine_ports.known_models().ask_to_look();
    bench.window.wait_until("диск ожил", |window| {
        network(window) == NetworkView::Settled
    });
    assert_eq!(models.looks_from_here(), 0, "окно само ходило на диск");
}

/// Проект с потерянным файлом, программа рядом и файл, который ему подойдёт.
fn with_a_lost_file() -> (Bench, Client, MediaId, PathBuf) {
    let mut bench = Bench::new();
    let (film, media, _) = spoken_film_from(&bench.folder.file("gone.wav"));
    let path = bench.folder.file("lost.fcreator");
    crate::project_file::save_document(&film, &path, &AtomicProjectWriter::new()).unwrap();
    let helper = bench.helper();
    let input = json!({ "path": path, "unsaved": "discard" });
    bench.act(&helper, "project.open", input).unwrap();
    bench.window.settle();
    let found = bench.folder.file("found.wav");
    std::fs::copy(voice(), &found).unwrap();
    (bench, helper, media, found)
}

fn lost(bench: &mut Bench) -> Vec<MediaId> {
    bench.window.app().save.unresolved_sources().to_vec()
}

/// Окно не успевает за новостями: часть их пропадает, и о концах работ ядро рассказывает заново, обо всех, какие помнит.
fn news_are_lost(bench: &mut Bench) {
    let kept = crate::session::ClientSettings::default().events_waiting;
    let host = bench.window.app().controller.host().clone();
    for _ in 0..=kept {
        let news = EventBody::FileTrouble {
            variant: VariantId(1),
            reason: None,
        };
        host.publish(kernel::News::new(kernel::Cause::default(), news));
    }
    bench.window.settle();
}

/// Файл нашли, а потом замену отменили: он снова потерян. Старый итог, о котором окну рассказали ещё раз, этого не меняет: нашли тогда другой путь.
#[test]
fn an_old_result_does_not_find_what_is_lost_again() {
    let (mut bench, _, media, found) = with_a_lost_file();
    assert_eq!(lost(&mut bench), [media]);
    bench.window.app().request_relink(media, &found);
    bench.window.wait_until("файл на месте", |window| {
        window.app().save.unresolved_sources().is_empty()
    });
    bench.window.app().apply_actions(vec![EditorAction::Undo]);
    bench.window.settle();
    assert_eq!(lost(&mut bench), [media]);
    news_are_lost(&mut bench);
    assert_eq!(lost(&mut bench), [media]);
    bench.window.app().apply_actions(vec![EditorAction::Redo]);
    bench.window.settle();
    assert!(lost(&mut bench).is_empty());
}

/// Тот же проект открыли заново, а файла в нём уже нет. Итог, посчитанный для прежнего, сюда не относится, хотя и номер источника, и ревизия файла
/// те же.
#[test]
fn a_result_of_the_former_project_finds_nothing_here() {
    finds_nothing_in_the_next_project(spoken_film_from);
}

/// То же со старым проектом: примет он не знает, и файл его сверяют чтением, а читать уже нечего.
#[test]
fn a_result_of_an_older_project_finds_nothing_either() {
    finds_nothing_in_the_next_project(older_spoken_film_from);
}

fn finds_nothing_in_the_next_project(film_from: fn(&Path) -> (Project, MediaId, TrackId)) {
    let mut bench = Bench::new();
    let found = bench.folder.file("found.wav");
    std::fs::copy(voice(), &found).unwrap();
    let found = std::fs::canonicalize(&found).unwrap();
    let (film, media, _) = film_from(&found);
    let path = bench.folder.file("again.fcreator");
    crate::project_file::save_document(&film, &path, &AtomicProjectWriter::new()).unwrap();
    let helper = bench.helper();
    let open = json!({ "path": path, "unsaved": "discard" });
    bench.act(&helper, "project.open", open.clone()).unwrap();
    // Поставить тот же файл на то же место можно, и ревизия от этого не растёт.
    let input = json!({ "media": format!("media:{}", media.value()), "path": found });
    let ordered = helper.order("media.source.relink", input).unwrap();
    let done = helper.wait_for_job(ordered.job, |_| ()).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    std::fs::remove_file(&found).unwrap();
    bench.act(&helper, "project.open", open).unwrap();
    bench.window.settle();
    assert_eq!(lost(&mut bench), [media]);
    news_are_lost(&mut bench);
    assert_eq!(lost(&mut bench), [media]);
}

/// В отказе только номер, а человеку файл и клип называют по имени.
#[test]
fn the_window_names_what_a_refusal_is_about() {
    let mut bench = with_a_voice();
    let app = bench.window.app();
    let media = app.document().media_sources()[0].id().value();
    let clip = app.document().tracks()[0].clips()[0].id().value();
    let told = |detail: &str, name: String| {
        let refusal = Refusal::new(RefusalCode::Failed).because(kernel::reasons::ENGINE_FAILED);
        let refusal = refusal.with("why", "no_sound").with(detail, name);
        app.controller.refusal_text(&refusal)
    };
    assert_eq!(
        told("media", format!("media:{media}")),
        "No sound in voice.wav"
    );
    assert_eq!(told("clip", format!("clip:{clip}")), "No sound in voice");
    let gone = told("clip", "clip:987".to_owned());
    assert_eq!(gone, "The engine could not do this: no sound.");
}

/// Окно свернули посреди показа: кадров оно больше не рисует, а звук идёт, и тяжёлому фону по-прежнему нельзя. Показ кончился — можно, хотя
/// само окно об этом так и не сказало.
#[test]
fn a_show_in_a_minimized_window_still_holds_the_card() {
    let mut bench = with_a_voice();
    let app = bench.window.app();
    app.apply_transport_action(TransportAction::TogglePlayback);
    bench.window.settle();
    let app = bench.window.app();
    assert!(app.playback.is_running());
    let attention = app.engine_ports.attention().clone();
    let player = app.fake_playback().clone();
    // Дольше словам молчащего окна не верят.
    std::thread::sleep(Duration::from_millis(2_100));
    assert!(attention.eyes_wait(), "его слышно");
    player.state().muted = true;
    assert!(!attention.eyes_wait(), "и не видно, и не слышно");
    player.state().muted = false;
    assert!(attention.eyes_wait());
    player.advance_to(1_000.0);
    assert!(!attention.eyes_wait(), "доиграл");
}

/// Окно закрывают посреди скачивания и расчёта: ждать их незачем, а потоков после окна не остаётся.
#[test]
fn closing_the_window_drops_what_is_underway() {
    let mut bench = with_a_voice();
    let models = bench.window.app().fake_models.clone();
    let app = bench.window.app();
    app.tracking_network.fetch(&app.controller);
    app.balance_sound(LoudnessTarget::Podcast);
    models.wait_for(HOLDER);
    app.apply_file_choice(FileMenuChoice::New);
    let began = Instant::now();
    bench.window.app().shut_down();
    assert!(began.elapsed() < PATIENCE / 4);
    models.wait_for_quiet();
}

/// Программе, которая правит только с согласия, человек разрешил один раз. Ответ был до расчёта, а правка выходит после него: второй раз не
/// спрашивают, и на следующий заказ это согласие не годится.
#[test]
fn one_permission_is_enough_for_one_balance() {
    let mut bench = with_a_voice();
    let helper = bench.helper();
    let app = bench.window.app();
    let connector = app.door_view().connectors[0].connector.id.clone();
    let grants = Access::usual(Level::Suggest).grants();
    let set = DoorAction::SetGrants { connector, grants };
    app.door.carry_out(set).unwrap();
    let before = master(&mut bench);
    let order = || helper.order("sound.balance", json!({ "loudness": -16.0 }));
    // Карточка называет и само дело.
    let ordered = bench
        .answers("To balance the sound", "Allow once", order)
        .unwrap();
    let done = helper.wait_for_job(ordered.job, |_| ()).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    bench.window.settle();
    let after = master(&mut bench);
    assert_ne!(after, before);
    let refused = bench.answers(CHANGES, "Don’t allow", order).unwrap_err();
    assert_eq!(refused.refusal().unwrap().code, RefusalCode::Forbidden);
    assert_eq!(master(&mut bench), after);
}

/// Файл, который читают без конца, в папке, открытой и программе.
fn endless_file(bench: &Bench, name: &str) -> PathBuf {
    let file = bench.folder.file(&format!("{name}-{ENDLESS}.wav"));
    std::fs::copy(voice(), &file).unwrap();
    file
}

fn stages(window: &mut Window) -> Vec<WorkStage> {
    let works = window.app().state.works.iter();
    works.map(|work| work.stage.clone()).collect()
}

fn is_told(window: &Window, words: &str) -> bool {
    window.harness.query_by_label(words).is_some()
}

const CHECKING: &str = "Checking a replacement file";
const STOP_CHECKING: &str = "Stop: Checking a replacement file";

/// Человек указал файл, а диск его не отдаёт. Полоса внизу говорит, чего он ждёт, и останавливает это: у самой замены своего места в окне нет.
#[test]
fn the_window_shows_what_it_waits_for_and_stops_it() {
    let mut bench = with_a_voice();
    let file = endless_file(&bench, "mine");
    let app = bench.window.app();
    let media = app.document().media_sources()[0].id();
    let before = app.document().clone();
    app.request_relink(media, &file);
    bench.window.settle();
    assert_eq!(bench.window.app().state.works.len(), 1);
    assert!(!is_told(&bench.window, STOP_CHECKING), "мелькнуло");
    bench.window.wait_until("работа видна", |window| {
        is_told(window, &format!("{CHECKING}…"))
    });
    assert_eq!(
        stages(&mut bench.window),
        [WorkStage::Underway { share: None }]
    );
    bench.window.click_control(STOP_CHECKING);
    bench.window.wait_until("остановлена", |window| {
        window.app().relinks.is_empty() && window.app().state.works.is_empty()
    });
    assert!(!is_told(&bench.window, STOP_CHECKING));
    assert_eq!(*bench.window.app().document(), before);
}

/// Очередь занята чужой программой. Человек видит, за кем стоит, уходит из очереди, а её работа идёт дальше. Освободилось — дошло и до него.
#[test]
fn the_window_says_who_is_ahead() {
    let mut bench = with_a_voice();
    let [hers, mine] = ["hers", "mine"].map(|name| endless_file(&bench, name));
    let media = bench.window.app().document().media_sources()[0].id();
    let helper = bench.helper();
    let input = json!({ "media": format!("media:{}", media.value()), "path": hers });
    let ahead = helper.order("media.source.relink", input).unwrap().job;
    let deadline = Instant::now() + PATIENCE;
    let is_running = |job: &Job| job.id == ahead && matches!(job.state, JobState::Running { .. });
    while !helper.situation().unwrap().jobs.iter().any(is_running) {
        assert!(Instant::now() < deadline, "чужая работа не началась");
        std::thread::sleep(Duration::from_millis(1));
    }
    for is_patient in [false, true] {
        bench.window.app().request_relink(media, &mine);
        let words = format!("{CHECKING}: waiting for Helper to finish");
        bench.window.wait_until("сказано, за кем", |window| {
            is_told(window, &words)
        });
        if is_patient {
            helper.cancel_job(ahead).unwrap();
            bench.window.wait_until("очередь дошла", |window| {
                stages(window) == [WorkStage::Underway { share: None }]
            });
        }
        bench.window.click_control(STOP_CHECKING);
        bench.window.wait_until("остановлена", |window| {
            window.app().state.works.is_empty()
        });
        let job = helper.situation().unwrap().jobs;
        let job = job.iter().find(|job| job.id == ahead).unwrap();
        assert_eq!(job.state.is_over(), is_patient, "{job:?}");
    }
}

/// Работ две: видна первая, а за числом остальных — список, и останавливают в нём именно ту, на которую нажали.
#[test]
fn every_awaited_work_can_be_stopped() {
    let mut bench = with_a_voice();
    let file = endless_file(&bench, "mine");
    let app = bench.window.app();
    let media = app.document().media_sources()[0].id();
    app.request_relink(media, &file);
    app.tracking_network.fetch(&app.controller);
    app.fake_models.wait_for(HOLDER);
    bench.window.wait_until("видны обе", |window| {
        window.harness.query_by_label("1 more running").is_some()
    });
    bench.window.click_control("1 more running");
    bench
        .window
        .click_control("Stop: Downloading neural networks");
    bench.window.wait_until("скачивание остановлено", |window| {
        window.app().state.works.len() == 1
    });
    let left = &bench.window.app().state.works[0];
    assert_eq!(left.doing, CHECKING);
    assert!(matches!(left.stage, WorkStage::Underway { .. }));
    let network = &bench.window.app().state.track_tool.network;
    assert!(
        matches!(network, NetworkView::Missing { .. }),
        "{network:?}"
    );
}

/// Модель как раз встаёт на место, и человек это видит: доля не падает до нуля, а Stop на месте.
#[test]
fn a_share_does_not_fall_while_the_result_moves_in() {
    let mut bench = Bench::new();
    let models = bench.window.app().fake_models.clone();
    let gate = crate::session::works::fake::Gate::default();
    models.before_publishing({
        let gate = gate.clone();
        move || gate.pass()
    });
    let app = bench.window.app();
    app.tracking_network.fetch(&app.controller);
    let share = |window: &mut Window| match stages(window)[..] {
        [WorkStage::Underway { share }] => share.unwrap_or_default(),
        _ => 0.0,
    };
    models.wait_for(HOLDER);
    models.bring(HOLDER, 30_000_000);
    bench
        .window
        .wait_until("доля видна", |window| share(window) > 0.0);
    let before = share(&mut bench.window);
    models.finish(HOLDER, Ok(()));
    gate.wait_for_work();
    bench.window.settle();
    let is_moving = |job: &Job| matches!(job.state, JobState::Publishing { .. });
    let (session, person) = bench.window.app().controller.line_for_reading();
    let asked = session.handle(person, protocol::RequestId(0), protocol::Request::Situation);
    let protocol::ServerMessage::Situation { situation, .. } = asked else {
        panic!("{asked:?}");
    };
    assert!(situation.jobs.iter().any(is_moving), "{:?}", situation.jobs);
    assert!(share(&mut bench.window) >= before);
    bench.window.wait_until("Stop виден", |window| {
        is_told(window, "Stop: Downloading neural networks")
    });
    gate.open();
    models.finish(SURFACES, Ok(()));
    bench
        .window
        .wait_until("готово", |window| window.app().state.works.is_empty());
}
