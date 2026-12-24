#![allow(clippy::unwrap_used)]
use super::*;
use std::fs::FileTimes;

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("fasticut-cache-{name}-{}", std::process::id()));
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
    assert_eq!(measure(&home.0).0, [300, 100, 500, 0, 0]);

    fit(&home.0, 850).unwrap();
    assert!(!old.exists() && voice.exists() && fresh.exists());
    // Свежее остаётся, даже если предел меньше него.
    fit(&home.0, 10).unwrap();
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
    assert_eq!(care.news(), Some(CacheUsage([0, 0, 500, 0, 0])));
    assert!(!covers.exists() && motion.exists());
}
