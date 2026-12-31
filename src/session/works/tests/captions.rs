//! Субтитры файлом: пишут то, что видит зритель, а чужого файла без согласия не трогают.
use super::*;
use crate::session::services::media::{captions::EXPORT_CAPTIONS, fake::film_with_captions};
use endings::Place;
use std::path::Path;

const FILM: &str = "1\n00:00:01,000 --> 00:00:02,000\nраз два\n\n\
                    2\n00:00:03,000 --> 00:00:04,000\nтри\n\n";

/// Ряд, у которого открыт этот монтаж.
fn bench_with(film: Project, place: &Place) -> Bench {
    let bench = Bench::with(|tools| tools.drafts = place.book());
    bench.host.open(Opened::new(film)).unwrap();
    bench
}

fn asks_for(target: &Path) -> Value {
    json!({ "path": target })
}

/// Дорога согласия: место свободно — файл записан; занято — отказ, а в нём вид лежащего; с этим видом файл заменён. Стал он тем временем другим — согласие было не на него.
#[test]
fn captions_replace_only_the_file_agreed_on() {
    let place = Place::new("captions-consent");
    let target = place.folder().join("film.srt");
    let bench = bench_with(film_with_captions(), &place);
    let export = |input: Value| {
        let job = bench.orders(bench.owner, EXPORT_CAPTIONS, input);
        bench.ended(job)
    };
    let read = || std::fs::read_to_string(&target).unwrap();

    let JobState::Done { result } = export(asks_for(&target)) else {
        panic!("файл не записан");
    };
    assert_eq!(result.unwrap()["captions"], 2);
    assert_eq!(read(), FILM);

    std::fs::write(&target, "чужие").unwrap();
    let agreed = |state: JobState| {
        let JobState::Failed { refusal } = state else {
            panic!("чужой файл затёрт: {state:?}");
        };
        assert_eq!(reason(&refusal), reasons::PLACE_TAKEN);
        json!({ "path": target, "replaces": refusal.details["lies"] })
    };
    let first = agreed(export(asks_for(&target)));
    assert_eq!(read(), "чужие");
    std::fs::write(&target, "чужие, но уже другие").unwrap();
    let second = agreed(export(first));
    assert_eq!(read(), "чужие, но уже другие");
    assert!(matches!(export(second), JobState::Done { .. }));
    assert_eq!(read(), FILM);
    assert_eq!(place.files(), ["film.srt"], "черновик остался лежать");
}

/// Писать нечего — об этом говорят сразу, и пустого файла не появляется.
#[test]
fn a_film_without_captions_writes_no_file() {
    let place = Place::new("captions-none");
    let bench = bench_with(spoken_film().0, &place);
    let target = place.folder().join("film.srt");
    let refused = bench.acts(bench.owner, EXPORT_CAPTIONS, asks_for(&target));
    assert_eq!(reason(&refused.unwrap_err()), reasons::CAPTIONS_NONE);
    let nowhere =
        json!({ "path": target, "place": { "variant": 1, "sequence": { "compound": 99 } } });
    let refused = bench.acts(bench.owner, EXPORT_CAPTIONS, nowhere);
    let refused = refused.unwrap_err();
    assert_eq!(reason(&refused), operations::reasons::SEQUENCE_GONE);
    assert!(place.files().is_empty());
}

/// Папки с таким именем нет: опечатка в пути не заводит новую.
#[test]
fn a_mistyped_folder_is_not_made() {
    let place = Place::new("captions-folder");
    let bench = bench_with(film_with_captions(), &place);
    let target = place.folder().join("nowhere").join("film.srt");
    let job = bench.orders(bench.owner, EXPORT_CAPTIONS, asks_for(&target));
    assert_eq!(why(&bench.ended(job)), reasons::EXPORT_NO_FOLDER);
    assert!(place.files().is_empty());
}

/// Слова уходят в файл, поэтому одного права писать мало; а писать можно только в свою папку.
#[test]
fn captions_need_both_rights() {
    let place = Place::new("captions-rights");
    let bench = bench_with(film_with_captions(), &place);
    let target = place.folder().join("film.srt");
    for (right, missing) in [
        (Right::ReadContent, Right::WriteFiles),
        (Right::WriteFiles, Right::ReadContent),
    ] {
        let guest = bench.guest(&format!("{right:?}").to_lowercase(), &[right]);
        let refused = bench.acts(guest, EXPORT_CAPTIONS, asks_for(&target));
        assert_eq!(refused.unwrap_err().missing_right, Some(missing));
    }
    assert!(place.files().is_empty());
}
