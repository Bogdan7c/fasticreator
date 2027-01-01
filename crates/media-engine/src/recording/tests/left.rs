//! Что осталось с прошлого раза: вернуть, починить на месте или убрать. Чужого не трогают, даже если оно зовётся как наше.
use super::*;
use crate::recording::{unfinished::leave_unfinished, wav};
use std::{fs, time::SystemTime};

/// Делает файл старым: свежему верят, что его ещё пишут.
fn aged(path: &Path) {
    let long_ago = SystemTime::now() - Duration::from_secs(3600);
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(long_ago).unwrap();
}

/// Пустую запись убирают сами, но только свою: имя «Voice 4 (unfinished).wav» человек мог дать и своему файлу.
#[test]
fn only_an_empty_file_with_our_mark_is_cleaned_up() {
    let home = scratch("empty");
    let put = |number: u32, bytes: &[u8]| {
        let path = home.join(format!("Voice {number} (unfinished).wav"));
        fs::write(&path, bytes).unwrap();
        path
    };
    let own = [put(1, &wav::mark()), put(2, &wav::header(48_000, 0))];
    let other = [put(3, b""), put(4, b"notes"), put(5, &[7; 56])];
    let fresh = put(6, &wav::mark());
    own.iter().chain(&other).for_each(|path| aged(path));
    assert_eq!(unfinished_in(&home).unwrap(), []);
    assert!(own.iter().all(|path| !path.exists()));
    assert!(other.iter().chain([&fresh]).all(|path| path.exists()));
    fs::remove_dir_all(home).unwrap();
}

/// Запись уже стоит в проекте под рабочим именем: её чинят, а имя остаётся тем, под каким проект её знает.
#[test]
fn a_recording_in_use_is_mended_under_its_own_name() {
    let home = scratch("in-place");
    let path = leave_unfinished(&home, 2);
    restore_in_place(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes[..56], wav::header(8000, 16_000));
    fs::remove_dir_all(home).unwrap();
}

/// Убирает запись тот, кому её отдали, и только нашу, которую никто не пишет.
#[test]
fn a_recording_is_handed_over_to_be_thrown_away() {
    let home = scratch("away");
    let bin = home.join("bin");
    let throws = |path: &Path| discard(path, |own| fs::rename(own, &bin));
    let path = leave_unfinished(&home, 1);
    let other = home.join("Voice 2 (unfinished).wav");
    fs::write(&other, [1; 90]).unwrap();
    assert!(throws(&other).is_err() && other.exists());
    let plain = home.join("Voice 3.wav");
    fs::write(&plain, wav::header(8000, 0)).unwrap();
    assert!(throws(&plain).is_err() && plain.exists());
    let writer = fs::File::open(&path).unwrap();
    if cfg!(unix) {
        writer.lock().unwrap();
        assert!(throws(&path).is_err() && path.exists(), "её ещё пишут");
    }
    drop(writer);
    throws(&path).unwrap();
    assert!(!path.exists() && bin.exists());
    // Не убралась — осталась на месте, и об этом сказано.
    let path = leave_unfinished(&home, 1);
    let refuses = |_: &Path| Err(io::ErrorKind::PermissionDenied.into());
    assert!(discard(&path, refuses).is_err() && path.exists());
    fs::remove_dir_all(home).unwrap();
}
