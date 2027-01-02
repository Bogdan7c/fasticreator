//! Видео подменили, а путь предмета остался от прежнего: служба находит его заново целиком, и до сдачи в проекте лежит прежний.
use super::{
    early::{Customer, until},
    objects::{Street, sighting, told},
    *,
};
use crate::{
    engine::{media::SourceReport, object_tracking::fake::TrackingProgress},
    model::{
        media::{FileContent, MadeFrom, MediaKind, MediaStreams},
        project::{FormerWork, TrackingEdit},
        settings::FrameSize,
    },
    session::{
        services::objects::{repair::REPAIR, search::SEARCH, track_again::TRACK_AGAIN},
        works::tools::Examined,
    },
};
use document::file_stamp::ContentMark;
use media_engine::tracking::{Sighting, Trust};
use std::time::{Duration, Instant};

/// Содержимое файла под этим номером, каким о нём знает проект. На диске всё это время лежит одно и то же: заметь подмену ещё и слежение за файлами, проект узнал бы о ней дважды.
fn film(number: u64) -> ContentMark {
    format!("{number}-{number:032x}").parse().unwrap()
}

impl Street {
    /// Видео на месте прежнего — вот это, столько секунд.
    fn is_replaced(&self, number: u64, length: f64) {
        let streams = MediaStreams::only(MediaKind::Video);
        let length = Time::try_from_secs_f64(length).unwrap();
        let found = FileContent::new(streams, length).unwrap();
        let found = found.with_frame_size(FrameSize::new(1920, 1080).unwrap());
        let found = found.unwrap().with_mark(Some(film(number)));
        self.bench.person(EditorCommand::RenewMediaSource {
            media: self.video,
            found: Some(found),
        });
    }

    /// Первый ролик переехал в файл под этим номером, и проект об этом знает.
    fn moves(&self, number: u64) {
        let file = self.first_file();
        let moved = file.with_file_name(format!("street-{number}.mp4"));
        std::fs::copy(&file, &moved).unwrap();
        self.bench.person(EditorCommand::RelinkMediaSource {
            media: self.video,
            path: moved.to_str().unwrap().to_owned(),
        });
    }

    fn made_from(&self) -> MadeFrom {
        let document = self.bench.document();
        let object = document.tracked_objects().iter().next().unwrap();
        document.path_made_from(object)
    }

    fn tracks_again(&self, object: &str) -> JobId {
        let before = self.orders().len();
        let input = json!({ "object": object });
        let job = self.bench.orders(self.bench.owner, TRACK_AGAIN, input);
        let deadline = Instant::now() + PATIENCE;
        while self.orders().len() == before {
            assert!(Instant::now() < deadline, "поиск так и не начался");
            std::thread::sleep(Duration::from_millis(1));
        }
        job
    }

    /// В новом видео предмет ниже на десятую долю картинки.
    fn finds_lower(&self, outcome: Option<Result<(), media_engine::error::EngineError>>) {
        let mut state = self.tracker.state();
        let (number, order) = state.orders.iter().next().unwrap();
        let (number, order) = (*number, order.clone());
        let sightings = (0..240).map(|frame| {
            let seen = sighting(&order, frame);
            let [x, y] = seen.center;
            Sighting {
                center: [x, y + 0.1],
                trust: Trust::Sure,
                ..seen
            }
        });
        let progress = TrackingProgress {
            sightings: sightings.collect(),
            share: 1.0,
            outcome,
        };
        state.progress.insert(number, progress);
    }
}

/// Стенд, где за найденным предметом едет титр, а содержимое файла известно с самого начала.
pub(super) fn led() -> (Street, String) {
    let street = lasting(8.0);
    let job = street.searches(street.leading_title());
    street.finds(240, Some(Ok(())));
    let object = told(street.bench.ended(job))["object"].clone();
    (street, object.as_str().unwrap().to_owned())
}

/// Ищут от той же рамки и в той же части файла. Пока ищут, титр едет по прежнему пути, а в конце путь новый, титр за ним едет по-прежнему, и отменяется всё одним шагом.
#[test]
fn a_whole_path_is_found_again_in_another_video() {
    let (street, object) = led();
    assert_eq!(street.made_from(), MadeFrom::Current);
    street.is_replaced(2, 8.0);
    assert_eq!(street.made_from(), MadeFrom::Former);
    let before = street.bench.document();
    let title = before.clip(street.title).unwrap();
    assert!(matches!(
        before.former_work_on(title)[..],
        [FormerWork::Path(_)]
    ));
    let known = before.tracked_objects().iter().next().unwrap().clone();

    let job = street.tracks_again(&object);
    let order = street.orders().remove(0);
    let center = [known.outline().center.x, known.outline().center.y];
    let center = center.map(f64::from);
    assert_eq!(order.outline.center, center, "рамка та же");
    assert_eq!(order.span.start.as_secs_f64(), 0.0);
    street.finds_lower(None);
    assert_eq!(street.bench.document(), before, "до сдачи путь прежний");
    street.finds_lower(Some(Ok(())));
    assert_eq!(told(street.bench.ended(job))["object"], *object);
    assert_eq!(street.made_from(), MadeFrom::Current);
    let after = street.bench.document();
    let below = after.tracked_objects().iter().next().unwrap().path();
    let below = below.pose_at(Time::try_from_secs_f64(1.0).unwrap()).place.y;
    assert!((below - 0.1).abs() < 1e-3, "{below}");
    assert!(street.follows(street.title));
    street.bench.undoes();
    assert_eq!(street.made_from(), MadeFrom::Former);
    assert_eq!(street.bench.document(), before);
}

/// Пока искали, путь поправили рукой — она важнее. Предмет уже ищут — второй работы не берут, и починки тоже.
#[test]
fn a_hand_is_worth_more_than_a_new_search() {
    let (street, object) = led();
    street.is_replaced(2, 8.0);
    let job = street.tracks_again(&object);
    for (service, input) in [
        (TRACK_AGAIN, json!({ "object": object })),
        (REPAIR, json!({ "object": object, "at": "7s" })),
    ] {
        let refused = street.bench.acts(street.bench.owner, service, input);
        assert_eq!(reason(&refused.unwrap_err()), "tracking.repairing");
    }
    let own = street.bench.document();
    let own = own.tracked_objects().iter().next().unwrap();
    street
        .bench
        .person(EditorCommand::EditTracking(TrackingEdit::Mend {
            object: own.id(),
            path: own.path().clone(),
            checked: Some(Time::try_from_secs_f64(1.0).unwrap()),
        }));
    assert_eq!(street.bench.ended(job), JobState::Outdated);
    assert_eq!(street.made_from(), MadeFrom::Former);
}

/// Видео на диске длиной в столько секунд, что бы ни обещал документ.
fn lasting(seconds: f64) -> Street {
    Street::with(|tools| {
        tools.examine = Arc::new(move |path, _| {
            Examined::reading(path, || {
                let length = Time::try_from_secs_f64(seconds).unwrap();
                let frame = FrameSize::new(1920, 1080).unwrap();
                Ok(SourceReport::of(MediaKind::Video, length).with_video(frame))
            })
        });
    })
}

/// Новое видео короче прежнего: ищут, насколько его хватает, хотя документ обещает клипам прежнюю длину. А кончилось оно раньше кадра с рамкой — искать не от чего, и об этом сказано прямо.
#[test]
fn a_shorter_video_is_searched_as_far_as_it_goes() {
    for (drawn_at, is_there) in [("0s", true), ("5s", false)] {
        let street = lasting(3.0);
        let mut input = street.input();
        input["drawn_at"] = json!(drawn_at);
        let job = street.searches(input);
        street.finds(240, Some(Ok(())));
        let object = told(street.bench.ended(job))["object"].clone();
        street.bench.quiet(SEARCH);
        let asked = json!({ "object": object });
        if is_there {
            street.tracks_again(object.as_str().unwrap());
            let order = street.orders().remove(0);
            assert_eq!(order.span.end.as_secs_f64(), 3.0);
            continue;
        }
        let job = street.bench.orders(street.bench.owner, TRACK_AGAIN, asked);
        let JobState::Failed { refusal } = street.bench.ended(job) else {
            panic!("искали там, где кадра нет");
        };
        assert_eq!(reason(&refusal), "tracking.frame_gone");
    }
}

/// Поиск устарел — предмет свободен в тот же миг, шёл он или ещё стоял в очереди: просить снова можно, едва об этом услышал. Новый предмет тем временем ищут своим чередом, и повтор того поиска
/// принимают рядом с повтором этого.
#[test]
fn an_outdated_search_lets_its_object_go_at_once() {
    let (street, object) = led();
    let asks = |input: Value| street.bench.orders(street.bench.owner, TRACK_AGAIN, input);
    let again = || json!({ "object": object });
    for number in 2..12 {
        let running = street.tracks_again(&object);
        street.is_replaced(number, 8.0);
        assert_eq!(street.bench.ended(running), JobState::Outdated);
    }
    street.moves(11);
    for number in 12..22 {
        // Сети заняты поиском нового предмета, и этот ждёт.
        let new = street.searches(street.input());
        let former = street.bench.job(new).operation.unwrap();
        let waiting = asks(again());
        assert!(matches!(
            street.bench.job(waiting).state,
            JobState::Queued { .. }
        ));
        // Ролик тот же, но лежит уже в другом месте: новый предмет ищут в нём и дальше.
        street.moves(number);
        assert_eq!(street.bench.ended(waiting), JobState::Outdated);
        let next = asks(again());
        assert_eq!(street.bench.ended(new), JobState::Outdated);
        let mut repeated = street.input();
        repeated["repeats"] = json!(former);
        let new = street.bench.orders(street.bench.owner, SEARCH, repeated);
        let session = street.bench.host.session();
        for job in [next, new] {
            session.cancel_job(street.bench.owner, job).unwrap();
            assert_eq!(street.bench.ended(job), JobState::Cancelled);
        }
        street.bench.quiet(SEARCH);
    }
}

/// Видео стало другим — ищут снова, и сколько бы раз оно ни менялось. А путь поправили рукой — повторяет не человек, и тронуть поправленное нельзя.
#[test]
fn a_repeat_never_touches_a_path_put_right_by_hand() {
    let (street, object) = led();
    let customer = Customer::of(&street.bench);
    let input = json!({ "object": object });
    let action = customer.action(TRACK_AGAIN, "pursued", input);
    let former = Former::Unnamed;
    let variant = VariantId::MAIN;
    let pursued = customer.clerk.pursue(action, Pursuit { variant, former });
    let mut former = None;
    for number in 2..5 {
        until("нового поиска", || {
            pursued.is_placed() && pursued.job() != former
        });
        former = pursued.job();
        street.is_replaced(number, 8.0);
    }
    until("последнего поиска", || {
        pursued.is_placed() && pursued.job() != former
    });
    let own = street.bench.document();
    let own = own.tracked_objects().iter().next().unwrap();
    let mended = TrackingEdit::Mend {
        object: own.id(),
        path: own.path().clone(),
        checked: Some(Time::try_from_secs_f64(1.0).unwrap()),
    };
    street.bench.person(EditorCommand::EditTracking(mended));
    let JobState::Failed { refusal } = customer.end(&pursued) else {
        panic!("путь поправили рукой");
    };
    assert_eq!(reason(&refusal), "job.target_changed");
    assert_eq!(refusal.details["changed"], json!(["path"]));
    // Просит сам человек, заново — ищут.
    street.tracks_again(&object);
}
