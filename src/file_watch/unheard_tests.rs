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
