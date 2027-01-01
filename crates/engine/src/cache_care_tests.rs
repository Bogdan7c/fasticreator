#![allow(clippy::unwrap_used)]
use super::*;
use std::fs::FileTimes;

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("fasticreator-cache-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Кладёт расчёт, которым пользовались `hours` часов назад.
    fn put(&self, kind: CacheKind, name: &str, bytes: usize, hours: u64) -> PathBuf {
        let path = self.0.join(kind.folder()).join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![0; bytes]).unwrap();
        let used = SystemTime::now() - Duration::from_secs(hours * 3600);
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_times(FileTimes::new().set_modified(used)).unwrap();
        path
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// Предел без сроков хранения и без запаса места.
fn limited(limit: u64) -> Allowance {
    Allowance {
        limit,
        room: 0,
        opened: SystemTime::now(),
        keep_outdated: None,
        keep_unused: None,
    }
}

/// Прибирает кеш в этой папке: полки свободны, и всё, что должно уйти, уходит.
fn tidied(home: &Home, allowance: &Allowance) {
    let swept = CacheCare::of(home.0.clone()).tidy(allowance, &|| false);
    swept.left.unwrap();
}

fn hours(count: u64) -> Duration {
    Duration::from_secs(count * 3600)
}

/// Готовые кадры, которые перестали подходить монтажу `since` часов назад.
fn outdated(home: &Home, name: &str, bytes: usize, since: u64) -> PathBuf {
    let film = home.put(CacheKind::Frames, &format!("{name}/film"), bytes, 0);
    let mark = format!("{name}/{OUTDATED_MARK}");
    home.put(CacheKind::Frames, &mark, 0, since);
    film
}

#[test]
fn outdated_and_forgotten_work_leaves_when_its_time_is_up() {
    let home = Home::new("time");
    let old = outdated(&home, "00000000000000aa", 100, 30);
    let new = outdated(&home, "00000000000000bb", 100, 2);
    let needed = home.put(CacheKind::Frames, "00000000000000cc/film", 100, 0);
    let forgotten = home.put(CacheKind::Covers, "00000000000000dd", 100, 24 * 40);
    let mut allowance = limited(10_000);
    tidied(&home, &allowance);
    assert!(
        old.exists() && forgotten.exists(),
        "места хватает, срока нет"
    );
    allowance.keep_outdated = Some(hours(24));
    tidied(&home, &allowance);
    assert!(!old.exists() && new.exists() && needed.exists() && forgotten.exists());
    allowance.keep_unused = Some(hours(24 * 30));
    tidied(&home, &allowance);
    assert!(new.exists() && !forgotten.exists());
}

#[test]
fn room_is_made_from_what_the_open_project_does_not_need() {
    let home = Home::new("room");
    let useless = outdated(&home, "00000000000000aa", 100, 1);
    let foreign = home.put(CacheKind::Covers, "00000000000000bb", 100, 50);
    let ours = home.put(CacheKind::Covers, "00000000000000cc", 100, 2);
    let allowance = Allowance {
        room: 150,
        opened: SystemTime::now() - hours(3),
        ..limited(400)
    };
    // Занято 300 из 400: до запаса не хватает пятидесяти, и уходит негодное.
    tidied(&home, &allowance);
    assert!(!useless.exists() && foreign.exists());
    tidied(
        &home,
        &Allowance {
            room: 250,
            ..allowance
        },
    );
    assert!(!foreign.exists() && ours.exists());
    // Больше взять неоткуда: нужное проекту ради запаса не трогают.
    tidied(
        &home,
        &Allowance {
            room: 400,
            ..allowance
        },
    );
    assert!(ours.exists());
}

#[test]
fn the_oldest_goes_first_whatever_it_is_and_fresh_work_stays() {
    let home = Home::new("fit");
    let old = home.put(CacheKind::Covers, "00000000000000aa", 100, 50);
    let voice = home.put(CacheKind::CleanVoices, "00000000000000bb/part", 300, 9);
    let folder = voice.parent().unwrap();
    // Папка новее своего файла: её свежесть тоже важна, поэтому старим и её.
    let used = SystemTime::now() - Duration::from_secs(9 * 3600);
    fs::File::open(folder)
        .unwrap()
        .set_times(FileTimes::new().set_modified(used))
        .unwrap();
    let fresh = home.put(CacheKind::CameraMotion, "00000000000000cc", 500, 0);
    let foreign = home.put(CacheKind::Covers, "holiday.mp4", 900, 90);
    assert_eq!(
        measure(&home.0).0,
        [300, 0, 100, 500, 0, 0, 0, 0, 0, 0, 0, 0]
    );

    tidied(&home, &limited(850));
    assert!(!old.exists() && voice.exists() && fresh.exists());
    // Свежее остаётся, даже если предел меньше него.
    tidied(&home, &limited(10));
    assert!(!voice.exists() && fresh.exists());
    assert!(foreign.exists(), "чужой файл не наш");
}

#[test]
fn a_kind_is_cleared_alone_and_the_answer_is_remembered() {
    let home = Home::new("clear");
    let covers = home.put(CacheKind::Covers, "00000000000000aa", 100, 0);
    let motion = home.put(CacheKind::CameraMotion, "00000000000000cc", 500, 0);
    let unfinished = home.put(CacheKind::Covers, "00000000000000bb.part", 100, 0);
    let care = CacheCare::of(home.0.clone());
    assert_eq!(care.fill().usage(), None);
    assert!(!care.fill().is_full(1), "пока не смотрели, места хватает");
    let left = CacheUsage([0, 0, 0, 500, 0, 0, 0, 0, 0, 0, 0, 0]);
    let copy = care.fill().clone();
    let swept = care.clear(&[CacheKind::Covers], &|| false);
    assert_eq!((swept.freed, swept.left.unwrap()), (100, left));
    assert_eq!(copy.usage(), Some(left), "помнит и копия");
    assert!(copy.is_full(500) && !copy.is_full(1000));
    assert!(!covers.exists() && motion.exists());
    assert!(unfinished.exists(), "его ещё пишут");
}

/// Чужая программа называет вид тем же словом, каким чтение `engine.cache` рассказывает, сколько он занимает: это имя папки.
#[test]
fn a_kind_has_one_name_everywhere() {
    for kind in CacheKind::ALL {
        assert_eq!(serde_json::to_value(kind).unwrap(), kind.folder());
    }
}

/// Передумали посреди уборки: дальше ничего не стирают, а прежний ответ остаётся.
#[test]
fn a_stopped_clearing_takes_nothing_more() {
    let home = Home::new("stopped");
    let covers = home.put(CacheKind::Covers, "00000000000000aa", 100, 0);
    let care = CacheCare::of(home.0.clone());
    for done in [
        care.clear(&[CacheKind::Covers], &|| true),
        care.tidy(&limited(1), &|| true),
    ] {
        assert_eq!(done.left.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(done.freed, 0);
    }
    assert!(covers.exists());
    assert_eq!(care.fill().usage(), None);
}

/// Очистка застала запись на полпути. Ждёт её, стирает всё, что было до неё, а сделанное после — цело. Освобождённым называют только стёртое.
#[test]
fn a_write_and_a_clearing_never_meet() {
    let home = Home::new("writing");
    let care = CacheCare::of(home.0.clone());
    let film = home.put(CacheKind::Cutouts, "00000000000000aa", 100, 0);
    let writing = care.write(CacheKind::Cutouts, &|| false).unwrap();
    std::thread::scope(|both| {
        let clearing = both.spawn(|| care.clear(&[CacheKind::Cutouts], &|| false));
        // Очистка уже стоит у полки: второй писатель на неё не попадает.
        while care.write(CacheKind::Cutouts, &|| true).is_some() {
            std::thread::yield_now();
        }
        assert!(film.exists(), "её ещё пишут");
        fs::write(&film, [0; 300]).unwrap();
        let before = writing.era();
        drop(writing);
        // Полку дадут, только когда на ней уже пусто.
        let again = care.write(CacheKind::Cutouts, &|| false).unwrap();
        assert_ne!(again.era(), before);
        assert!(!film.exists());
        home.put(CacheKind::Cutouts, "00000000000000aa", 50, 0);
        drop(again);
        assert_eq!(clearing.join().unwrap().freed, 300);
        assert!(film.exists(), "написанное после очистки цело");
    });
}

/// Полку не отпускают. Её оставляют как есть и называют, а соседнюю чистят всё равно.
#[test]
fn a_shelf_that_is_held_too_long_is_left_alone() {
    let home = Home::new("held");
    let care = CacheCare::of(home.0.clone());
    let film = home.put(CacheKind::Cutouts, "00000000000000aa", 100, 0);
    let frames = home.put(CacheKind::Frames, "00000000000000bb", 40, 0);
    let _writing = care.write(CacheKind::Cutouts, &|| false).unwrap();
    let kinds = [CacheKind::Cutouts, CacheKind::Frames];
    let swept = care.clear_within(Duration::ZERO, &kinds, &|| false);
    assert_eq!((swept.freed, swept.held), (40, vec![CacheKind::Cutouts]));
    assert!(film.exists() && !frames.exists());
    assert_eq!(care.era(CacheKind::Cutouts), 0, "прежнему можно верить");
}

/// Экспорту нужны маски: их не стирает ни просьба, ни уборка, сколько бы места ни не хватало. Кончился экспорт — стирают, как всё.
#[test]
fn what_an_export_keeps_is_left_alone() {
    let home = Home::new("export");
    let mask = home.put(CacheKind::Cutouts, "00000000000000aa", 100, 50);
    let frame = home.put(CacheKind::Frames, "00000000000000bb", 100, 40);
    let care = CacheCare::of(home.0.clone());
    let kept = care.keep_for_export();
    let second = care.keep_for_export();
    let swept = care.tidy(&limited(10), &|| false);
    assert_eq!(swept.in_export, [CacheKind::Cutouts]);
    assert_eq!((swept.freed, swept.left.unwrap().whole()), (100, 100));
    assert!(
        mask.exists() && !frame.exists(),
        "место освобождает остальное"
    );
    drop(kept);
    let swept = care.clear(&[CacheKind::Cutouts], &|| false);
    assert_eq!(swept.in_export, [CacheKind::Cutouts], "второй ещё идёт");
    assert!(mask.exists() && swept.left.is_ok());
    assert_eq!(care.era(CacheKind::Cutouts), 0);
    drop(second);
    assert_eq!(care.clear(&[CacheKind::Cutouts], &|| false).freed, 100);
    assert!(!mask.exists());
}

/// Видео попросили посреди очистки. Она уступает на следующем же файле, честно говорит, сколько успела, а экспорт ждёт только этого и начинает не раньше.
#[test]
fn a_clearing_gives_way_to_an_export() {
    let home = Home::new("gives-way");
    let masks = ["00000000000000aa", "00000000000000bb", "00000000000000cc"];
    let masks = masks.map(|name| home.put(CacheKind::Cutouts, name, 100, 5));
    let care = CacheCare::of(home.0.clone());
    let kept = std::cell::OnceCell::new();
    let swept = care.clear(&[CacheKind::Cutouts, CacheKind::Frames], &|| {
        if kept.get().is_none() && masks.iter().any(|mask| !mask.exists()) {
            let own = care.keep_for_export();
            assert!(!own.settle(&|| true), "с полки ещё стирают");
            kept.set(own).unwrap();
        }
        false
    });
    assert_eq!(
        (swept.freed, &*swept.in_export),
        (100, &[CacheKind::Cutouts][..])
    );
    assert_eq!(masks.iter().filter(|mask| mask.exists()).count(), 2);
    assert!(swept.left.is_ok(), "это не беда");
    assert!(kept.get().unwrap().settle(&|| false));
    assert_ne!(care.era(CacheKind::Cutouts), 0, "стёртому больше не верят");
}

/// То же посреди уборки: с полки, которая понадобилась экспорту, больше не уходит ничего, а место освобождают остальные.
#[test]
fn a_tidying_gives_way_to_an_export_too() {
    let home = Home::new("tidy-gives-way");
    let masks = ["00000000000000aa", "00000000000000bb"];
    let masks = masks.map(|name| home.put(CacheKind::Cutouts, name, 100, 50));
    let frame = home.put(CacheKind::Frames, "00000000000000cc", 100, 40);
    let care = CacheCare::of(home.0.clone());
    let kept = std::cell::OnceCell::new();
    let swept = care.tidy(&limited(10), &|| {
        if kept.get().is_none() && masks.iter().any(|mask| !mask.exists()) {
            kept.set(care.keep_for_export()).unwrap();
        }
        false
    });
    assert_eq!(masks.iter().filter(|mask| mask.exists()).count(), 1);
    assert!(!frame.exists());
    assert_eq!(
        (swept.freed, &*swept.in_export),
        (200, &[CacheKind::Cutouts][..])
    );
}

/// Уборка говорит номером полки, откуда она что-нибудь взяла. Где ничего не стёрто, готовому верят по-прежнему.
#[test]
fn a_tidied_shelf_gets_another_number() {
    let home = Home::new("number");
    home.put(CacheKind::Frames, "00000000000000aa", 100, 50);
    home.put(CacheKind::Covers, "00000000000000bb", 100, 40);
    let care = CacheCare::of(home.0.clone());
    assert_eq!(care.tidy(&limited(500), &|| false).freed, 0);
    assert_eq!(care.era(CacheKind::Frames), 0);
    assert_eq!(care.tidy(&limited(150), &|| false).freed, 100);
    assert_ne!(care.era(CacheKind::Frames), 0);
    assert_eq!(care.era(CacheKind::Covers), 0);
}

/// Физику впрок раньше складывали в кеш. Теперь её оттуда не берёт никто: своё уходит, чужое остаётся.
#[test]
fn a_shelf_that_is_no_more_is_emptied() {
    let home = Home::new("retired");
    let folder = home.0.join("physics");
    fs::create_dir_all(&folder).unwrap();
    let put = |name: &str| {
        let path = folder.join(name);
        fs::write(&path, [0; 100]).unwrap();
        path
    };
    let ready = put("00000000000000aa");
    let draft = put("00000000000000bb.77-part");
    let foreign = put("notes.txt");
    let care = CacheCare::of(home.0.clone());
    let swept = care.tidy(&limited(10_000), &|| false);
    assert_eq!(swept.freed, 200);
    assert!(!ready.exists() && !draft.exists() && foreign.exists());
    fs::remove_file(&foreign).unwrap();
    care.tidy(&limited(10_000), &|| false).left.unwrap();
    assert!(!folder.exists());
    care.tidy(&limited(10_000), &|| false).left.unwrap();
}
