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
    tidy(&home.0, &allowance).unwrap();
    assert!(
        old.exists() && forgotten.exists(),
        "места хватает, срока нет"
    );
    allowance.keep_outdated = Some(hours(24));
    tidy(&home.0, &allowance).unwrap();
    assert!(!old.exists() && new.exists() && needed.exists() && forgotten.exists());
    allowance.keep_unused = Some(hours(24 * 30));
    tidy(&home.0, &allowance).unwrap();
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
    tidy(&home.0, &allowance).unwrap();
    assert!(!useless.exists() && foreign.exists());
    tidy(
        &home.0,
        &Allowance {
            room: 250,
            ..allowance
        },
    )
    .unwrap();
    assert!(!foreign.exists() && ours.exists());
    // Больше взять неоткуда: нужное проекту ради запаса не трогают.
    tidy(
        &home.0,
        &Allowance {
            room: 400,
            ..allowance
        },
    )
    .unwrap();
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
        [300, 0, 100, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );

    tidy(&home.0, &limited(850)).unwrap();
    assert!(!old.exists() && voice.exists() && fresh.exists());
    // Свежее остаётся, даже если предел меньше него.
    tidy(&home.0, &limited(10)).unwrap();
    assert!(!voice.exists() && fresh.exists());
    assert!(foreign.exists(), "чужой файл не наш");
}

#[test]
fn a_kind_is_cleared_alone_and_the_window_hears_about_it() {
    let home = Home::new("clear");
    let covers = home.put(CacheKind::Covers, "00000000000000aa", 100, 0);
    let motion = home.put(CacheKind::CameraMotion, "00000000000000cc", 500, 0);
    let (tell, told) = channel();
    let care = CacheCare::start(home.0.clone(), move || tell.send(()).unwrap()).unwrap();
    assert_eq!(care.news(), None);
    care.clear(CacheKind::Covers);
    told.recv().unwrap();
    assert_eq!(
        care.news(),
        Some(CacheUsage([0, 0, 0, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0]))
    );
    assert!(!covers.exists() && motion.exists());
}
