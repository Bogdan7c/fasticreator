//! Файлы, о переменах в которых система промолчала: их находит взгляд, и дальше за ними следят так же, как если бы она рассказала.
use super::*;
use crate::{
    disk_news::{Kept, deaf::Deaf},
    test_support::TempDir,
};
use std::sync::mpsc::{Receiver, channel};

const EVERY: Duration = Duration::from_millis(200);
/// Тихий срок.
const QUIET: Duration = EVERY.saturating_mul(TIMES_RARER);

struct Bench {
    watch: FileWatch,
    rung: Receiver<()>,
    file: PathBuf,
}

impl Bench {
    /// Следит за файлом, и частые взгляды уже позади.
    fn over(file: PathBuf) -> Self {
        let (ring, rung) = channel();
        let watch = FileWatch::start(move || {
            let _ = ring.send(());
        })
        .unwrap();
        watch.keep(&BTreeSet::from([file.clone()]), EVERY);
        let bench = Self { watch, rung, file };
        bench.believed_within(QUIET * 5);
        std::thread::sleep(EVERY * 5);
        bench
    }

    /// Ждёт, пока файлу не поверят таким, какой он сейчас. Ответ — дождались ли за `most`.
    fn believed_within(&self, most: Duration) -> bool {
        let until = Instant::now() + most;
        let now = Some(Standing::at(&self.file));
        while self.watch.settled(&self.file) != now {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let _ = self.rung.recv_timeout(left);
        }
        true
    }
}

/// Перемене верят со второго взгляда. Новости не было — второй всё равно скорый: первым успели потратить тихий срок, и другого не ждут.
#[test]
fn a_change_met_by_a_rare_look_is_checked_soon() {
    let folder = TempDir::new("watch-lost");
    let file = folder.file("cities.csv");
    fs::write(&file, "one").unwrap();
    let _lost = Deaf::lost(folder.path());
    let bench = Bench::over(file.clone());
    fs::write(&file, "one, two").unwrap();
    assert!(bench.believed_within(QUIET + QUIET / 2));
}

/// Файл на сетевом диске смотрят со сроком человека: о чужой записи там не расскажут.
#[test]
fn a_file_on_a_network_disk_is_looked_at_as_often_as_asked() {
    let folder = TempDir::new("watch-remote");
    let file = folder.file("cities.csv");
    fs::write(&file, "one").unwrap();
    let _remote = Deaf::remote(folder.path());
    let bench = Bench::over(file.clone());
    fs::write(&file, "one, two").unwrap();
    assert!(bench.believed_within(QUIET / 2));
}

/// Сервер отвалился, и зависли сразу десять его файлов. За местными смотрят как прежде: рук у них своих хватает.
#[test]
fn a_dead_server_does_not_take_the_hands_of_local_files() {
    a_dead_server_is_met_by(|server| server.to_owned());
}

/// То же, а к серверу ведёт ссылка из местной папки: по имени файла этого не видно.
#[cfg(unix)]
#[test]
fn a_dead_server_behind_a_link_does_not_either() {
    a_dead_server_is_met_by(|server| {
        let link = server.with_file_name("films");
        std::os::unix::fs::symlink(server, &link).unwrap();
        link
    });
}

/// `way` — какой папкой зовут сервер в проекте.
fn a_dead_server_is_met_by(way: fn(&Path) -> PathBuf) {
    const SOON: Duration = Duration::from_millis(5);
    let folder = TempDir::new("watch-server");
    let server = folder.file("server");
    fs::create_dir(&server).unwrap();
    let _remote = Deaf::remote(&server);
    let server = way(&server);
    let far = (0..10).map(|number| server.join(format!("{number}.mov")));
    let mut files: BTreeSet<PathBuf> = far.collect();
    files.iter().for_each(|file| fs::write(file, "1").unwrap());
    let near = folder.file("voice.wav");
    fs::write(&near, "1").unwrap();
    files.insert(near.clone());
    let (ring, rung) = channel();
    let watch = FileWatch::start(move || {
        let _ = ring.send(());
    })
    .unwrap();
    let (wake, asleep) = channel::<()>();
    let asleep = Mutex::new(asleep);
    let dead = server.clone();
    watch.before_look(move |path| {
        if path.starts_with(&dead) {
            let _ = asleep.lock().unwrap().recv();
        }
    });
    watch.keep(&files, SOON);
    let until = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_so() {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            let _ = rung.recv_timeout(SOON);
        }
    };
    let is_silent = |path: &PathBuf| watch.unsettled(path) == Some(Unsettled::DiskIsSilent);
    until("слова о сервере", &|| {
        files.iter().filter(|path| is_silent(path)).count() > MOST_SILENT
    });
    fs::write(&near, "12").unwrap();
    until("перемены местного", &|| {
        watch.settled(&near) == Some(Standing::at(&near))
    });
    // Сервер ожил.
    drop(wake);
    until("всех", &|| {
        files
            .iter()
            .all(|path| watch.settled(path) == Some(Standing::at(path)))
    });
}

/// Папку по дороге к файлу перевели на другую ссылкой. Об этом система молчит, и находит перемену редкий взгляд, а следят дальше уже за новой папкой.
#[cfg(unix)]
#[test]
fn a_link_that_leads_elsewhere_is_followed_there() {
    use std::os::unix::fs::symlink;
    let folder = TempDir::new("watch-moved");
    for (version, text) in [("v1", "one"), ("v2", "one, two")] {
        fs::create_dir(folder.file(version)).unwrap();
        fs::write(folder.file(version).join("cities.csv"), text).unwrap();
    }
    let (now, draft) = (folder.file("now"), folder.file("draft"));
    symlink(folder.file("v1"), &now).unwrap();
    let bench = Bench::over(now.join("cities.csv"));
    symlink(folder.file("v2"), &draft).unwrap();
    fs::rename(&draft, &now).unwrap();
    assert!(bench.believed_within(QUIET * 5));
    std::thread::sleep(EVERY * 5);
    fs::write(folder.file("v2/cities.csv"), "one, two, three").unwrap();
    assert!(bench.believed_within(QUIET / 2), "следят за прежней папкой");
}

/// Файлы те же, и слышно обо всех, но под ними сменилась папка: что случилось до подписки на новую, новостью уже не станет.
#[test]
fn a_renewed_subscription_is_a_reason_to_look() {
    let asked = BTreeSet::from([PathBuf::from("/films/cities.csv")]);
    let mut listening = listening::Listening::default();
    let kept = |is_renewed| Kept {
        heard: Heard::Everything,
        is_renewed,
    };
    listening.subscribed(asked.clone(), kept(true));
    assert!(listening.take_news());
    listening.subscribed(asked.clone(), kept(false));
    assert!(!listening.take_news(), "всё по-прежнему");
    listening.subscribed(asked, kept(true));
    assert!(listening.take_news());
}
