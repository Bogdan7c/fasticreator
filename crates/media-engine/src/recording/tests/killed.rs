//! Программу убили посреди записи. Настоящий процесс и настоящий файл.
use super::*;
use std::process::{Command, Stdio};

const FOLDER: &str = "FASTICREATOR_KILLED_TAKE";

/// Тело того процесса, который убьют. Без имени папки это пустая проверка.
#[test]
fn a_process_that_records_until_it_is_killed() {
    let Ok(home) = std::env::var(FOLDER) else {
        return;
    };
    let recorder = started(Path::new(&home), |maker: FeedMaker| {
        let mut feed = maker.feed(RATE, 1);
        let (tell, told) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let began = Instant::now();
            for block in 0u32.. {
                // Узнаваемый звук: каждый отсчёт — свой номер.
                let from = block * 480;
                let said: Vec<f32> = (from..from + 480).map(|at| at as f32 / 1e7).collect();
                feed.accept(&said, began + Duration::from_millis(10) * block);
                if told.recv_timeout(Duration::from_millis(5))
                    == Err(mpsc::RecvTimeoutError::Disconnected)
                {
                    return;
                }
            }
        });
        Ok((tell, RATE))
    });
    sleep(Duration::from_secs(60));
    drop(recorder);
}

/// Запись никто не дописал. Пока она шла, незаконченной её не звали. Потом её находят, чинят, и открывается она как обычная.
#[test]
fn a_recording_of_a_killed_program_is_found_and_opens() {
    let home = scratch("killed");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("recording::tests::killed::a_process_that_records_until_it_is_killed")
        .env(FOLDER, &home)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let path = working(&home);
    let length = || std::fs::metadata(&path).map_or(0, |about| about.len());
    let patience = Instant::now() + Duration::from_secs(30);
    while length() < 200_000 {
        assert!(Instant::now() < patience, "запись не идёт");
        sleep(Duration::from_millis(5));
    }
    let usual = home.join("usual");
    assert_eq!(unfinished_in(&usual).unwrap(), [], "запись ещё идёт");
    assert!(restore(&path, &sign_of(&path), &|_| LastWord::Go).is_err());
    child.kill().unwrap();
    child.wait().unwrap();

    let found = unfinished_in(&usual).unwrap();
    let [own] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(own.path, path);
    let samples = own.length.to_samples(RATE);
    assert!(samples as u64 * 4 >= 200_000 - 60);
    let Renamed::At(restored) = restore(&path, &own.sign, &|_| LastWord::Go).unwrap() else {
        panic!("проекта здесь нет");
    };
    let restored = restored.path;
    assert_eq!(restored, usual.join("Voice 1.wav"));
    // Движок открывает её, как любой файл.
    read_back(&restored);
    let bytes = std::fs::read(&restored).unwrap();
    let (sound, _) = bytes[56..].as_chunks::<4>();
    assert_eq!(sound.len() as i64, samples);
    for (at, sample) in sound.iter().enumerate() {
        assert_eq!(f32::from_le_bytes(*sample), at as f32 / 1e7);
    }
    assert_eq!(unfinished_in(&usual).unwrap(), []);
    assert_eq!(unfinished_in(&home.join("nowhere")).unwrap(), []);
    std::fs::remove_dir_all(home).unwrap();
}
