//! Сквозная проверка provider boundary для thumbnail библиотеки.
//!
//! Тест запускает реальный `EditorApp::sync_library_media` из UI-кадра и захватывает тот
//! `MediaRequest`, который `MediaService` действительно передал provider-у. Поэтому проверка
//! не может остаться зелёной, если path или intrinsic geometry потеряются между документом и
//! provider boundary.

// Импортируем владельца приложения: test module — sibling и проверяет его private flow.
use super::{EditorApp, asleep::Sleeper, library_media::LIBRARY_MEDIA_REQUESTS_PER_FRAME};
use crate::test_support::DirectEdits;
// Импортируем helper настоящего headless UI-кадра.
use super::tests::run_frame;
// Импортируем production config: thumbnail policy принадлежит приложению.
use crate::config::AppConfig;
// Импортируем capabilities provider-а: request не должен быть отклонён до записи.
use crate::media::capability::{Capability, MediaCapabilities, MediaFeature, UnavailableReason};
// Импортируем события и отмену для полного MediaProvider contract.
use crate::media::event::{CancelReason, MediaEvent};
// Импортируем часы и trait настоящей media boundary.
use crate::media::provider::{MediaClock, MediaProvider};
// Импортируем actual request и его typed thumbnail contents.
use crate::media::request::{MediaIntent, MediaPath, MediaRequest, RequestId};
// Импортируем media service: он выдаёт служебные request поля production путём.
use crate::media::MediaService;
// Импортируем пустой fixture для документа без посторонних preview requests.
use crate::model::fixtures::{Fixture, FixtureId};
// Импортируем source model contract, которым пользуется import flow.
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
// Импортируем portrait geometry source.
use crate::model::settings::FrameSize;
// Импортируем точную длительность source.
use crate::model::time::Time;
// Импортируем egui context, в котором приложение проходит обычный compose path.
use egui::Context;
// Импортируем shared ownership: test читает request после передачи provider-у.
use std::cell::RefCell;
// Импортируем счётчик ссылок: service владеет provider-ом, а test — журналом request-ов.
use std::rc::Rc;

// Test double, который записывает фактически принятые provider boundary requests.
struct RecordingProvider {
    // Журнал разделён с test: provider остаётся внутри MediaService.
    requests: Rc<RefCell<Vec<MediaRequest>>>,
}

// Реализуем provider без synthetic ответов: этому test нужен только факт принятия request.
impl MediaProvider for RecordingProvider {
    // Объявляем те же доступные разделы, что и рабочий mock.
    fn capabilities(&self) -> MediaCapabilities {
        // Thumbnail не должен быть отклонён проверкой возможностей до записи request.
        MediaCapabilities::all_supported()
    }

    // Сохраняем полный request, который service фактически передал provider-у.
    fn submit(&mut self, request: &MediaRequest, _now: MediaClock) {
        // Клонируем immutable request: после UI-кадра service и test владеют независимо.
        self.requests.borrow_mut().push(request.clone());
    }

    // Ответов нет: test останавливается после наблюдения provider boundary.
    fn drain(&mut self, _now: MediaClock, _out: &mut Vec<MediaEvent>) {}

    // Отмена не создаёт событие: recording test double не держит работы.
    fn cancel(&mut self, _request: RequestId, _reason: CancelReason, _now: MediaClock) {}
}

// Library sync передаёт настоящему provider-у path и intrinsic geometry, а не только MediaId.
#[test]
fn library_thumbnail_request_carries_resolved_source_metadata_to_provider() {
    // Берём production config: expected thumbnail policy не дублируется в test.
    let config = AppConfig::default();
    // Пустой документ исключает чужие media requests.
    let mut project = Fixture::load(FixtureId::EmptyProject).into_project();
    // Portrait geometry доказывает, что в request попал source metadata, а не canvas fallback.
    let portrait = FrameSize::new(1080, 1920).expect("valid portrait source geometry");
    // Добавляем source тем же public model contract, что использует import flow.
    let media = project
        .add_source(
            MediaSourceSpec::new(
                "provider-portrait.mp4",
                MediaStreams::only(MediaKind::Video),
                Time::from_ticks(10),
            )
            .with_path("/media/provider-portrait.mp4")
            .with_video_frame_size(portrait),
        )
        .expect("portrait source with path is valid");
    // Журнал остаётся доступным после перемещения provider-а в MediaService.
    let requests = Rc::new(RefCell::new(Vec::new()));
    // Собираем приложение с production document и library sync path.
    let mut app = EditorApp::for_tests_with_project(config, project);
    // Заменяем mock recording provider-ом до первого UI-кадра.
    app.media = MediaService::new(Box::new(RecordingProvider {
        requests: Rc::clone(&requests),
    }));
    // UI-кадр запускает production `sync_library_media` и submits request в provider.
    let context = Context::default();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Берём единственный request, который provider получил на этом пустом document.
    let requests = requests.borrow();
    assert_eq!(
        requests.len(),
        1,
        "library must submit one thumbnail request"
    );
    let request = requests
        .first()
        .expect("thumbnail request was recorded by provider");
    // Только thumbnail относится к единственному video source без preview clips.
    let MediaIntent::Thumbnail { source, .. } = request.intent();
    // Provider получает устойчивый source address для correlation результата.
    assert_eq!(source.media(), media);
    // Provider получает валидированный file path, а не обязан искать source в Project.
    assert_eq!(
        source.asset_path().map(MediaPath::as_str),
        Some("/media/provider-portrait.mp4")
    );
    // Provider получает intrinsic portrait geometry, а не geometry проекта.
    assert_eq!(source.frame_size(), Some(portrait));
}

/// Исполнитель, который миниатюр не рисует и говорит об этом сразу: ответа, который разбудил бы окно, не будет ни одного.
struct NoThumbnails;

impl MediaProvider for NoThumbnails {
    fn capabilities(&self) -> MediaCapabilities {
        let absent = Capability::Unsupported(UnavailableReason::EngineMissing);
        MediaCapabilities::all_supported().with(MediaFeature::Thumbnails, absent)
    }

    fn submit(&mut self, _request: &MediaRequest, _now: MediaClock) {
        unreachable!("служба отказывает сама");
    }

    fn drain(&mut self, _now: MediaClock, _out: &mut Vec<MediaEvent>) {}

    fn cancel(&mut self, _request: RequestId, _reason: CancelReason, _now: MediaClock) {}
}

/// За кадр окно просит не больше четырёх миниатюр, и к остальным карточкам его зовёт первый же ответ. Отказ сразу ответом не будет: он не занимает места, и каждая карточка
/// узнаёт о нём без движения руки.
#[test]
fn every_visible_card_gets_its_turn_without_a_hand() {
    const CARDS: usize = 8 * LIBRARY_MEDIA_REQUESTS_PER_FRAME;
    let mut project = Fixture::load(FixtureId::EmptyProject).into_project();
    for number in 0..CARDS {
        let name = format!("scene {number}.mp4");
        let streams = MediaStreams::only(MediaKind::Video);
        let spec = MediaSourceSpec::new(&name, streams, Time::from_ticks(10));
        let spec = spec.with_path(&format!("/media/{name}"));
        project.add_source(spec).unwrap();
    }
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    app.media = MediaService::new(Box::new(NoThumbnails));
    // Первый же кадр: следующие могли бы прийти и сами, и очередь до карточек дошла бы случайно.
    let mut window = Sleeper::with(app);
    let app = &window.app;
    let cards: Vec<_> = app.visible_library_media.iter().collect();
    assert!(
        cards.len() > LIBRARY_MEDIA_REQUESTS_PER_FRAME,
        "на экране их слишком мало: {}",
        cards.len()
    );
    for card in cards {
        assert!(app.library_media.is_unavailable(*card), "{card:?} ждёт");
    }
    window.falls_asleep();
}
