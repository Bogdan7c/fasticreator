//! Сквозная приёмка playback и preview transport шага 13.
//!
//! Проверки запускают настоящий UI-кадр приложения: `PlayerState` двигает единственный
//! requested playhead, `PreviewPipeline` строит новый snapshot, а `FramePresentation` получает
//! кадр через `MediaService`. Это не подменяет playback ручным `Seek`.

// Импортируем владельца приложения: test module проверяет его private production route.
use super::EditorApp;
// Импортируем headless UI-кадр: тот же `compose` исполняет нативное окно.
use super::tests::run_frame;
// Импортируем production config приложения.
use crate::config::AppConfig;
// Импортируем command split: монтаж меняется единственным owner route.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем capabilities provider-а: offline должен отличаться от decode failure.
use crate::media::capability::{Capability, MediaCapabilities, MediaFeature, UnavailableReason};
// Импортируем исходы mock: сценарии воспроизводят pending и terminal decode failure.
use crate::media::mock::MockOutcome;
// Импортируем mock provider и service: они доставляют события в production pipeline.
use crate::media::{MediaFailure, MediaService, MockMediaProvider, MockScenario};
// Импортируем fixtures: набор с пробелом проверяет честное состояние NoFrame.
use crate::model::fixtures::{Fixture, FixtureId};
// Импортируем точное время границы split и фактически показанного кадра.
use crate::model::time::Time;
// Импортируем transport actions и состояния, видимые preview surface.
use crate::state::player::{PreviewStatus, TransportAction};
// Импортируем egui context: он поставляет frame clock для playback.
use eframe::egui::Context;

// Собираем точное документное время из секунд test-сценария.
fn at(seconds: f64) -> Time {
    // Конечные секунды сценария всегда переводятся в точные document ticks.
    Time::try_from_secs_f64(seconds).expect("test seconds are finite")
}

// Playback проходит split boundary и показывает кадр правой части без ручного seek.
#[test]
fn playback_crosses_split_boundary_and_presents_the_second_clip() {
    // Собираем приложение на production fixture с video clip длиннее точки split.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Устанавливаем обычный mock: ответ идёт тем же service→presentation route, что и в окне.
    app.media = MediaService::new(Box::new(MockMediaProvider::new(MockScenario::default())));
    // Берём исходный video clip из fixture для реального editor command.
    let clip = app.document().tracks()[2].clips()[0].id();
    // Разрезаем последовательность на границе двух секунд.
    app.apply_actions(vec![EditorAction::Command(EditorCommand::SplitClip {
        clip,
        at: at(2.0),
    })]);
    // Play меняет единственный owner playhead и отправляет transport provider-у.
    app.apply_transport_action(TransportAction::TogglePlayback);
    // Контекст даёт playback реальное frame time, как нативное окно.
    let context = Context::default();
    // Первый кадр только запоминает старт часов и ставит initial preview request.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Второй кадр продвигает playhead в первую часть разделённой последовательности.
    let _ = run_frame(&context, &mut app, Vec::new(), 1.0);
    // Третий кадр пересекает границу split и ставит snapshot второй части.
    let _ = run_frame(&context, &mut app, Vec::new(), 2.1);
    // Следующий кадр получает ответ на snapshot, запрошенный после границы.
    let _ = run_frame(&context, &mut app, Vec::new(), 2.6);
    // Playback не остановился на split: authoritative requested playhead ушёл во вторую часть.
    assert!(
        app.state.player.playhead > at(2.0),
        "playback must advance past the split boundary"
    );
    // Часы продолжают идти: split не превратил последовательность в terminal state.
    assert!(
        app.state.player.is_playing,
        "playback must remain active after entering the second clip"
    );
    // Presentation получил кадр snapshot, созданного уже во второй части sequence.
    assert_eq!(
        app.frames.current().map(|frame| frame.at()),
        Some(at(2.1)),
        "preview must present the frame requested after the split boundary"
    );
}

// Pending preview сообщает Loading и Seeking через нарисованный surface, а не только поле state.
#[test]
fn pending_preview_states_are_drawn_in_the_real_surface() {
    // Loading-сценарий оставляет PreviewFrame в service без terminal event.
    let loading_scenario = MockScenario::default()
        .with_outcome(MediaFeature::PreviewFrames, MockOutcome::PendingForever);
    // Собираем приложение с provider-ом, который никогда не отдаст первый кадр.
    let mut loading_app = EditorApp::for_tests(AppConfig::default());
    loading_app.media = MediaService::new(Box::new(MockMediaProvider::new(loading_scenario)));
    // Обычный UI-кадр запускает request и рисует его фактический status label.
    let loading_context = Context::default();
    let loading_text = run_frame(&loading_context, &mut loading_app, Vec::new(), 0.0);
    // Pipeline оставляет начальный pending request в отдельном Loading state.
    assert_eq!(
        loading_app.state.player.preview_status,
        PreviewStatus::Loading
    );
    // Surface видимо объясняет отсутствие первого кадра пользователю.
    assert!(
        loading_text.iter().any(|text| text == "Loading preview…"),
        "pending initial preview must draw the Loading label: {loading_text:?}"
    );
    // BeginScrub переводит ту же pending работу в более точную фазу Seeking.
    let mut seeking_app = EditorApp::for_tests(AppConfig::default());
    seeking_app.media = MediaService::new(Box::new(MockMediaProvider::new(
        MockScenario::default()
            .with_outcome(MediaFeature::PreviewFrames, MockOutcome::PendingForever),
    )));
    // Реальное намерение линейки ставит запрошенное время и phase скраббинга.
    seeking_app.apply_transport_action(TransportAction::BeginScrub {
        at: at(1.0),
        pause_playback: true,
    });
    // UI-кадр рисует surface после service submit без подмены status в test.
    let seeking_context = Context::default();
    let seeking_text = run_frame(&seeking_context, &mut seeking_app, Vec::new(), 0.0);
    // Scrub сохраняет pending request, но маркирует его точной фазой Seeking.
    assert_eq!(
        seeking_app.state.player.preview_status,
        PreviewStatus::Seeking
    );
    // Пользователь видит именно состояние скраббинга, а не общий Loading.
    assert!(
        seeking_text.iter().any(|text| text == "Seeking…"),
        "pending scrub preview must draw the Seeking label: {seeking_text:?}"
    );
}

// Decode failure и unavailable provider доходят до нарисованного surface разными состояниями.
#[test]
fn failed_and_offline_preview_states_are_drawn_in_the_real_surface() {
    // Provider планирует настоящий terminal failure для PreviewFrame.
    let failed_scenario = MockScenario::default().with_outcome(
        MediaFeature::PreviewFrames,
        MockOutcome::Failed(MediaFailure::DecodeFailed),
    );
    // Собираем приложение над сценарным provider-ом.
    let mut failed_app = EditorApp::for_tests(AppConfig::default());
    failed_app.media = MediaService::new(Box::new(MockMediaProvider::new(failed_scenario)));
    // Первый кадр ставит работу в service.
    let failed_context = Context::default();
    let _ = run_frame(&failed_context, &mut failed_app, Vec::new(), 0.0);
    // Второй кадр принимает terminal event и рисует failure поверх surface.
    let failed_text = run_frame(&failed_context, &mut failed_app, Vec::new(), 0.5);
    // Decode failure не сливается с offline.
    assert_eq!(
        failed_app.state.player.preview_status,
        PreviewStatus::Failed
    );
    assert!(
        failed_text.iter().any(|text| text == "Preview failed"),
        "decode failure must draw the Failed label: {failed_text:?}"
    );
    // Второй provider отказывает capability до постановки request в очередь.
    let offline_capabilities = MediaCapabilities::all_supported().with(
        MediaFeature::PreviewFrames,
        Capability::Unsupported(UnavailableReason::EngineMissing),
    );
    // Собираем приложение с недоступной capability preview.
    let mut offline_app = EditorApp::for_tests(AppConfig::default());
    offline_app.media = MediaService::new(Box::new(MockMediaProvider::with_capabilities(
        offline_capabilities,
        MockScenario::default(),
    )));
    // Обычный UI-кадр видит submit refusal и рисует offline surface.
    let offline_context = Context::default();
    let offline_text = run_frame(&offline_context, &mut offline_app, Vec::new(), 0.0);
    // Capability refusal остаётся отличимой от decode failure.
    assert_eq!(
        offline_app.state.player.preview_status,
        PreviewStatus::Offline
    );
    assert!(
        offline_text.iter().any(|text| text == "Preview offline"),
        "unsupported preview must draw the Offline label: {offline_text:?}"
    );
}

// Переход из активного клипа в gap удерживает старую texture и честно называет отсутствие кадра.
#[test]
fn preview_gap_keeps_the_presented_texture_with_a_no_frame_label() {
    // Fixture содержит первый video clip до 4 s и gap от 4 s до 6 s.
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::ClipsWithGaps),
    );
    // Обычный mock готовит первый кадр через production media route.
    app.media = MediaService::new(Box::new(MockMediaProvider::new(MockScenario::default())));
    // Первый активный клип доходит до presentation adapter.
    let context = Context::default();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Запоминаем точное время текущей texture до перехода в gap.
    let shown_before_gap = app
        .frames
        .current()
        .expect("active first clip must present a preview frame")
        .at();
    // Seek в пробел не просит synthetic пустой кадр у provider-а.
    app.apply_transport_action(TransportAction::Seek(at(5.0)));
    // Следующий UI-кадр рисует прежнюю texture с честным NoFrame status.
    let gap_text = run_frame(&context, &mut app, Vec::new(), 1.0);
    // Pipeline называет gap отдельным состоянием, не ошибкой provider-а.
    assert_eq!(app.state.player.preview_status, PreviewStatus::NoFrame);
    // Текст в surface объясняет, почему кадр не соответствует requested time.
    assert!(
        gap_text.iter().any(|text| text == "No frame at this time"),
        "gap preview must draw the NoFrame label: {gap_text:?}"
    );
    // Последняя texture не исчезает и остаётся явно связаной со старым показанным временем.
    assert_eq!(
        app.frames.current().map(|frame| frame.at()),
        Some(shown_before_gap)
    );
}
