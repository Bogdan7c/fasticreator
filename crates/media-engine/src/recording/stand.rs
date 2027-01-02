//! Запись под присмотром проверки: пишет настоящий движок, а чего не бывает по заказу — звук и беды диска — подставное.
#![expect(clippy::unwrap_used, reason = "это часть тестов")]
use super::{
    Cutoff, LostSound, Recorder, RecordingRules, TakeFolders,
    draft::{Disk, DiskFile, RealDisk},
    feed::Feed,
    intake::FeedMaker,
    wav::{HEADER_BYTES, is_marked},
};
use crate::{
    error::{EngineError, Result},
    playback::Wake,
};
use free_place::FileIdentity;
use std::{
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Что с диском после отказа.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Then {
    /// Снова здоров: отказ был один.
    #[default]
    Heals,
    /// Места нет. Написанное раньше менять можно.
    StaysFull,
    /// Не принимает больше ничего.
    IsDead,
}

/// Беда одного обращения к диску.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mishap {
    Refuses,
    /// Не отвечает, пока беду не снимут. Остальные обращения отвечают.
    Hangs,
    /// Читает не то, что в файле.
    Lies,
}

/// Можно ли верить ответу.
#[derive(Clone, Copy, PartialEq)]
enum Told {
    Truth,
    Lie,
}

/// Чего ждать от диска.
#[derive(Default)]
pub struct Trouble {
    /// Сколько раз к нему уже обращались.
    pub calls: usize,
    /// Беда обращения с этим номером.
    pub at_call: Option<(usize, Mishap)>,
    /// Начиная с этого обращения не отвечает ничего: программы не стало.
    pub dies_at: Option<usize>,
    /// Столько байт ещё примет, а на следующем откажет.
    pub bytes_left: Option<u64>,
    pub then: Then,
    /// Столько раз откажется подтвердить.
    pub refuses_to_confirm: u32,
    /// Молчит, пока не отпустят.
    pub hangs: bool,
    /// Молчит не весь диск, а только то, что лежит здесь.
    pub hangs_in: Option<PathBuf>,
    /// О скольком его просили, пока он молчал.
    pub asked_in_silence: usize,
    /// Сколько файлов на нём завели.
    pub created: u32,
}

#[derive(Clone, Default)]
pub struct BadDisk(Arc<(Mutex<Trouble>, std::sync::Condvar)>);

impl BadDisk {
    pub fn trouble(&self) -> MutexGuard<'_, Trouble> {
        self.0.0.lock().unwrap()
    }

    pub fn change(&self, change: impl FnOnce(&mut Trouble)) {
        change(&mut self.trouble());
        self.0.1.notify_all();
    }

    /// Столько раз откажется подтвердить написанное.
    pub fn refuse_to_confirm(&self, times: u32) {
        self.change(|own| own.refuses_to_confirm = times);
    }

    fn answer(&self, path: &Path) -> io::Result<Told> {
        let is_hung = |own: &mut Trouble| {
            let is_here = own.hangs_in.as_deref();
            own.hangs && is_here.is_none_or(|folder| path.starts_with(folder))
        };
        let mut trouble = self.trouble();
        let number = trouble.calls;
        trouble.calls += 1;
        trouble.hangs |= trouble.dies_at.is_some_and(|last| number >= last);
        trouble.asked_in_silence += usize::from(is_hung(&mut trouble));
        let mishap = trouble.at_call.filter(|(at, _)| *at == number);
        let trouble = self.0.1.wait_while(trouble, is_hung).unwrap();
        match mishap.map(|(_, mishap)| mishap) {
            None => Ok(Told::Truth),
            Some(Mishap::Lies) => Ok(Told::Lie),
            Some(Mishap::Refuses) => Err(io::Error::other("the disk refuses")),
            Some(Mishap::Hangs) => {
                let waits = |own: &mut Trouble| own.at_call.is_some();
                drop(self.0.1.wait_while(trouble, waits).unwrap());
                Ok(Told::Truth)
            }
        }
    }
}

struct BadFile {
    disk: BadDisk,
    path: PathBuf,
    file: Box<dyn DiskFile>,
}

impl BadFile {
    /// Сколько из этих байт диск примет.
    fn accepts(&self, bytes: usize) -> usize {
        let mut trouble = self.disk.trouble();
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
        let is_full = self.disk.trouble().then == Then::StaysFull;
        if is_full { bytes } else { self.accepts(bytes) }
    }
}

impl Disk for BadDisk {
    fn latest_number(&self, folder: &Path) -> io::Result<u32> {
        self.answer(folder)?;
        RealDisk.latest_number(folder)
    }

    fn give_name(&self, working: &Path) -> io::Result<PathBuf> {
        self.answer(working)?;
        RealDisk.give_name(working)
    }

    fn identity_at(&self, path: &Path) -> io::Result<Option<FileIdentity>> {
        self.answer(path)?;
        RealDisk.identity_at(path)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.answer(path)?;
        RealDisk.remove(path)
    }

    fn has_sound(&self, path: &Path) -> io::Result<bool> {
        self.answer(path)?;
        RealDisk.has_sound(path)
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn DiskFile>> {
        self.answer(path)?;
        self.trouble().created += 1;
        Ok(Box::new(BadFile {
            disk: self.clone(),
            path: path.to_owned(),
            file: RealDisk.create(path)?,
        }))
    }
}

fn full() -> io::Error {
    io::ErrorKind::StorageFull.into()
}

impl DiskFile for BadFile {
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.disk.answer(&self.path)?;
        let accepted = self.accepts(bytes.len());
        self.file.append(&bytes[..accepted])?;
        if accepted == bytes.len() {
            Ok(())
        } else {
            Err(full())
        }
    }

    fn rewrite(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.disk.answer(&self.path)?;
        let accepted = self.accepts_rewrite(bytes.len());
        self.file.rewrite(at, &bytes[..accepted])?;
        if accepted == bytes.len() {
            Ok(())
        } else {
            Err(full())
        }
    }

    fn read(&mut self, at: u64, into: &mut [u8]) -> io::Result<()> {
        let told = self.disk.answer(&self.path)?;
        self.file.read(at, into)?;
        if told == Told::Lie {
            into.fill(0);
        }
        Ok(())
    }

    fn confirm(&mut self) -> io::Result<()> {
        self.disk.answer(&self.path)?;
        let mut trouble = self.disk.trouble();
        if trouble.refuses_to_confirm > 0 {
            trouble.refuses_to_confirm -= 1;
            return Err(io::Error::other("the drive does not answer"));
        }
        drop(trouble);
        self.file.confirm()
    }

    fn length(&mut self) -> io::Result<u64> {
        let told = self.disk.answer(&self.path)?;
        let length = self.file.length()?;
        Ok(if told == Told::Lie { 0 } else { length })
    }

    fn clear(&mut self) -> io::Result<()> {
        self.disk.answer(&self.path)?;
        self.file.clear()
    }

    fn identity(&self) -> Option<FileIdentity> {
        self.file.identity()
    }
}

/// Отсчётов в секунде: счёт тот же, что и у настоящей карты, а файлы маленькие.
pub const RATE: u32 = 1000;

#[derive(Default)]
struct Microphone {
    /// Открытый источник и миг его первого отсчёта.
    feed: Option<(Feed, Instant)>,
    /// Сколько отсчётов отдали с тех пор, как он открыт.
    given: usize,
    /// Сколько отсчётов отдано за всё время, во всех записях. Номер отсчёта — это его звук, поэтому каждый узнают в любом файле.
    said: usize,
    /// Система не открывает устройство и не отказывает.
    is_silent: bool,
    /// Устройство она открыла, а на просьбе слушать повисла.
    hangs_half_open: bool,
}

/// Микрофон и диск, которыми правит проверка. Копия — те же самые.
#[derive(Clone, Default)]
pub struct StandMicrophone {
    microphone: Arc<(Mutex<Microphone>, Condvar)>,
    pub disk: BadDisk,
    /// Терпение из настроек проверкам ни к чему: молчащий диск здесь ждут столько.
    patience: Option<Duration>,
}

/// Открытый источник: закрывают его вместе с этим.
struct Held(StandMicrophone);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.microphone().feed = None;
    }
}

impl StandMicrophone {
    fn microphone(&self) -> MutexGuard<'_, Microphone> {
        self.microphone.0.lock().unwrap()
    }

    /// Молчащий диск ждут не дольше этого.
    pub fn hurried(patience: Duration) -> Self {
        Self {
            patience: Some(patience),
            ..Self::default()
        }
    }

    pub fn start(
        &self,
        folders: TakeFolders,
        mut rules: RecordingRules,
        cutoff: Cutoff,
        wake: Wake,
    ) -> Recorder {
        if let Some(patience) = self.patience {
            rules.disk_answers_within = patience;
            rules.confirm_every = patience / 4;
        }
        let own = self.clone();
        let place = (folders, Arc::new(self.disk.clone()) as Arc<dyn Disk>);
        Recorder::start_with(place, rules, (cutoff, wake), move |maker| own.opens(&maker))
    }

    fn opens(self, maker: &FeedMaker) -> Result<(Held, u32)> {
        maker.may_open()?;
        let silent = self
            .microphone
            .1
            .wait_while(self.microphone(), |own| own.is_silent);
        drop(silent.unwrap());
        // Так и спрашивает настоящий: уже открытый, но ещё не пущенный.
        maker.may_listen()?;
        let hung = self
            .microphone
            .1
            .wait_while(self.microphone(), |own| own.hangs_half_open);
        let mut microphone = hung.unwrap();
        if microphone.feed.is_some() {
            return Err(EngineError::Microphone("устройство одно".to_owned()));
        }
        microphone.feed = Some((maker.feed(RATE, 1), Instant::now()));
        microphone.given = 0;
        drop(microphone);
        Ok((Held(self), RATE))
    }

    /// Устройство перестаёт отвечать или отвечает снова.
    pub fn falls_silent(&self, is_silent: bool) {
        self.microphone().is_silent = is_silent;
        self.microphone.1.notify_all();
    }

    /// Система виснет, уже открыв устройство, или отвечает снова.
    pub fn hangs_half_open(&self, hangs: bool) {
        self.microphone().hangs_half_open = hangs;
        self.microphone.1.notify_all();
    }

    pub fn is_open(&self) -> bool {
        self.microphone().feed.is_some()
    }

    /// Говорят столько отсчётов подряд. Ответ — номера услышанных и сколько отсчётов от открытия прозвучало до них. `None` — микрофон закрыт, и слушать некому. Закрыть его могут и посреди
    /// речи: тогда услышано меньше.
    pub fn says(&self, samples: usize) -> Option<(Range<usize>, usize)> {
        /// Кусок, за которым поток микрофона успевает.
        const PIECE: usize = RATE as usize / 2;
        let (from, before) = {
            let microphone = self.microphone();
            microphone.feed.as_ref()?;
            (microphone.said, microphone.given)
        };
        let mut heard = 0;
        while heard < samples {
            let piece = PIECE.min(samples - heard);
            match self.says_piece(piece) {
                Some(true) => heard += piece,
                Some(false) => std::thread::sleep(Duration::from_millis(1)),
                None => break,
            }
        }
        Some((from..from + heard, before))
    }

    /// `Some(false)` — прошлое ещё не забрали, `None` — микрофон закрыт.
    fn says_piece(&self, samples: usize) -> Option<bool> {
        let mut microphone = self.microphone();
        let (from, before) = (microphone.said, microphone.given);
        let (feed, opened) = microphone.feed.as_mut()?;
        if feed.room() < samples {
            return Some(false);
        }
        let value = |number: usize| (number + 1) as f32 / (1 << 23) as f32;
        let sound: Vec<f32> = (from..from + samples).map(value).collect();
        let passed = Duration::from_secs_f64(before as f64 / f64::from(RATE));
        feed.accept(&sound, *opened + passed);
        microphone.said += samples;
        microphone.given += samples;
        Some(true)
    }
}

/// Номера отсчётов, которые есть в этом файле, готовый он или ещё под рабочим именем. Чужой файл не говорит ничего.
pub fn samples_in(path: &Path) -> Vec<usize> {
    let bytes = std::fs::read(path).unwrap();
    if !is_marked(&bytes) {
        return Vec::new();
    }
    let sound = bytes.get(HEADER_BYTES as usize..).unwrap_or_default();
    let (sound, _) = sound.as_chunks::<4>();
    let number = |one: &[u8; 4]| (f32::from_le_bytes(*one) * (1 << 23) as f32) as usize;
    sound
        .iter()
        .map(number)
        .filter_map(|number| number.checked_sub(1))
        .collect()
}

/// Сколько отсчётов названо пропавшими.
pub fn samples_lost(lost: LostSound) -> i64 {
    lost.by_disk.to_samples(RATE) + lost.by_card.to_samples(RATE)
}
