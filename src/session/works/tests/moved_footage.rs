//! Пока искали предмет, видео поставили из другого файла. Рамку обводили в ролике, а не в пути: переехал тот же — поиск повторяют, а в другом она ни о чём не говорит.
use super::{
    early::Customer,
    objects::{Street, named, told},
    *,
};
use crate::session::services::objects::{
    aim::{attach::ATTACH, fake::FakeSight},
    search::SEARCH,
};
use crate::test_support::TempDir;
use clerk::{Former, Pursuit};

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
