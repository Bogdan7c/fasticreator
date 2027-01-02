//! Имя у записи постоянное, а в сохранённом проекте дубля ещё нет. Следующий запуск обязан её предложить, пока не доказано обратное.
use super::*;
use crate::recording::{
    unfinished::{Locks, Seen, leave_restored, leave_unfinished, look_at},
    unplaced::{belongs_to, holder_dies, is_settled, project_of, takes_over},
};
use free_place::test_support::just_before_settling;
use std::{fs, slice::from_ref, time::SystemTime};

const GOES: AskLast<'static> = &|_| LastWord::Go;

fn found_in(folder: &Path) -> Vec<PathBuf> {
    let found = unfinished_in(folder).unwrap();
    found.into_iter().map(|own| own.path).collect()
}

fn mark_of(recording: &Path) -> PathBuf {
    let name = recording.file_name().unwrap().to_str().unwrap();
    recording.with_file_name(format!(".{name}.unplaced"))
}

fn is_old(file: &Path) {
    let long_ago = SystemTime::now() - Duration::from_secs(3600);
    let file = fs::OpenOptions::new().write(true).open(file).unwrap();
    file.set_modified(long_ago).unwrap();
}

/// Записали, назвали — и программы не стало. Запись предлагают, возвращают под тем же именем, а доказали, что она в проекте, — молчат. Пока программа жива, соседнее окно о её записи не спрашивает.
#[test]
fn a_finished_take_is_offered_until_it_is_settled() {
    let home = scratch("unplaced-take");
    let recorder = started(&home, steady(1.0, Instant::now()));
    wait_for(&recorder, |_| recorder.peaks_after(0).len() == 50);
    recorder.finish();
    let take = take_of(&recorder);
    let own = take.parts[0].path.clone();
    assert_eq!(own, home.join("usual").join("Voice 1.wav"));
    assert_eq!(project_of(&own), Some(home.join("film.fcreator")));
    let usual = own.parent().unwrap();
    assert!(found_in(usual).is_empty(), "её держит живая программа");
    assert_eq!(offered_to_the_next_start(usual), from_ref(&own));
    holder_dies(usual);
    assert_eq!(found_in(usual), from_ref(&own));
    let restored = restore(&own, &sign_of(&own), GOES).unwrap();
    assert!(matches!(restored, Renamed::At(known) if known.path == own));
    assert!(found_in(usual).is_empty(), "теперь она у этой программы");
    // Её сохранили уже в другом файле, имя которого короче прежнего.
    let moved = home.join("x");
    belongs_to(&own, &moved);
    assert_eq!(project_of(&own), Some(moved));
    is_settled(&own);
    assert!(offered_to_the_next_start(usual).is_empty());
    assert!(own.exists() && !mark_of(&own).exists());
    fs::remove_dir_all(home).unwrap();
}

/// Свет погас вплотную к смене имени. Отметка к этому мигу уже на месте, и ни до, ни после запись не прячется.
#[test]
fn the_mark_lies_there_before_the_name() {
    let home = scratch("unplaced-order");
    let working = leave_unfinished(&home, 1);
    let named = home.join("Voice 1.wav");
    let (folder, before) = (home.clone(), working.clone());
    let (tell, told) = mpsc::channel();
    just_before_settling(&named, move || {
        let is_marked = mark_of(&folder.join("Voice 1.wav")).exists();
        tell.send((is_marked, offered_to_the_next_start(&folder)))
            .unwrap();
    });
    assert!(restore(&working, &sign_of(&working), GOES).is_ok());
    assert_eq!(told.recv().unwrap(), (true, vec![before]));
    assert_eq!(offered_to_the_next_start(&home), [named]);
    fs::remove_dir_all(home).unwrap();
}

/// Запись под этим именем чужая, или рядом ждёт отметка чужой: номер берут следующий, и о чужой ничего нового не говорят.
#[test]
fn a_number_somebody_has_is_left_alone() {
    let home = scratch("unplaced-taken");
    let working = leave_unfinished(&home, 1);
    fs::write(home.join("Voice 1.wav"), b"another").unwrap();
    let waiting = mark_of(&home.join("Voice 2.wav"));
    fs::write(&waiting, b"").unwrap();
    let restored = restore(&working, &sign_of(&working), GOES).unwrap();
    let third = home.join("Voice 3.wav");
    assert!(matches!(restored, Renamed::At(known) if known.path == third));
    assert!(!mark_of(&home.join("Voice 1.wav")).exists() && waiting.exists());
    // Запись убрал сам человек: отметка ни о чём не говорит. Свежую не трогают — имя под неё, может быть, дают прямо сейчас.
    assert!(found_in(&home).is_empty() && waiting.exists());
    is_old(&waiting);
    assert!(found_in(&home).is_empty() && !waiting.exists());
    fs::remove_dir_all(home).unwrap();
}

/// Поиск открыл ещё не названную запись, а пока он спрашивал о замке, её дописали, назвали и отпустили. Замок свободен, но брошенной её не зовут: под этим именем её уже нет.
#[test]
fn a_take_named_during_the_search_is_not_abandoned() {
    let home = scratch("unplaced-search");
    let working = leave_unfinished(&home, 1);
    let opened = || fs::File::open(&working).unwrap();
    let seen = look_at(&working, opened(), Locks::Kept).unwrap();
    assert!(matches!(seen, Seen::Unfinished(_)), "{seen:?}");
    let file = opened();
    fs::rename(&working, home.join("Voice 1.wav")).unwrap();
    let seen = look_at(&working, file, Locks::Kept).unwrap();
    assert!(matches!(seen, Seen::Nothing), "{seen:?}");
    fs::remove_dir_all(home).unwrap();
}

/// Проект с записью открыли после падения: отметка теперь у этой программы, и соседняя её не возьмёт — замок настоящий. Проект в ней назван нынешний. Программы снова не стало — она опять ничья.
#[test]
fn a_take_of_an_opened_project_belongs_to_this_program() {
    let home = scratch("unplaced-opened");
    let own = leave_restored(&home, 1);
    let is_locked = || {
        let mark = fs::File::open(mark_of(&own)).unwrap();
        mark.try_lock().is_err()
    };
    holder_dies(&home);
    assert!(!is_locked());
    assert_eq!(found_in(&home), from_ref(&own));
    takes_over(&own);
    assert!(is_locked() && found_in(&home).is_empty());
    let away = |_: &Path| unreachable!("её держит живая программа");
    assert!(discard(&own, &sign_of(&own), GOES, away).is_err() && own.exists());
    holder_dies(&home);
    // Сохранили — и одного этого довольно, чтобы взять её себе.
    let film = home.join("film.fcreator");
    belongs_to(&own, &film);
    assert!(is_locked());
    assert_eq!(project_of(&own), Some(film));
    fs::remove_dir_all(home).unwrap();
}

/// Имени записи не дали, и стоит она в проекте под рабочим. Отметка ложится и рядом с ней: пока программа жива, соседняя её не предлагает, а потом видно, чья она. Предлагают её один раз, а вернули под
/// постоянным именем — прежней отметки не остаётся.
#[test]
fn a_take_without_a_name_is_marked_too() {
    let home = scratch("unplaced-nameless");
    let own = leave_unfinished(&home, 1);
    let film = home.join("film.fcreator");
    belongs_to(&own, &film);
    assert!(found_in(&home).is_empty(), "проект с ней открыт");
    // В своём проекте её чинят на месте.
    let mended = restore(&own, &sign_of(&own), &|_| LastWord::InUse).unwrap();
    assert!(matches!(mended, Renamed::At(known) if known.path == own));
    let away = |_: &Path| unreachable!("она в проекте");
    let stays = discard(&own, &sign_of(&own), &|_| LastWord::InUse, away);
    assert_eq!(stays.unwrap(), Discarded::InUse);
    assert!(found_in(&home).is_empty(), "и держат дальше");
    holder_dies(&home);
    assert_eq!(found_in(&home), from_ref(&own));
    assert_eq!(project_of(&own), Some(film));
    let named = home.join("Voice 1.wav");
    assert!(restore(&own, &sign_of(&own), GOES).is_ok() && named.exists());
    assert!(!mark_of(&own).exists() && mark_of(&named).exists());
    // Чего нет, того не отмечают.
    takes_over(&own);
    assert!(!mark_of(&own).exists());
    fs::remove_dir_all(home).unwrap();
}

/// Не нужна — уходит вместе с отметкой. Корзина отказала — её предложат снова. Держит её живая программа — не трогают.
#[test]
fn an_unwanted_take_goes_away_with_its_mark() {
    let home = scratch("unplaced-unwanted");
    let named = leave_restored(&home, 1);
    let sign = sign_of(&named);
    let refuses = |_: &Path| Err(io::ErrorKind::PermissionDenied.into());
    assert!(discard(&named, &sign, GOES, refuses).is_err() && named.exists());
    holder_dies(&home);
    assert_eq!(
        discard(&named, &sign, &|_| LastWord::InUse, refuses).unwrap(),
        Discarded::InUse
    );
    assert_eq!(
        found_in(&home),
        from_ref(&named),
        "её по-прежнему предлагают"
    );
    assert!(discard(&named, &sign, GOES, refuses).is_err());
    let left = found_in(&home).remove(0);
    assert!(!mark_of(&named).exists());
    let away = |path: &Path| fs::remove_file(path);
    let gone = discard(&left, &sign_of(&left), GOES, away).unwrap();
    assert_eq!(gone, Discarded::Away);
    assert!(is_empty(&home));
    fs::remove_dir_all(home).unwrap();
}

/// Проект записи так и не взял: она снова под рабочим именем, и отметка ей больше не нужна. Отменённый дубль уходит вместе с отметкой.
#[test]
fn a_mark_never_outlives_what_it_was_for() {
    let home = scratch("unplaced-aside");
    let named = leave_restored(&home, 1);
    let aside = set_aside(&named, &sign_of(&named), GOES).unwrap();
    assert!(matches!(aside, Renamed::At(_)) && !mark_of(&named).exists());
    assert_eq!(found_in(&home), [home.join("Voice 1 (unfinished).wav")]);
    let named = leave_restored(&home.join("another"), 1);
    TakePart::whole(named.clone(), MediaTime::ZERO).remove();
    assert!(is_empty(named.parent().unwrap()));
    fs::remove_dir_all(home).unwrap();
}
