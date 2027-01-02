//! Что осталось с прошлого раза: вернуть, починить на месте или убрать. Чужого не трогают, даже если оно зовётся как наше.
use super::*;
use crate::recording::{
    unfinished::{leave_restored, leave_unfinished},
    wav,
};
use free_place::test_support::just_before_settling;
use std::{
    fs,
    io::{Seek as _, SeekFrom, Write as _},
    time::SystemTime,
};

/// Ни один проект записи не держит, и просьба в силе.
const GOES: AskLast<'static> = &|_| LastWord::Go;

/// Запись лежит здесь, и примета у неё нынешняя.
fn at(path: &Path) -> Renamed {
    Renamed::At(KnownRecording {
        path: path.to_owned(),
        sign: sign_of(path),
    })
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
    let other = sign_of(&leave_unfinished(&home.join("other"), 3));
    let untouched = fs::read(&path).unwrap();
    let another = restore(&path, &other, &|_| LastWord::InUse).unwrap();
    assert_eq!(another, Renamed::AnotherIsThere);
    assert_eq!(fs::read(&path).unwrap(), untouched);
    let kept = restore(&path, &sign_of(&path), &|_| LastWord::InUse).unwrap();
    assert_eq!(kept, at(&path));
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
    let throws = |path: &Path| discard(path, &shown, GOES, |own| fs::rename(own, &bin));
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
    assert_eq!(throws(&path).unwrap(), Discarded::Away);
    assert!(!path.exists() && bin.exists());
    fs::remove_file(&bin).unwrap();
    // Такая же с виду, но не та: её не показывали.
    let path = leave_unfinished(&home, 1);
    assert_eq!(throws(&path).unwrap(), Discarded::AnotherIsThere);
    // И возвращать её тоже не просили.
    assert_eq!(
        restore(&path, &shown, GOES).unwrap(),
        Renamed::AnotherIsThere
    );
    // Та самая, но с тех пор в ней другой звук.
    let shown = sign();
    let mut sound = fs::read(&path).unwrap();
    sound[60] ^= 1;
    fs::write(&path, sound).unwrap();
    let throws = |path: &Path| discard(path, &shown, GOES, |own| fs::rename(own, &bin));
    assert_eq!(throws(&path).unwrap(), Discarded::AnotherIsThere);
    assert!(path.exists() && !bin.exists());
    // Не убралась — осталась на месте, и об этом сказано.
    let refuses = |_: &Path| Err(io::ErrorKind::PermissionDenied.into());
    assert!(discard(&path, &sign(), GOES, refuses).is_err() && path.exists());
    fs::remove_dir_all(home).unwrap();
}

/// Возвращённую запись никто не взял: её снова считают незаконченной, и находят её под соседним номером, если прежний занят. Чужой файл под похожим именем не трогают.
#[test]
fn only_our_own_recording_is_set_aside() {
    let home = scratch("set-aside");
    let restored = leave_restored(&home, 2);
    assert_eq!(unfinished_in(&home).unwrap(), []);
    let sound = fs::read(&restored).unwrap();
    let aside = home.join("Voice 1 (unfinished).wav");
    let shown = sign_of(&restored);
    let Renamed::At(own) = set_aside(&restored, &shown, GOES).unwrap() else {
        panic!("проекта здесь нет");
    };
    // От смены имени примета не меняется.
    assert_eq!((&own.path, &own.sign), (&aside, &shown));
    assert!(!restored.exists());
    assert_eq!(fs::read(&aside).unwrap(), sound);
    let found = unfinished_in(&home).unwrap();
    assert_eq!((found.len(), &found[0].path), (1, &aside));
    let again = set_aside(&aside, &shown, GOES).unwrap();
    assert_eq!(again, at(&aside), "второй раз менять нечего");

    // Пока её не было, рабочее имя заняла другая.
    let Renamed::At(restored) = restore(&aside, &sign_of(&aside), GOES).unwrap() else {
        panic!("проекта здесь нет");
    };
    let other = leave_unfinished(&home, 1);
    let aside = set_aside(&restored.path, &restored.sign, GOES).unwrap();
    assert_eq!(aside, at(&home.join("Voice 2 (unfinished).wav")));
    assert!(other.exists());

    let foreign = home.join("Voice 7.wav");
    fs::write(&foreign, [1; 90]).unwrap();
    let named_otherwise = home.join("Interview.wav");
    fs::write(&named_otherwise, wav::header(8000, 0)).unwrap();
    for file in [&foreign, &named_otherwise] {
        assert!(set_aside(file, &shown, GOES).is_err() && file.exists());
    }
    fs::remove_dir_all(home).unwrap();
}

/// Держит ли запись проект и нужна ли ещё просьба, спрашивают последним: всё остальное уже сделано и сверено, и за ответом идёт сам шаг. Ответили «держит» или «сняли» — файл лежит под прежним именем.
#[test]
fn the_last_word_is_asked_last() {
    let home = scratch("held-late");
    let path = leave_unfinished(&home, 1);
    let sign = unfinished_in(&home).unwrap()[0].sign.clone();
    let asked = std::cell::Cell::new(0);
    let never = |_: &Path| -> io::Result<()> { panic!("файл отдали") };
    let held = |own: &Path| {
        asked.set(asked.get() + 1);
        match own == path {
            true => LastWord::InUse,
            false => LastWord::Go,
        }
    };
    let called_off = |_: &Path| {
        asked.set(asked.get() + 1);
        LastWord::CalledOff
    };
    let discarded = discard(&path, &sign, &held, never).unwrap();
    assert_eq!((discarded, asked.take()), (Discarded::InUse, 1));
    let discarded = discard(&path, &sign, &called_off, never).unwrap();
    assert_eq!((discarded, asked.take()), (Discarded::CalledOff, 1));
    let other = leave_unfinished(&scratch("held-other"), 2);
    let found = discard(&other, &sign, &held, never).unwrap();
    assert_eq!((found, asked.take()), (Discarded::AnotherIsThere, 1));

    // Снятую просьбу слышат и до починки: ни байта в файле не сменилось.
    let untouched = fs::read(&path).unwrap();
    let given_up = restore(&path, &sign, &called_off).unwrap();
    assert_eq!((given_up, asked.take()), (Renamed::CalledOff, 1));
    assert_eq!(fs::read(&path).unwrap(), untouched);
    // А второй раз — уже после неё.
    let is_mended = |own: &Path| fs::read(own).unwrap()[..56] == wav::header(8000, 8000);
    let then_held = |own: &Path| match (held(own), is_mended(own)) {
        (_, false) => LastWord::Go,
        (word, true) => word,
    };
    let kept = restore(&path, &sign, &then_held).unwrap();
    assert_eq!((kept, asked.take()), (at(&path), 2));
    let given_up_late = |own: &Path| match is_mended(own) {
        true => LastWord::CalledOff,
        false => LastWord::Go,
    };
    let late = leave_unfinished(&scratch("called-off-late"), 1);
    assert_eq!(
        restore(&late, &sign_of(&late), &given_up_late).unwrap(),
        Renamed::CalledOff
    );
    assert!(late.exists());

    let named = leave_restored(&scratch("held-named"), 1);
    for (word, end) in [
        (LastWord::InUse, Renamed::InUse),
        (LastWord::CalledOff, Renamed::CalledOff),
    ] {
        assert_eq!(set_aside(&named, &sign_of(&named), &|_| word).unwrap(), end);
    }
    assert!(path.exists() && other.exists() && named.exists());
    for file in [&path, &other, &late, &named] {
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}

/// Запись длиной в минуту переписали со стороны: в середине или в конце, не меняя ни длины, ни времени правки. Или поменяли что угодно ещё, и выдало это время. Такой человек не видел.
#[test]
fn any_change_inside_a_long_recording_is_noticed() {
    let home = scratch("rewritten");
    let path = leave_unfinished(&home, 60);
    let length = fs::metadata(&path).unwrap().len();
    // Между кусками, которые читают, место есть, и следит за ним только время правки.
    let unread = length * 3 / 4 - 1000;
    for (from, is_time_kept) in [(length / 2 + 8, true), (length - 4, true), (unread, false)] {
        let shown = sign_of(&path);
        let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        let written_at = file.metadata().unwrap().modified().unwrap();
        file.seek(SeekFrom::Start(from)).unwrap();
        file.write_all(&[7]).unwrap();
        let written_at = written_at + Duration::from_millis(u64::from(!is_time_kept));
        file.set_modified(written_at).unwrap();
        drop(file);
        let restored = restore(&path, &shown, GOES).unwrap();
        assert_eq!(restored, Renamed::AnotherIsThere, "с байта {from}");
        assert!(!is_recording(&path, &shown).unwrap());
    }
    fs::remove_dir_all(home).unwrap();
}

/// Чужая запись легла под это имя уже после последнего вопроса, прямо перед самим переездом. Её не уводят, не чинят и не выбрасывают: она остаётся там, куда её положили.
#[test]
fn a_recording_swapped_at_the_very_last_moment_stays_in_its_place() {
    let goes = |own: &Path, sign: &RecordingSign, step: u32| {
        let never = |_: &Path| -> io::Result<()> { panic!("выбросили чужую") };
        match step {
            0 => restore(own, sign, GOES).unwrap() == Renamed::AnotherIsThere,
            1 => set_aside(own, sign, GOES).unwrap() == Renamed::AnotherIsThere,
            _ => discard(own, sign, GOES, never).unwrap() == Discarded::AnotherIsThere,
        }
    };
    for step in 0..3 {
        let home = scratch("last-moment");
        let (own, place) = match step {
            0 => (leave_unfinished(&home, 2), home.join("Voice 1.wav")),
            1 => {
                let place = home.join("Voice 1 (unfinished).wav");
                (leave_restored(&home, 2), place)
            }
            _ => {
                let place = home.join("Voice 2 (unfinished).wav");
                (leave_unfinished(&home, 2), place)
            }
        };
        let sign = sign_of(&own);
        let foreign = leave_unfinished(&home.join("foreign"), 3);
        let untouched = fs::read(&foreign).unwrap();
        let (under, moved) = (own.clone(), home.join("moved"));
        just_before_settling(&place, move || {
            fs::rename(&under, moved).unwrap();
            fs::rename(foreign, under).unwrap();
        });
        assert!(goes(&own, &sign, step), "шаг {step}");
        assert_eq!(fs::read(&own).unwrap(), untouched, "шаг {step}");
        assert!(!place.exists() && home.join("moved").exists());
        fs::remove_dir_all(home).unwrap();
    }
}

/// Готовый дубль, о котором некому сказать, снова становится незаконченным. Под его именем уже другой — того не трогают.
#[test]
fn a_take_nobody_saw_is_offered_next_time() {
    let home = scratch("for-later");
    let named = leave_restored(&home, 1);
    let part = TakePart::whole(named.clone(), MediaTime::ZERO);
    let soon = || Instant::now() + LONG;
    leave_for_later(vec![part.clone()], soon()).unwrap();
    assert!(!named.exists());
    assert_eq!(unfinished_in(&home).unwrap().len(), 1);
    let another = leave_restored(&home.join("another"), 1);
    fs::rename(another, &named).unwrap();
    let stays = leave_for_later(vec![part.clone()], soon());
    assert!(stays.is_err() && named.exists());
    // Не отложилась одна — остальные от этого не остаются.
    let other = leave_restored(&home.join("other"), 1);
    let parts = vec![part, TakePart::whole(other.clone(), MediaTime::ZERO)];
    assert!(leave_for_later(parts, soon()).is_err() && !other.exists());
    fs::remove_dir_all(home).unwrap();
}
