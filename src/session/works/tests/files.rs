//! Потерянный файл: проверяют и ставят один и тот же.
use super::*;

/// Отмена прерывает и чтение, которое идёт, но медленно: терпение ряда здесь ни при чём, файл бросает сам разбор.
#[cfg(unix)]
#[test]
fn a_slow_file_is_dropped_by_its_reader() {
    let slow = media_engine::test_support::SlowFile::new("relink");
    let limits = ClientSettings {
        stuck_seconds: 3_600,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |tools| {
        tools.examine = examine_files(Time::ZERO);
    });
    let relinking = bench.relink(slow.path().to_str().unwrap());
    let relinking = bench.orders(bench.owner, relink::RELINK, relinking);
    // Остановить разбор раньше, чем он открыл файл, было бы просто.
    slow.wait_for_reader();
    let session = bench.host.session();
    let began = Instant::now();
    session.cancel_job(bench.owner, relinking).unwrap();
    assert_eq!(bench.ended(relinking), JobState::Cancelled);
    assert!(began.elapsed() < PATIENCE / 6);
}

/// Пока файл читали, источнику нашли другой: поздняя замена его не затирает.
#[test]
fn a_late_relink_does_not_replace_a_newer_one() {
    let gate = Gate::default();
    let bench = Bench::with(|tools| {
        let (usual, gate) = (examine_by_name(), gate.clone());
        tools.examine = Arc::new(move |path, stop| {
            if path.as_str().contains("slow") {
                gate.pass();
            }
            usual(path, stop)
        });
    });
    let job = bench.orders(bench.owner, relink::RELINK, bench.relink("/found/slow.wav"));
    gate.wait_for_work();
    bench.person(EditorCommand::RelinkMediaSource {
        media: bench.media,
        path: "/found/newer.wav".into(),
    });
    gate.open();
    assert_eq!(bench.ended(job), JobState::Outdated);
    let document = bench.document();
    let path = document.media_source(bench.media).unwrap().asset_path();
    assert_eq!(path, Some("/found/newer.wav"));
}

/// Проверили один файл, а к сдаче по тому же пути лежит другой или не лежит ничего. Поставить его значило бы поставить непроверенное.
#[test]
fn a_file_swapped_behind_the_check_is_not_taken() {
    type Deed = fn(&std::path::Path);
    let swapped: Deed = |file| {
        let other = file.with_extension("other");
        std::fs::copy(fake::short_voice(), &other).unwrap();
        std::fs::rename(&other, file).unwrap();
    };
    let removed: Deed = |file| std::fs::remove_file(file).unwrap();
    let left: Deed = |_| ();
    for (case, (deed, is_midway, is_taken)) in [
        (swapped, true, false),
        (swapped, false, false),
        (removed, false, false),
        (left, false, true),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = TempDir::new(&format!("swapped-{case}"));
        let found = folder.file("found.wav");
        std::fs::copy(fake::voice(), &found).unwrap();
        let bench = Bench::with(|tools| {
            let usual = examine_by_name();
            tools.examine = Arc::new(move |path, stop| {
                let file = std::path::Path::new(path.as_str());
                if is_midway {
                    // Подменили посреди чтения.
                    return Examined::reading(path, || {
                        let read = usual(path, stop)?;
                        deed(file);
                        Ok(read.report)
                    });
                }
                let examined = usual(path, stop)?;
                deed(file);
                Ok(examined)
            });
        });
        let before = bench.document();
        let job = bench.relink(found.to_str().unwrap());
        let job = bench.orders(bench.owner, relink::RELINK, job);
        let state = bench.ended(job);
        if is_taken {
            assert!(matches!(state, JobState::Done { .. }), "{state:?}");
        } else {
            assert_eq!(why(&state), reasons::MEDIA_FILE_CHANGED, "случай {case}");
            assert_eq!(bench.document(), before);
        }
    }
}

/// Право на файл сверяют, когда работа до него дошла: заказ диска не касается. Нельзя — работа кончается отказом, велено спросить — вопросом, и после
/// согласия её заказывают снова.
#[test]
fn a_right_to_a_file_is_checked_by_the_work_itself() {
    let bench = Bench::new();
    let folder = TempDir::new("allowed");
    let found = folder.file("found.wav");
    std::fs::copy(fake::voice(), &found).unwrap();
    let real = std::fs::canonicalize(&found).unwrap();
    let connector = ConnectorId::new("careful").unwrap();
    let grant = |right, decision| Grant {
        right,
        decision,
        scope: Scope::default(),
    };
    let grants = vec![
        grant(Right::ReadProject, Decision::Allow),
        grant(Right::EditDirectly, Decision::Allow),
        grant(Right::ReadFiles, Decision::Ask),
    ];
    let guest = bench.guest("careful", &[]);
    bench
        .host
        .set_rights(&connector, Rights::read(&DiskFiles, grants));
    let input = bench.relink(found.to_str().unwrap());
    let asked = bench.orders(guest, relink::RELINK, input.clone());
    let JobState::Failed { refusal } = bench.ended(asked) else {
        panic!("владельца не спросили");
    };
    assert_eq!(refusal.code, RefusalCode::NeedsConfirmation);
    let session = bench.host.session();
    let question = protocol::QuestionId(refusal.details["question"].as_u64().unwrap());
    session
        .answer(bench.owner, question, kernel::Answer::Once)
        .unwrap();
    let agreed = bench.orders(guest, relink::RELINK, input);
    let state = bench.ended(agreed);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    let document = bench.document();
    let path = document.media_source(bench.media).unwrap().asset_path();
    assert_eq!(path, real.to_str());
}
