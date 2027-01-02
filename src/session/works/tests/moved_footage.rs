//! Пока искали предмет, видео поставили из другого файла. Рамку обводили в ролике, а не в пути: переехал тот же — поиск повторяют, а в другом она ни о чём не говорит.
use super::{
    early::Customer,
    objects::{Street, named, puts_film, told},
    *,
};
use crate::session::services::objects::{
    aim::{attach::ATTACH, fake::FakeSight},
    search::SEARCH,
};
use crate::test_support::TempDir;
use clerk::{Former, Pursuit};
use document::file_stamp::ContentMark;

#[test]
fn a_repeated_search_wants_the_same_film() {
    let folder = TempDir::new("street-moves");
    let put = |name: &str, film: u8| {
        let file = folder.file(name);
        std::fs::write(&file, vec![film; 300_000]).unwrap();
        file
    };
    let street = Street::over(&put("street.mp4", 1));
    let relink = |file: std::path::PathBuf| {
        street.bench.person(EditorCommand::RelinkMediaSource {
            media: street.video,
            path: file.to_str().unwrap().to_owned(),
        });
    };
    let repeats = |former: OperationId| {
        let mut input = street.input();
        input["repeats"] = json!(former);
        input
    };
    let asked_as = |job: JobId| street.bench.job(job).operation.unwrap();
    let first = street.searches(street.input());
    relink(put("moved.mp4", 1));
    assert_eq!(street.bench.ended(first), JobState::Outdated);
    street.bench.quiet(SEARCH);

    // Тот же ролик в другом месте.
    let second = street.searches(repeats(asked_as(first)));
    relink(put("another.mp4", 2));
    assert_eq!(street.bench.ended(second), JobState::Outdated);
    street.bench.quiet(SEARCH);

    // Другой ролик: до трекера дело не доходит.
    let third = street
        .bench
        .orders(street.bench.owner, SEARCH, repeats(asked_as(second)));
    assert_eq!(why(&street.bench.ended(third)), "media.file_changed");
    assert!(street.orders().is_empty());
    // Просьбы, которой не было, повторить нельзя: сравнить не с чем.
    let unknown = repeats(OperationId::new("nobody").unwrap());
    let refused = street.bench.acts(street.bench.owner, SEARCH, unknown);
    assert_eq!(
        refused.unwrap_err().reason.as_deref(),
        Some("media.file_changed")
    );

    // Просят без оговорок — ищут в том, что есть.
    let last = street.searches(street.input());
    street.finds(240, Some(Ok(())));
    told(street.bench.ended(last));
    assert_eq!(street.objects().len(), 1);
}

/// Поиск, который остаётся в силе, ждал очереди за чужим, и ролик за это время переезжал дважды: вторая попытка до него и не дошла. Третья всё равно знает, в каком ролике обводили, и
/// находит предмет. А подставили другой — искать не станет ни одна.
#[test]
fn a_search_that_stands_remembers_the_film_through_all_its_tries() {
    for is_other in [false, true] {
        let folder = TempDir::new("street-stands");
        let put = |name: &str, film: u8| {
            let file = folder.file(name);
            std::fs::write(&file, vec![film; 300_000]).unwrap();
            file
        };
        let street = Street::over(&put("street.mp4", 1));
        let relink = |file: &std::path::Path| {
            street.bench.person(EditorCommand::RelinkMediaSource {
                media: street.video,
                path: file.to_str().unwrap().to_owned(),
            });
        };
        let customer = Customer::of(&street.bench);
        let pursuit = Pursuit {
            variant: protocol::VariantId::MAIN,
            former: Former::NamedIn("repeats"),
        };
        let action = customer.action(SEARCH, "stands", street.input());
        let pursued = customer.clerk.pursue(action, pursuit);
        let sought_in =
            |file: &std::path::Path| street.orders().iter().any(|order| order.file == file);
        let wait = |what: &str, is_so: &dyn Fn() -> bool| super::early::until(what, is_so);
        wait("поиска", &|| !street.orders().is_empty());
        wait("билета с работой", &|| pursued.is_placed());
        let first = pursued.job().unwrap();

        // Чужой поиск, в другом ролике, займёт руку раньше, чем повторят этот.
        let alley = put("alley.mp4", 3);
        let strange = street.bench.orders(
            street.bench.owner,
            SEARCH,
            street.input_in(street.adds_video(&alley)),
        );
        let moved = put("moved.mp4", 1);
        relink(&moved);
        wait("чужого поиска", &|| sought_in(&alley));
        wait("второй попытки", &|| {
            pursued.job().is_some_and(|job| job != first)
        });
        let second = pursued.job().unwrap();
        assert!(!sought_in(&moved), "очередь ещё не подошла");
        let last = put("last.mp4", if is_other { 2 } else { 1 });
        relink(&last);
        // Очередь подошла, а ролик уже не там: вторая кончается, так ничего и не посмотрев.
        let session = street.bench.host.session();
        session.cancel_job(street.bench.owner, strange).unwrap();
        wait("третьей попытки", &|| {
            pursued.job().is_some_and(|job| job != second)
        });
        if is_other {
            assert_eq!(why(&customer.end(&pursued)), "media.file_changed");
            assert!(!sought_in(&last));
            continue;
        }
        wait("поиска в последнем", &|| sought_in(&last));
        street.finds(240, Some(Ok(())));
        assert!(matches!(customer.end(&pursued), JobState::Done { .. }));
        assert_eq!(street.objects().len(), 1);
    }
}

/// Поиск идёт минутами, и за это время через ту же память проходит сколько угодно чужих просьб. Ролик потом переехал — о своей первой просьбе поиск помнит и находит его там.
#[test]
fn a_long_search_is_remembered_behind_any_number_of_later_requests() {
    let folder = TempDir::new("street-long");
    let put = |name: &str| {
        let file = folder.file(name);
        std::fs::write(&file, vec![1; 300_000]).unwrap();
        file
    };
    let sight = FakeSight::default();
    sight.faces.will_find(&[([0.6, 0.5], [0.1, 0.2])]);
    let street = Street::seeing(&sight);
    let relink = |file: &std::path::Path| {
        street.bench.person(EditorCommand::RelinkMediaSource {
            media: street.video,
            path: file.to_str().unwrap().to_owned(),
        });
    };
    relink(&put("street.mp4"));
    let long = street.searches(street.input());
    let asked = street.bench.job(long).operation.unwrap();
    for _ in 0..100 {
        let point = json!({ "x": 0.15 * 1920.0, "y": 0.1 * 1080.0 });
        let input = json!({ "clip": named(street.title), "at": "1s", "point": point });
        let job = street.bench.orders(street.bench.owner, ATTACH, input);
        told(street.bench.ended(job));
    }
    relink(&put("moved.mp4"));
    assert_eq!(street.bench.ended(long), JobState::Outdated);
    street.bench.quiet(SEARCH);
    let mut again = street.input();
    again["repeats"] = json!(asked);
    let again = street.searches(again);
    street.finds(240, Some(Ok(())));
    told(street.bench.ended(again));
    assert_eq!(street.objects().len(), 1);
}

/// Рамку обвели в одном ролике, а пока поиск стоял в очереди, файл подменили или он пропал. Проект знает ролик в лицо, и чужого не ищут, хотя сам он о подмене ещё не слышал. Пропавший — тоже не
/// прежний: о нём теперь не известно ничего.
#[test]
fn a_film_that_is_not_the_outlined_one_is_never_searched() {
    for is_gone in [false, true] {
        let folder = TempDir::new("street-not-the-same");
        // Слежение за файлами увидело бы подмену само. Такой файл читают, пока не остановят, и проект о ней не узнаёт.
        let file = folder.file(&format!("{}.mp4", fake::ENDLESS));
        puts_film(&file, 1);
        let street = Street::over(&file);
        street.bench.person(EditorCommand::RecognizeMediaSource {
            media: street.video,
            mark: ContentMark::at(&file).unwrap(),
        });
        let expected = if is_gone {
            std::fs::remove_file(&file).unwrap();
            "media.file_missing"
        } else {
            puts_film(&file, 2);
            "media.file_changed"
        };
        let job = street
            .bench
            .orders(street.bench.owner, SEARCH, street.input());
        street.bench.until_so("конца", || {
            if !street.orders().is_empty() {
                street.finds(240, Some(Ok(())));
            }
            street.bench.job(job).state.is_over()
        });
        let end = street.bench.ended(job);
        assert!(street.objects().is_empty(), "{is_gone}: {end:?}");
        assert_eq!(why(&end), expected);
    }
}

/// Ролик переехал, пока поиск стоял в очереди, и по старому пути его уже нет. Споткнулся об это поиск, составленный по прежнему пути, — это не отказ, а устаревшая просьба: её повторяют и находят
/// предмет на новом месте.
#[test]
fn a_film_gone_from_its_former_place_is_sought_at_the_new_one() {
    let folder = TempDir::new("street-left");
    let file = folder.file("street.mp4");
    puts_film(&file, 1);
    let street = Street::over(&file);
    let relink = |file: &std::path::Path| {
        street.bench.person(EditorCommand::RelinkMediaSource {
            media: street.video,
            path: file.to_str().unwrap().to_owned(),
        });
    };
    street.bench.person(EditorCommand::RecognizeMediaSource {
        media: street.video,
        mark: ContentMark::at(&file).unwrap(),
    });
    let customer = Customer::of(&street.bench);
    let alley = folder.file("alley.mp4");
    puts_film(&alley, 3);
    // Чужой поиск занял сети, и этот ждёт своей очереди.
    let strange = street.searches(street.input_in(street.adds_video(&alley)));
    let pursuit = Pursuit {
        variant: protocol::VariantId::MAIN,
        former: Former::NamedIn("repeats"),
    };
    let action = customer.action(SEARCH, "moved", street.input());
    let pursued = customer.clerk.pursue(action, pursuit);
    super::early::until("работы", || pursued.is_placed());
    let moved = folder.file("moved.mp4");
    std::fs::rename(&file, &moved).unwrap();
    relink(&moved);
    let session = street.bench.host.session();
    session.cancel_job(street.bench.owner, strange).unwrap();
    super::early::until("конца", || {
        if street.orders().iter().any(|order| order.file == moved) {
            street.finds(240, Some(Ok(())));
        }
        customer.state(&pursued).is_over()
    });
    let end = customer.end(&pursued);
    assert!(matches!(end, JobState::Done { .. }), "{end:?}");
}
