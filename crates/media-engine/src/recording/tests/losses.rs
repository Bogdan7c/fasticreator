//! Беды диска и карты. Простая модель знает о каждом поданном отсчёте, и каждый обязан либо лежать в файле на своём месте, либо быть посчитан пропавшим.
use super::*;
use crate::recording::wav::{HEADER_BYTES, is_marked, rate_in};
use std::ops::Range;

/// Тысяча отсчётов в секунду: счёт тот же, а ждать недолго.
const SLOW_RATE: u32 = 1000;

/// Что с диском после отказа.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Then {
    /// Снова здоров: отказ был один.
    #[default]
    Heals,
    /// Места нет. Написанное раньше менять можно.
    StaysFull,
    /// Не принимает больше ничего.
    IsDead,
}

/// Чего ждать от диска.
#[derive(Default)]
struct Trouble {
    /// Столько байт ещё примет, а на следующем откажет.
    bytes_left: Option<u64>,
    then: Then,
    /// Столько раз откажется подтвердить.
    refuses_to_confirm: u32,
    /// Молчит, пока не отпустят.
    hangs: bool,
    /// Сколько файлов на нём завели.
    created: u32,
}

#[derive(Clone, Default)]
pub(in crate::recording) struct BadDisk(Arc<(Mutex<Trouble>, std::sync::Condvar)>);

impl BadDisk {
    fn trouble(&self) -> MutexGuard<'_, Trouble> {
        self.0.0.lock().unwrap()
    }

    fn change(&self, change: impl FnOnce(&mut Trouble)) {
        change(&mut self.trouble());
        self.0.1.notify_all();
    }

    /// Столько раз откажется подтвердить написанное.
    pub(in crate::recording) fn refuse_to_confirm(&self, times: u32) {
        self.change(|own| own.refuses_to_confirm = times);
    }

    fn answer(&self) -> MutexGuard<'_, Trouble> {
        let hung = self.0.1.wait_while(self.trouble(), |own| own.hangs);
        hung.unwrap()
    }
}

struct BadFile {
    disk: BadDisk,
    file: Box<dyn DiskFile>,
}

impl BadFile {
    /// Сколько из этих байт диск примет.
    fn accepts(&self, bytes: usize) -> usize {
        let mut trouble = self.disk.answer();
        let Some(left) = &mut trouble.bytes_left else {
            return bytes;
        };
        let accepted = bytes.min(*left as usize);
        *left -= accepted as u64;
        if accepted < bytes && trouble.then == Then::Heals {
            trouble.bytes_left = None;
        }
        accepted
    }

    /// На полном диске написанное раньше менять ещё можно: нового места это не просит.
    fn accepts_rewrite(&self, bytes: usize) -> usize {
        let is_full = self.disk.answer().then == Then::StaysFull;
        if is_full { bytes } else { self.accepts(bytes) }
    }
}

impl Disk for BadDisk {
    fn create(&self, path: &Path) -> io::Result<Box<dyn DiskFile>> {
        self.answer().created += 1;
        Ok(Box::new(BadFile {
            disk: self.clone(),
            file: RealDisk.create(path)?,
        }))
    }
}

fn full() -> io::Error {
    io::ErrorKind::StorageFull.into()
}

impl DiskFile for BadFile {
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        let accepted = self.accepts(bytes.len());
        self.file.append(&bytes[..accepted])?;
        if accepted == bytes.len() {
            Ok(())
        } else {
            Err(full())
        }
    }

    fn rewrite(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let accepted = self.accepts_rewrite(bytes.len());
        self.file.rewrite(at, &bytes[..accepted])?;
        if accepted == bytes.len() {
            Ok(())
        } else {
            Err(full())
        }
    }

    fn read(&mut self, at: u64, into: &mut [u8]) -> io::Result<()> {
        self.file.read(at, into)
    }

    fn confirm(&mut self) -> io::Result<()> {
        let mut trouble = self.disk.answer();
        if trouble.refuses_to_confirm > 0 {
            trouble.refuses_to_confirm -= 1;
            return Err(io::Error::other("the drive does not answer"));
        }
        drop(trouble);
        self.file.confirm()
    }

    fn length(&mut self) -> io::Result<u64> {
        self.file.length()
    }

    fn clear(&mut self) -> io::Result<()> {
        self.file.clear()
    }

    fn identity(&self) -> Option<FileIdentity> {
        self.file.identity()
    }
}

/// Источник, который ведёт проверка, и всё, что она в него подала.
struct Bench {
    home: PathBuf,
    disk: BadDisk,
    recorder: Recorder,
    feed: Arc<Mutex<Option<Feed>>>,
    gauge: Arc<Gauge>,
    began: Instant,
    /// Что стоит на каждом месте записи. `None` — потеряла карта.
    model: Vec<Option<f32>>,
}

/// Открытый источник: закрывают его вместе с этим.
struct Held(Arc<Mutex<Option<Feed>>>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.lock().unwrap().take();
    }
}

impl Bench {
    fn new(name: &str, stock: Duration) -> Self {
        let home = scratch(name);
        let disk = BadDisk::default();
        let feed = Arc::new(Mutex::new(None));
        let own = feed.clone();
        let (tell, told) = mpsc::channel();
        let open = move |maker: FeedMaker| {
            *own.lock().unwrap() = Some(maker.feed(SLOW_RATE, 1));
            tell.send(maker.gauge.clone()).unwrap();
            Ok((Held(own), SLOW_RATE))
        };
        let rules = RecordingRules {
            stock,
            confirm_every: Duration::from_millis(15),
        };
        let place = (folders(&home), Arc::new(disk.clone()) as Arc<dyn Disk>);
        let recorder = Recorder::start_with(place, rules, (Cutoff::never(), silent_wake()), open);
        let gauge = told.recv().unwrap();
        wait_for(&recorder, |phase| *phase != RecordingPhase::Opening);
        Self {
            home,
            disk,
            recorder,
            feed,
            gauge,
            began: Instant::now() + Duration::from_secs(5),
            model: Vec::new(),
        }
    }

    /// Говорят столько отсчётов подряд. Каждый отличается от всех остальных.
    fn says(&mut self, samples: usize) {
        let at = self.model.len();
        let value = |index: usize| (index + 1) as f32 / (1 << 23) as f32;
        let said: Vec<f32> = (at..at + samples).map(value).collect();
        let captured = self.began + Duration::from_millis(at as u64);
        let mut feed = self.feed.lock().unwrap();
        // Запись могла закончиться сама: микрофон уже закрыт, и слушать некому.
        let Some(feed) = &mut *feed else { return };
        feed.accept(&said, captured);
        self.model.extend(said.into_iter().map(Some));
    }

    /// Карта теряет кусок. Узнают о нём по следующему.
    fn skips(&mut self, samples: usize) {
        if self.model.is_empty() || self.feed.lock().unwrap().is_none() {
            return;
        }
        self.gauge.note_skip();
        self.model.extend(std::iter::repeat_n(None, samples));
        self.says(1);
    }

    /// Ждёт, пока поток микрофона всё заберёт.
    fn is_heard(&self) {
        sleep(Duration::from_millis(40));
    }

    fn ends(&self) -> RecordingPhase {
        self.recorder.finish();
        wait_for(&self.recorder, is_over)
    }

    /// Сверяет итог с моделью: каждый отсчёт на своём месте или посчитан.
    fn is_accounted_for(&self, phase: &RecordingPhase, note: &str) {
        let parts: &[TakePart] = match phase {
            RecordingPhase::Finished(take) => &take.parts,
            _ => &[],
        };
        let mut is_saved = vec![false; self.model.len()];
        for part in parts {
            let (at, samples) = sound_of(part, note);
            assert!(at.end <= self.model.len(), "{note}: в файле лишнее");
            for (place, sample) in at.zip(samples) {
                let expected = self.model[place];
                // На месте пропавшего — тишина, и ничто другое.
                assert!(
                    sample == 0.0 || Some(sample) == expected,
                    "{note}: на месте {place} {sample} вместо {expected:?}"
                );
                is_saved[place] |= sample != 0.0;
            }
        }
        self.is_kept_once(parts, &is_saved, note);
        let missing = is_saved.iter().filter(|is_saved| !**is_saved).count();
        let lost = self.recorder.lost();
        let told = lost.by_disk.to_samples(SLOW_RATE) + lost.by_card.to_samples(SLOW_RATE);
        assert_eq!(
            told, missing as i64,
            "{note}: пропало {missing}, сказали {lost:?}"
        );
        assert!(
            !self.recorder.is_microphone_open(),
            "{note}: микрофон открыт"
        );
        if let RecordingPhase::Finished(take) = phase {
            assert_eq!(take.lost, lost);
        }
    }

    /// Под рабочим именем остаётся только то, чего в дубле нет: остальное предлагали бы вернуть в каждый следующий запуск. И всё оставшееся названо.
    fn is_kept_once(&self, parts: &[TakePart], is_saved: &[bool], note: &str) {
        let left = self.recorder.left();
        for path in self.working() {
            let bytes = std::fs::read(&path).unwrap();
            if !is_marked(&bytes) || parts.iter().any(|part| part.path == path) {
                continue;
            }
            let sound = bytes.get(HEADER_BYTES as usize..).unwrap_or_default();
            let (sound, _) = sound.as_chunks::<4>();
            let mut places = sound.iter().filter_map(|sample| {
                let number = f32::from_le_bytes(*sample) * (1 << 23) as f32;
                (number as usize).checked_sub(1)
            });
            let path = path.display();
            assert!(
                places.any(|place| !is_saved[place]),
                "{note}: {path} повторяет дубль"
            );
            let is_named = left
                .iter()
                .any(|own| own.display().to_string() == path.to_string());
            assert!(is_named, "{note}: о {path} не сказали");
        }
    }

    fn working(&self) -> Vec<PathBuf> {
        let folders = ["usual", "rescued"].map(|name| self.home.join(name));
        let entries = folders.iter().filter_map(|own| std::fs::read_dir(own).ok());
        let paths = entries.flatten().map(|entry| entry.unwrap().path());
        paths.filter(|path| shelf::is_working(path)).collect()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.disk.change(|own| *own = Trouble::default());
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// Места и отсчёты готового файла. Заголовок обязан обещать ровно их.
fn sound_of(part: &TakePart, note: &str) -> (Range<usize>, Vec<f32>) {
    let bytes = std::fs::read(&part.path).unwrap();
    let (head, sound) = bytes.split_at(HEADER_BYTES as usize);
    assert_eq!(rate_in(head), Some(SLOW_RATE), "{note}: заголовок испорчен");
    let promised = u32::from_le_bytes(head[52..56].try_into().unwrap()) as usize;
    let samples = part.length.to_samples(SLOW_RATE) as usize;
    assert_eq!(promised, samples * 4, "{note}: заголовок обещает другое");
    assert!(sound.len() >= promised, "{note}: звука меньше обещанного");
    let (sound, _) = sound[..promised].as_chunks::<4>();
    let sound = sound.iter().map(|one| f32::from_le_bytes(*one)).collect();
    let start = part.start.to_samples(SLOW_RATE) as usize;
    (start..start + samples, sound)
}

/// Диск молчит дольше, чем хватает запаса. Микрофон это не держит: о потере сказано ещё во время записи, закрывается он сразу, а длительность точная.
#[test]
fn a_hung_disk_costs_only_what_did_not_fit_and_says_so_at_once() {
    let mut bench = Bench::new("hung", Duration::from_secs(2));
    bench.says(500);
    bench.is_heard();
    bench.disk.change(|own| own.hangs = true);
    // Первый кусок уходит к диску и висит там, но место в запасе занимает и он.
    for _ in 0..30 {
        bench.says(500);
        bench.is_heard();
    }
    let lost = bench.recorder.lost();
    assert_eq!(lost.by_card, MediaTime::ZERO);
    assert_eq!(lost.by_disk.to_samples(SLOW_RATE), 15_000 - 2000);
    assert_eq!(bench.recorder.phase(), RecordingPhase::Recording);
    bench.recorder.finish();
    let patience = Instant::now() + Duration::from_secs(5);
    while bench.recorder.is_microphone_open() {
        assert!(Instant::now() < patience, "микрофон ждёт диска");
        sleep(Duration::from_millis(2));
    }
    assert_eq!(
        bench.recorder.phase(),
        RecordingPhase::Recording,
        "файл ещё пишут"
    );
    bench.disk.change(|own| own.hangs = false);
    let phase = bench.ends();
    bench.is_accounted_for(&phase, "диск завис");
    let RecordingPhase::Finished(take) = phase else {
        panic!("{phase:?}");
    };
    assert_eq!(take.length.to_samples(SLOW_RATE), 15_500);
    assert_eq!((take.parts.len(), take.interrupted), (1, None));
}

/// Диск отказал на любом байте, и на звуке, и посреди заголовка. Дальше он снова пишет, и ни один отсчёт не пропал: продолжение лежит в новом файле.
#[test]
fn a_write_that_fails_anywhere_loses_nothing() {
    for bytes in [0, 1, 3, 4, 57, 399, 400, 1201, 1300] {
        let note = format!("отказ через {bytes} байт");
        let mut bench = Bench::new("one-error", Duration::from_secs(60));
        bench.says(300);
        bench.is_heard();
        let created = bench.disk.trouble().created;
        bench.disk.change(|own| own.bytes_left = Some(bytes));
        let patience = Instant::now() + Duration::from_secs(5);
        while bench.disk.trouble().created == created {
            assert!(Instant::now() < patience, "{note}: отказа не заметили");
            bench.says(20);
            sleep(Duration::from_millis(3));
        }
        bench.says(700);
        let phase = bench.ends();
        bench.is_accounted_for(&phase, &note);
        assert!(
            bench.recorder.lost().is_none(),
            "{note}: {:?}",
            bench.recorder.lost()
        );
        let RecordingPhase::Finished(take) = phase else {
            panic!("{note}: {phase:?}");
        };
        assert_eq!(take.interrupted, None, "{note}");
        assert_eq!(take.length.to_samples(SLOW_RATE), bench.model.len() as i64);
    }
}

/// Диск перестал подтверждать написанное. Тому, что он не подтвердил, не верят: оно ещё в памяти и ложится в новый файл.
#[test]
fn what_the_drive_did_not_confirm_is_written_again() {
    let mut bench = Bench::new("unconfirmed", Duration::from_secs(60));
    for step in 0..12 {
        if step % 4 == 2 {
            bench.disk.change(|own| own.refuses_to_confirm = 1);
        }
        bench.says(150);
        bench.is_heard();
    }
    let phase = bench.ends();
    bench.is_accounted_for(&phase, "не подтвердил");
    assert!(bench.recorder.lost().is_none());
    let RecordingPhase::Finished(take) = phase else {
        panic!("{phase:?}");
    };
    assert_eq!(take.parts.len(), 4, "по файлу на каждый отказ");
    for pair in take.parts.windows(2) {
        let end = pair[0].start.saturating_add(pair[0].length);
        assert!(
            pair[1].start < end,
            "соседние файлы не заходят друг на друга"
        );
    }
}

/// Место для продолжения искали дважды: первое приняло звук, но не подтвердило. Всё, что в нём было, лежит в соседних файлах, и возвращать его потом не предлагают.
#[test]
fn a_place_that_was_tried_in_vain_leaves_nothing_to_restore() {
    let mut bench = Bench::new("tried", Duration::from_secs(60));
    bench.says(300);
    bench.is_heard();
    bench.disk.change(|own| own.refuses_to_confirm = 2);
    let patience = Instant::now() + Duration::from_secs(5);
    while bench.disk.trouble().refuses_to_confirm > 0 {
        assert!(Instant::now() < patience, "диск не спрашивали");
        sleep(Duration::from_millis(3));
    }
    bench.says(300);
    let phase = bench.ends();
    bench.is_accounted_for(&phase, "искали дважды");
    assert!(bench.recorder.lost().is_none());
    assert_eq!(bench.working(), Vec::<PathBuf>::new());
    assert_eq!(bench.recorder.left(), Vec::<PathBuf>::new());
}

/// Писать больше некуда. Запись кончается сразу, микрофон закрыт, сказанное до этого цело, а остальное посчитано.
#[test]
fn a_full_disk_ends_the_recording_and_keeps_what_was_said() {
    let mut bench = Bench::new("full", Duration::from_secs(60));
    bench.says(2000);
    bench.is_heard();
    bench.disk.change(|own| {
        own.bytes_left = Some(500);
        own.then = Then::StaysFull;
    });
    let patience = Instant::now() + Duration::from_secs(5);
    while !is_over(&bench.recorder.phase()) {
        assert!(Instant::now() < patience, "запись идёт в никуда");
        bench.says(50);
        sleep(Duration::from_millis(3));
    }
    let phase = bench.recorder.phase();
    bench.is_accounted_for(&phase, "место кончилось");
    let RecordingPhase::Finished(take) = phase else {
        panic!("{phase:?}");
    };
    assert!(take.interrupted.is_some());
    assert!(take.length.to_samples(SLOW_RATE) >= 2000);
    assert!(take.lost.by_disk > MediaTime::ZERO);
}

/// Любые беды в любом порядке.
#[test]
fn every_sample_is_either_in_its_place_or_counted() {
    let seeds = match std::env::var("VOICE_SEED") {
        Ok(seed) => {
            let seed: u64 = seed.parse().unwrap();
            seed..seed + 1
        }
        Err(_) => 1..80,
    };
    let seeds: Vec<u64> = seeds.collect();
    std::thread::scope(|scope| {
        for own in seeds.chunks(seeds.len().div_ceil(8)) {
            scope.spawn(|| own.iter().for_each(|seed| random_recording(*seed)));
        }
    });
}

fn random_recording(seed: u64) {
    let note = format!("VOICE_SEED={seed}");
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut dice = |sides: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % sides
    };
    let mut bench = Bench::new("random", Duration::from_millis(200 + dice(3000)));
    let mut done = Vec::new();
    for _ in 0..20 + dice(60) {
        let act = dice(27);
        done.push(act);
        if matches!(act, 4..=6 | 24..=26) {
            // Файлы портят только у идущей записи: готовый дубль человек вправе и стереть.
            bench.disk.change(|own| *own = Trouble::default());
            sleep(Duration::from_millis(20));
            if is_over(&bench.recorder.phase()) {
                break;
            }
        }
        match act {
            0 => bench.skips(1 + dice(400) as usize),
            1 => bench.disk.change(|own| {
                own.bytes_left = Some(dice(3000));
                own.then = [Then::Heals, Then::StaysFull, Then::IsDead][dice(3) as usize];
            }),
            2 => bench
                .disk
                .change(|own| own.refuses_to_confirm = 1 + dice(3) as u32),
            3 => bench.disk.change(|own| own.hangs = true),
            4 => bench.working().iter().for_each(|path| {
                std::fs::remove_file(path).unwrap();
            }),
            5 => bench.working().iter().for_each(|path| {
                std::fs::remove_file(path).unwrap();
                std::fs::write(path, b"someone").unwrap();
            }),
            6 => {
                let _ = std::fs::remove_dir_all(bench.home.join("usual"));
            }
            24 | 25 => bench.working().iter().for_each(|path| {
                let file = std::fs::File::options().write(true).open(path).unwrap();
                let length = file.metadata().unwrap().len();
                file.set_len(dice(length + 1)).unwrap();
            }),
            26 => bench.working().iter().for_each(|path| {
                std::fs::write(path, b"someone").unwrap();
            }),
            7..=11 => sleep(Duration::from_millis(dice(25))),
            12..=14 => bench.disk.change(|own| *own = Trouble::default()),
            _ => bench.says(1 + dice(400) as usize),
        }
    }
    bench.recorder.finish();
    // Завис навсегда — это уже не про запись, а про следующий запуск.
    bench.disk.change(|own| own.hangs = false);
    let phase = bench.ends();
    bench.is_accounted_for(&phase, &format!("{note} {done:?} {phase:?}"));
}

impl Bench {
    /// Говорит столько секунд, и всё это уже на диске.
    fn says_seconds(&mut self, seconds: usize) {
        for _ in 0..2 * seconds {
            self.says(500);
            self.is_heard();
        }
    }
}

/// Рабочий файл обрезали со стороны, не убирая: личность у него прежняя, а сказанного в нём больше нет. Уцелевшее от начала остаётся, пропавшее посчитано, а остальное ложится в новый файл.
#[test]
fn what_was_cut_from_the_file_is_counted_as_lost() {
    const HEADER: u64 = HEADER_BYTES as u64;
    for keeps in [0, 3, 30, HEADER, HEADER + 4 * 700] {
        let note = format!("осталось {keeps} байт");
        let mut bench = Bench::new("cut", Duration::from_secs(60));
        bench.says_seconds(4);
        let file = bench.working().remove(0);
        let open = std::fs::File::options().write(true).open(&file).unwrap();
        open.set_len(keeps).unwrap();
        bench.says_seconds(2);
        let phase = bench.ends();
        bench.is_accounted_for(&phase, &note);
        let lost = bench.recorder.lost().by_disk.to_samples(SLOW_RATE);
        // В памяти оставалась последняя секунда подтверждённого.
        let whole = 3000 - (keeps.saturating_sub(HEADER) / 4) as i64;
        assert!((whole..=whole + 500).contains(&lost), "{note}: {lost}");
        let RecordingPhase::Finished(take) = phase else {
            panic!("{note}: {phase:?}");
        };
        assert_eq!(take.length.to_samples(SLOW_RATE), 6000, "{note}");
    }
}

/// Файл обрезали, и в тот же миг диск отказался подтверждать уцелевшее. Заголовок поправить не успели, но обещать исчезнувшее он не остаётся.
#[test]
fn a_file_cut_while_the_drive_is_silent_promises_only_what_is_left() {
    let mut bench = Bench::new("cut-silent", Duration::from_secs(60));
    bench.says_seconds(4);
    bench.disk.change(|own| own.hangs = true);
    let file = bench.working().remove(0);
    let open = std::fs::File::options().write(true).open(&file).unwrap();
    open.set_len(u64::from(HEADER_BYTES) + 4 * 700).unwrap();
    // Отказов два: первый мог достаться подтверждению, которое началось ещё до обрезки.
    bench.disk.change(|own| {
        own.refuses_to_confirm = 2;
        own.hangs = false;
    });
    bench.says_seconds(2);
    let phase = bench.ends();
    bench.is_accounted_for(&phase, "обрезали, а диск молчит");
    assert!(matches!(phase, RecordingPhase::Finished(_)), "{phase:?}");
}

/// Запись давно продолжают в другом файле, а обрезали прежний: своего имени он ждёт до конца разговора.
#[test]
fn a_finished_part_is_looked_at_before_it_is_handed_over() {
    let mut bench = Bench::new("cut-part", Duration::from_secs(60));
    bench.says_seconds(3);
    let first = bench.working().remove(0);
    bench.disk.change(|own| own.refuses_to_confirm = 1);
    bench.says_seconds(3);
    assert_eq!(bench.working().len(), 2, "продолжение лежит в новом файле");
    let open = std::fs::File::options().write(true).open(&first).unwrap();
    open.set_len(u64::from(HEADER_BYTES) + 4 * 700).unwrap();
    let phase = bench.ends();
    bench.is_accounted_for(&phase, "обрезали закрытый");
    let lost = bench.recorder.lost().by_disk.to_samples(SLOW_RATE);
    assert!((1000..=1800).contains(&lost), "{lost}");
}

/// Обрезали уже после последнего слова: сказанное в последнюю секунду ещё в памяти и ложится в новый файл.
#[test]
fn a_file_cut_at_the_very_end_is_noticed_too() {
    let mut bench = Bench::new("cut-last", Duration::from_secs(60));
    bench.says_seconds(3);
    let file = bench.working().remove(0);
    let open = std::fs::File::options().write(true).open(&file).unwrap();
    open.set_len(0).unwrap();
    let phase = bench.ends();
    bench.is_accounted_for(&phase, "обрезали в конце");
    assert_eq!(bench.recorder.lost().by_disk.to_samples(SLOW_RATE), 2000);
}

/// Файл переписали чужим, не меняя самого файла, или положили под его имя другой. Чужое остаётся как есть, и запись его не забирает, даже когда она отменена.
#[test]
fn a_file_taken_over_by_someone_else_is_left_to_them() {
    let rewrite: fn(&Path) = |file| std::fs::write(file, b"someone else's work").unwrap();
    let replace: fn(&Path) = |file| {
        let other = file.with_extension("other");
        std::fs::write(&other, b"someone else's work").unwrap();
        std::fs::rename(other, file).unwrap();
    };
    let both = [rewrite, replace];
    for (is_cancelled, take_over) in both.iter().flat_map(|own| [(false, own), (true, own)]) {
        let mut bench = Bench::new("taken-over", Duration::from_secs(60));
        bench.says_seconds(3);
        let file = bench.working().remove(0);
        take_over(&file);
        bench.says_seconds(1);
        if is_cancelled {
            bench.recorder.abandon();
            wait_for(&bench.recorder, is_over);
        } else {
            let phase = bench.ends();
            bench.is_accounted_for(&phase, "переписали");
        }
        let found = std::fs::read(&file).unwrap();
        assert_eq!(found, b"someone else's work", "отмена: {is_cancelled}");
    }
}
