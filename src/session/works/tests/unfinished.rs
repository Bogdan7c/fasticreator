//! Незаконченные записи голоса: программа находит их, чинит и ввозит сама, без окна.
use super::*;
use crate::{
    session::services::media::unfinished::{FIND, RESTORE, found_in, restored_in},
    test_support::TempDir,
};
use media_engine::recording::leave_unfinished;

fn told(state: JobState) -> Option<Value> {
    match state {
        JobState::Done { result } => result,
        state => panic!("{state:?}"),
    }
}

#[test]
fn a_program_finds_and_restores_a_recording_that_was_cut_off() {
    let home = TempDir::new("cut-off");
    let folder = home.file("Voice recordings");
    let path = leave_unfinished(&folder, 3);
    // Обычные файлы рядом незаконченными не зовут.
    std::fs::write(folder.join("Voice 2.wav"), b"whole").unwrap();
    let bench = Bench::new();
    let named = |path: &std::path::Path| path.to_str().unwrap().to_owned();
    let finds = || {
        let folders = json!({ "folders": [named(&folder), named(&home.file("nowhere"))] });
        found_in(told(bench.ended(bench.orders(bench.owner, FIND, folders))).as_ref())
    };
    let found = finds();
    let [own] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!((own.file.clone(), own.seconds), (named(&path), 3.0));
    let restores = |file: String| {
        let input = json!({ "file": file });
        bench.ended(bench.orders(bench.owner, RESTORE, input))
    };
    let restored = restored_in(told(restores(own.file.clone())).as_ref()).unwrap();
    // «Voice 1» свободно: место рядом занято, и его не трогают.
    assert_eq!(restored, named(&folder.join("Voice 1.wav")));
    assert_eq!(std::fs::read(folder.join("Voice 2.wav")).unwrap(), b"whole");
    assert!(finds().is_empty() && !path.exists());
    // Второй раз возвращать нечего, а посторонний файл записью не считают.
    for wrong in [own.file.clone(), named(&folder.join("Voice 2.wav"))] {
        assert!(matches!(restores(wrong), JobState::Failed { .. }));
    }
    let nothing = bench.acts(bench.owner, FIND, json!({ "folders": [] }));
    assert_eq!(nothing.unwrap_err().code, RefusalCode::Malformed);
}
