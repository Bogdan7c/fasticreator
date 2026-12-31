//! Пока искали предмет, видео поставили из другого файла. Рамку обводили в ролике, а не в пути: переехал тот же — поиск повторяют, а в другом она ни о чём не говорит.
use super::{
    objects::{Street, told},
    *,
};
use crate::session::services::objects::search::SEARCH;
use crate::test_support::TempDir;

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
    let repeats = |job: JobId| {
        let mut input = street.input();
        input["repeats"] = json!(job);
        input
    };
    let first = street.searches(street.input());
    relink(put("moved.mp4", 1));
    assert_eq!(street.bench.ended(first), JobState::Outdated);
    street.bench.quiet(SEARCH);

    // Тот же ролик в другом месте.
    let second = street.searches(repeats(first));
    relink(put("another.mp4", 2));
    assert_eq!(street.bench.ended(second), JobState::Outdated);
    street.bench.quiet(SEARCH);

    // Другой ролик: до трекера дело не доходит.
    let third = street
        .bench
        .orders(street.bench.owner, SEARCH, repeats(second));
    assert_eq!(why(&street.bench.ended(third)), "media.file_changed");
    assert!(street.orders().is_empty());
    // Работы, которая ничего не смотрела, повторить нельзя: сравнить не с чем.
    let unknown = street
        .bench
        .orders(street.bench.owner, SEARCH, repeats(JobId(u64::MAX)));
    assert_eq!(why(&street.bench.ended(unknown)), "media.file_changed");

    // Просят без оговорок — ищут в том, что есть.
    let last = street.searches(street.input());
    street.finds(240, Some(Ok(())));
    told(street.bench.ended(last));
    assert_eq!(street.objects().len(), 1);
}
