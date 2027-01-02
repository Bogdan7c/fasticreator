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

/// Там, где замков нет, свежую запись не называют ни живой, ни брошенной: говорят, когда это станет ясно. Тогда её и находят.
#[test]
fn without_locks_only_time_tells_whether_a_recording_goes_on() {
    use crate::recording::unfinished::{Life, Locks, life_of, search};
    let home = scratch("no-locks");
    let path = leave_unfinished(&home, 2);
    let file = fs::File::options().write(true).open(&path).unwrap();
    let Life::Unclear(wait) = life_of(&file, Locks::Absent).unwrap() else {
        panic!("о свежей записи уже всё решили");
    };
    let minute = Duration::from_secs(60);
    assert!(wait <= minute && wait > minute / 2, "{wait:?}");
    let early = search(&home, Locks::Absent).unwrap();
    assert!(early.found.is_empty() && early.look_again_in.is_some());
    file.set_modified(SystemTime::now() - minute * 2).unwrap();
    let late = search(&home, Locks::Absent).unwrap();
    assert_eq!((late.found.len(), late.look_again_in), (1, None));
    // Где замок есть, времени не ждут.
    file.set_modified(SystemTime::now()).unwrap();
    if cfg!(unix) {
        assert_eq!(search(&home, Locks::Kept).unwrap().found.len(), 1);
    }
    fs::remove_dir_all(home).unwrap();
}

/// Замок на миг взял не тот, кто пишет. Брошенная запись от этого живой не становится.
#[cfg(unix)]
#[test]
fn a_lock_held_for_a_moment_does_not_hide_a_recording() {
    let home = scratch("momentary");
    let path = leave_unfinished(&home, 1);
    let passer = fs::File::open(&path).unwrap();
    passer.lock().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(10));
            passer.unlock().unwrap();
        });
        assert_eq!(unfinished_in(&home).unwrap().len(), 1);
    });
    passer.lock().unwrap();
    assert_eq!(unfinished_in(&home).unwrap(), [], "её всё ещё держат");
    fs::remove_dir_all(home).unwrap();
}

/// Запись уже стоит в проекте под рабочим именем: её чинят, а имя остаётся тем, под каким проект её знает.
#[test]
fn a_recording_in_use_is_mended_under_its_own_name() {
    let home = scratch("in-place");
    let path = leave_unfinished(&home, 2);
    let other = leave_unfinished(&home.join("other"), 3);
    let another = restore_in_place(&path, &sign_of(&other)).unwrap();
    assert_eq!(another, OfShown::AnotherIsThere);
    assert_ne!(fs::read(&path).unwrap()[..56], wav::header(8000, 16_000));
    let mended = restore_in_place(&path, &sign_of(&path)).unwrap();
    assert_eq!(mended, OfShown::Done(()));
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes[..56], wav::header(8000, 16_000));
    fs::remove_dir_all(home).unwrap();
}

/// Убирает запись тот, кому её отдали, и только нашу, которую никто не пишет.
#[test]
fn a_recording_is_handed_over_to_be_thrown_away() {
    let home = scratch("away");
    let bin = home.join("bin");
    let path = leave_unfinished(&home, 1);
    let sign = || unfinished_in(&home).unwrap()[0].sign.clone();
    let shown = sign();
    let throws = |path: &Path| discard(path, &shown, |own| fs::rename(own, &bin));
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
    assert_eq!(throws(&path).unwrap(), OfShown::Done(()));
    assert!(!path.exists() && bin.exists());
    fs::remove_file(&bin).unwrap();
    // Такая же с виду, но не та: её не показывали.
    let path = leave_unfinished(&home, 1);
    assert_eq!(throws(&path).unwrap(), OfShown::AnotherIsThere);
    // И возвращать её тоже не просили.
    let untouched = fs::read(&path).unwrap();
    assert_eq!(restore(&path, &shown).unwrap(), OfShown::AnotherIsThere);
    assert_eq!(fs::read(&path).unwrap(), untouched);
    // Та самая, но с тех пор в ней другой звук.
    let shown = sign();
    let mut sound = fs::read(&path).unwrap();
    sound[60] ^= 1;
    fs::write(&path, sound).unwrap();
    let throws = |path: &Path| discard(path, &shown, |own| fs::rename(own, &bin));
    assert_eq!(throws(&path).unwrap(), OfShown::AnotherIsThere);
    assert!(path.exists() && !bin.exists());
    // Не убралась — осталась на месте, и об этом сказано.
    let refuses = |_: &Path| Err(io::ErrorKind::PermissionDenied.into());
    assert!(discard(&path, &sign(), refuses).is_err() && path.exists());
    fs::remove_dir_all(home).unwrap();
}

/// Возвращённую запись никто не взял: её снова считают незаконченной, и находят её под соседним номером, если прежний занят. Чужой файл под похожим именем не трогают.
#[test]
fn only_our_own_recording_is_set_aside() {
    let home = scratch("set-aside");
    let restores = |path: &Path| match restore(path, &sign_of(path)).unwrap() {
        OfShown::Done(restored) => restored,
        OfShown::AnotherIsThere => panic!("её и показывали"),
    };
    let restored = restores(&leave_unfinished(&home, 2));
    assert_eq!(unfinished_in(&home).unwrap(), []);
    let sound = fs::read(&restored).unwrap();
    let aside = set_aside(&restored).unwrap();
    assert_eq!(aside, home.join("Voice 1 (unfinished).wav"));
    assert!(!restored.exists());
    assert_eq!(fs::read(&aside).unwrap(), sound);
    let found = unfinished_in(&home).unwrap();
    assert_eq!((found.len(), &found[0].path), (1, &aside));
    assert_eq!(
        set_aside(&aside).unwrap(),
        aside,
        "второй раз менять нечего"
    );

    // Пока её не было, рабочее имя заняла другая.
    let restored = restores(&aside);
    let other = leave_unfinished(&home, 1);
    assert_eq!(
        set_aside(&restored).unwrap(),
        home.join("Voice 2 (unfinished).wav")
    );
    assert!(other.exists());

    let foreign = home.join("Voice 7.wav");
    fs::write(&foreign, [1; 90]).unwrap();
    let named_otherwise = home.join("Interview.wav");
    fs::write(&named_otherwise, wav::header(8000, 0)).unwrap();
    for file in [&foreign, &named_otherwise] {
        assert!(set_aside(file).is_err() && file.exists());
    }
    fs::remove_dir_all(home).unwrap();
}
