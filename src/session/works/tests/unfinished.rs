//! Незаконченные записи голоса: программа находит их, чинит и ввозит сама, без окна.
use super::*;
use crate::{
    model::media::{MediaKind, MediaSourceSpec, MediaStreams},
    session::services::media::{
        fake::is_thrown_from,
        unfinished::{DISCARD, FIND, FoundVoice, RESTORE, SET_ASIDE, found_in, restored_in},
    },
    test_support::TempDir,
};
use media_engine::recording::leave_unfinished;

fn told(state: JobState) -> Option<Value> {
    match state {
        JobState::Done { result } => result,
        state => panic!("{state:?}"),
    }
}

/// Просьба вернуть или убрать то, что нашли.
fn shown(found: &FoundVoice) -> Value {
    json!({ "file": found.file, "sign": found.sign })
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
        let input = json!({ "file": file, "sign": own.sign });
        bench.ended(bench.orders(bench.owner, RESTORE, input))
    };
    let restored = restored_in(told(restores(own.file.clone())).as_ref()).unwrap();
    // «Voice 1» свободно: место рядом занято, и его не трогают.
    assert_eq!(restored.file, named(&folder.join("Voice 1.wav")));
    assert_eq!(std::fs::read(folder.join("Voice 2.wav")).unwrap(), b"whole");
    assert!(finds().is_empty() && !path.exists());
    // Второй раз возвращать нечего, а посторонний файл записью не считают.
    for wrong in [own.file.clone(), named(&folder.join("Voice 2.wav"))] {
        assert!(matches!(restores(wrong), JobState::Failed { .. }));
    }
    let nothing = bench.acts(bench.owner, FIND, json!({ "folders": [] }));
    assert_eq!(nothing.unwrap_err().code, RefusalCode::Malformed);
}

/// Часть дубля стоит в проекте под рабочим именем: постоянного ей дать не вышло. Она не потеряна, и её не предлагают, не переименовывают и не убирают, как бы проект ни назвал к ней путь. Ушла
/// из проекта — снова ничья.
#[test]
fn a_recording_the_project_holds_keeps_its_name_and_place() {
    let home = TempDir::new("held");
    let folder = home.file("Voice recordings");
    let path = leave_unfinished(&folder, 2);
    let named = |path: &std::path::Path| path.to_str().unwrap().to_owned();
    #[cfg(unix)]
    let known_as = {
        let link = home.file("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        [named(&path), named(&link.join(path.file_name().unwrap()))]
    };
    #[cfg(not(unix))]
    let known_as = [named(&path)];
    for known_as in known_as {
        let bench = Bench::new();
        let finds = || {
            let folders = json!({ "folders": [named(&folder)] });
            found_in(told(bench.ended(bench.orders(bench.owner, FIND, folders))).as_ref())
        };
        let found = finds();
        assert_eq!(found.len(), 1);
        let asks =
            |action: &str, input: Value| bench.ended(bench.orders(bench.owner, action, input));
        let streams = MediaStreams::only(MediaKind::Audio);
        let spec =
            MediaSourceSpec::new("Voice 1", streams, crate::model::time::Time::from_ticks(1));
        bench.person(EditorCommand::AddMediaSource {
            spec: spec.with_path(&known_as),
        });
        assert!(finds().is_empty(), "{known_as}");
        let restored = restored_in(told(asks(RESTORE, shown(&found[0]))).as_ref()).unwrap();
        assert_eq!(restored.file, named(&path));
        let JobState::Failed { refusal } = asks(DISCARD, shown(&found[0])) else {
            panic!("убрали файл из-под проекта");
        };
        assert_eq!(refusal.reason.as_deref(), Some("media.in_use"));
        assert!(path.exists() && !is_thrown_from(&folder));
    }
    let bench = Bench::new();
    let folders = json!({ "folders": [named(&folder)] });
    let found = found_in(told(bench.ended(bench.orders(bench.owner, FIND, folders))).as_ref());
    // Под тем же именем лежит уже другая запись: её не показывали, и она остаётся.
    std::fs::remove_file(&path).unwrap();
    leave_unfinished(&folder, 2);
    let untouched = std::fs::read(&path).unwrap();
    for action in [RESTORE, DISCARD] {
        let asked = bench.orders(bench.owner, action, shown(&found[0]));
        let JobState::Failed { refusal } = bench.ended(asked) else {
            panic!("{action}: взялись за запись, которой не показывали");
        };
        assert_eq!(refusal.reason.as_deref(), Some("voice.another_recording"));
        assert!(path.exists() && !is_thrown_from(&folder), "{action}");
        assert_eq!(std::fs::read(&path).unwrap(), untouched, "{action}");
    }
    let folders = json!({ "folders": [named(&folder)] });
    let found = found_in(told(bench.ended(bench.orders(bench.owner, FIND, folders))).as_ref());
    told(bench.ended(bench.orders(bench.owner, DISCARD, shown(&found[0]))));
    assert!(!path.exists() && is_thrown_from(&folder));
}

/// Запись вернули, а в проект не взяли: её откладывают, и находится она снова. Ту, что проект уже держит, под другое имя не увести.
#[test]
fn a_restored_recording_nobody_took_is_offered_again() {
    let home = TempDir::new("nobody-took");
    let folder = home.file("Voice recordings");
    let path = leave_unfinished(&folder, 2);
    let named = |path: &std::path::Path| path.to_str().unwrap().to_owned();
    let bench = Bench::new();
    let asks = |action: &str, input: Value| bench.ended(bench.orders(bench.owner, action, input));
    let of = |state: JobState| restored_in(told(state).as_ref()).unwrap();
    let finds = || {
        let folders = json!({ "folders": [named(&folder)] });
        found_in(told(asks(FIND, folders)).as_ref())
    };
    let restored = of(asks(RESTORE, shown(&finds()[0])));
    assert!(finds().is_empty());
    let aside = of(asks(SET_ASIDE, json!(restored)));
    assert_eq!(aside.file, named(&path));
    assert_eq!(finds()[0].file, named(&path));

    let restored = of(asks(RESTORE, shown(&finds()[0])));
    let streams = MediaStreams::only(MediaKind::Audio);
    let length = crate::model::time::Time::from_ticks(1);
    let spec = MediaSourceSpec::new("Voice 1", streams, length);
    bench.person(EditorCommand::AddMediaSource {
        spec: spec.with_path(&restored.file),
    });
    let JobState::Failed { refusal } = asks(SET_ASIDE, json!(restored)) else {
        panic!("имя сменили у файла, который держит проект");
    };
    assert_eq!(refusal.reason.as_deref(), Some("media.in_use"));
    assert!(std::path::Path::new(&restored.file).exists() && finds().is_empty());
}

/// Запись вернули, и до ввоза под её именем оказалась другая. В проект она не ложится, и под чужое имя её не уводят: ни о какой другой не просили.
#[test]
fn another_recording_in_its_place_is_neither_taken_nor_set_aside() {
    let home = TempDir::new("swapped-after");
    let folder = home.file("Voice recordings");
    let path = leave_unfinished(&folder, 2);
    let named = |path: &std::path::Path| path.to_str().unwrap().to_owned();
    let bench = Bench::new();
    let asks = |action: &str, input: Value| bench.ended(bench.orders(bench.owner, action, input));
    let folders = json!({ "folders": [named(&folder)] });
    let found = found_in(told(asks(FIND, folders)).as_ref());
    let restored = restored_in(told(asks(RESTORE, shown(&found[0]))).as_ref()).unwrap();
    assert!(!path.exists());
    let foreign = leave_unfinished(&home.file("foreign"), 2);
    std::fs::rename(&foreign, &restored.file).unwrap();
    let untouched = std::fs::read(&restored.file).unwrap();
    let import = json!({ "paths": [restored.file], "signs": [restored.sign] });
    let aside = json!(restored);
    for (action, input) in [("media.import", import), (SET_ASIDE, aside)] {
        let before = bench.host.revision();
        let answer = bench.acts(bench.owner, action, input).unwrap();
        // Ввоз отвечает работой на каждый файл.
        let job = answer.get("job").unwrap_or(&answer["jobs"][0]);
        let JobState::Failed { refusal } = bench.ended(JobId(job.as_u64().unwrap())) else {
            panic!("{action}: взялись за чужую запись");
        };
        assert_eq!(
            refusal.reason.as_deref(),
            Some("voice.another_recording"),
            "{action}"
        );
        assert_eq!(bench.host.revision(), before, "{action}");
        assert_eq!(
            std::fs::read(&restored.file).unwrap(),
            untouched,
            "{action}"
        );
    }
}
