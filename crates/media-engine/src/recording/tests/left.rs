//! Что осталось с прошлого раза: вернуть, починить на месте или убрать. Чужого не трогают, даже если оно зовётся как наше.
use super::*;
use crate::recording::{unfinished::leave_unfinished, wav};
use std::{fs, time::SystemTime};

/// Ни один проект записи не держит.
const NOT_HELD: IsHeld<'static> = &|_| false;

/// Возвращает запись, которая под этим именем и лежит.
fn restored(path: &Path) -> PathBuf {
    match restore(path, &sign_of(path), NOT_HELD).unwrap() {
        OfShown::Done(restored) => restored,
        other => panic!("{other:?}"),
    }
}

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
    let another = restore(&path, &sign_of(&other), &|_| true).unwrap();
    assert_eq!(another, OfShown::AnotherIsThere);
    assert_ne!(fs::read(&path).unwrap()[..56], wav::header(8000, 16_000));
    let mended = restore(&path, &sign_of(&path), &|_| true).unwrap();
    assert_eq!(mended, OfShown::Done(path.clone()));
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
    let throws = |path: &Path| discard(path, &shown, NOT_HELD, |own| fs::rename(own, &bin));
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
    // Та самая, но с тех пор в ней другой звук.
    let shown = sign();
    let mut sound = fs::read(&path).unwrap();
    sound[60] ^= 1;
    fs::write(&path, sound).unwrap();
    let throws = |path: &Path| discard(path, &shown, NOT_HELD, |own| fs::rename(own, &bin));
    assert_eq!(throws(&path).unwrap(), OfShown::AnotherIsThere);
    assert!(path.exists() && !bin.exists());
    // Не убралась — осталась на месте, и об этом сказано.
    let refuses = |_: &Path| Err(io::ErrorKind::PermissionDenied.into());
    assert!(discard(&path, &sign(), NOT_HELD, refuses).is_err() && path.exists());
    fs::remove_dir_all(home).unwrap();
}

/// Возвращённую запись никто не взял: её снова считают незаконченной, и находят её под соседним номером, если прежний занят. Чужой файл под похожим именем не трогают.
#[test]
fn only_our_own_recording_is_set_aside() {
    let home = scratch("set-aside");
    let restored = restored(&leave_unfinished(&home, 2));
    assert_eq!(unfinished_in(&home).unwrap(), []);
    let sound = fs::read(&restored).unwrap();
    let SetAside::At(aside) = set_aside(&restored, NOT_HELD).unwrap() else {
        panic!("проекта здесь нет");
    };
    assert_eq!(aside, home.join("Voice 1 (unfinished).wav"));
    assert!(!restored.exists());
    assert_eq!(fs::read(&aside).unwrap(), sound);
    let found = unfinished_in(&home).unwrap();
    assert_eq!((found.len(), &found[0].path), (1, &aside));
    assert_eq!(
        set_aside(&aside, NOT_HELD).unwrap(),
        SetAside::At(aside.clone()),
        "второй раз менять нечего"
    );

    // Пока её не было, рабочее имя заняла другая.
    let restored = self::restored(&aside);
    let other = leave_unfinished(&home, 1);
    assert_eq!(
        set_aside(&restored, NOT_HELD).unwrap(),
        SetAside::At(home.join("Voice 2 (unfinished).wav"))
    );
    assert!(other.exists());

    let foreign = home.join("Voice 7.wav");
    fs::write(&foreign, [1; 90]).unwrap();
    let named_otherwise = home.join("Interview.wav");
    fs::write(&named_otherwise, wav::header(8000, 0)).unwrap();
    for file in [&foreign, &named_otherwise] {
        assert!(set_aside(file, NOT_HELD).is_err() && file.exists());
    }
    fs::remove_dir_all(home).unwrap();
}

/// Держит ли запись проект, спрашивают последним: всё остальное уже сделано и сверено, и за ответом идёт сам шаг. Ответили «держит» — файл лежит под прежним именем.
#[test]
fn whether_the_project_holds_it_is_asked_last() {
    let home = scratch("held-late");
    let path = leave_unfinished(&home, 1);
    let sign = unfinished_in(&home).unwrap()[0].sign.clone();
    let asked = std::cell::Cell::new(0);
    let never = |_: &Path| -> io::Result<()> { panic!("файл отдали") };
    let held = |own: &Path| {
        asked.set(asked.get() + 1);
        own == path
    };
    let discarded = discard(&path, &sign, &held, never).unwrap();
    assert_eq!((discarded, asked.take()), (OfShown::InUse, 1));
    let other = leave_unfinished(&scratch("held-other"), 2);
    let found = discard(&other, &sign, &held, never).unwrap();
    assert_eq!((found, asked.take()), (OfShown::AnotherIsThere, 1));

    let is_mended = |own: &Path| {
        let bytes = fs::read(own).unwrap();
        assert_eq!(bytes[..56], wav::header(8000, 8000), "сначала чинят");
        held(own)
    };
    let mended = restore(&path, &sign, &is_mended).unwrap();
    assert_eq!(mended, OfShown::Done(path.clone()));
    assert_eq!(asked.take(), 1);

    let named = restored(&leave_unfinished(&scratch("held-named"), 1));
    let is_held = |own: &Path| own == named;
    assert_eq!(set_aside(&named, &is_held).unwrap(), SetAside::InUse);
    assert!(path.exists() && other.exists() && named.exists());
    for file in [&path, &other, &named] {
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
