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
use free_place::{
    FileIdentity,
    test_support::every_call::{Calls, Told},
};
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

/// Чего ждать от диска.
#[derive(Default)]
pub struct Trouble {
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

impl Trouble {
    /// Не пишет ли диск прямо сейчас, хотя бы где-то.
    pub fn is_bad(&self) -> bool {
        self.hangs || self.bytes_left.is_some()
    }
}

/// Копия — тот же самый диск.
#[derive(Clone, Default)]
pub struct BadDisk {
    trouble: Arc<(Mutex<Trouble>, Condvar)>,
    /// Беда одного обращения, какое бы оно ни было.
    pub calls: Calls,
}

impl BadDisk {
    /// Беда у одного из обращений.
    pub fn with(calls: Calls) -> Self {
        Self {
            calls,
            ..Self::default()
        }
    }

    pub fn trouble(&self) -> MutexGuard<'_, Trouble> {
        self.trouble.0.lock().unwrap()
    }

    pub fn change(&self, change: impl FnOnce(&mut Trouble)) {
        change(&mut self.trouble());
        self.trouble.1.notify_all();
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
        let told = self.calls.answer()?;
        let mut trouble = self.trouble();
        trouble.asked_in_silence += usize::from(is_hung(&mut trouble));
        drop(self.trouble.1.wait_while(trouble, is_hung).unwrap());
        Ok(told)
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

    fn give_name(
        &self,
        working: &Path,
        own: FileIdentity,
        project: Option<&Path>,
    ) -> io::Result<PathBuf> {
        self.answer(working)?;
        RealDisk.give_name(working, own, project)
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
        // Отказал — значит, о файле не говорит.
        self.disk.answer(&self.path).ok()?;
        self.file.identity()
    }
}

/// Отсчётов в секунде: счёт тот же, что и у настоящей карты, а файлы маленькие.
pub const RATE: u32 = 1000;

/// Где система не отвечает об устройстве.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sulk {
    /// Отвечает сразу.
    #[default]
    Nowhere,
    /// Не открывает и не отказывает. Слышно ли его при этом, решает драйвер: иные слушают с первого мига, ещё не ответив.
    Opening { is_heard: bool },
    /// Открыла, а на просьбе слушать повисла.
    Starting,
    /// Не закрывает, и устройство всё слушает.
    Closing,
}

/// Открытый источник.
struct Open {
    feed: Feed,
    /// Миг его первого отсчёта.
    since: Instant,
    /// Которое это открытие: опоздавшее не уносит с собой чужого.
    turn: usize,
}

#[derive(Default)]
struct Microphone {
    feed: Option<Open>,
    /// Сколько отсчётов отдали с тех пор, как он открыт.
    given: usize,
    /// Сколько отсчётов отдано за всё время, во всех записях. Номер отсчёта — это его звук, поэтому каждый узнают в любом файле.
    said: usize,
    sulks: Sulk,
    /// О скольких первых открытиях система так и не ответила, хотя на новые отвечает, и чем она их держит.
    stuck: Option<(usize, Sulk)>,
    /// Сколько раз устройство просили открыть.
    turns: usize,
    /// Сколько открытий ещё не кончились: устройство просили, и система его ещё не отпустила. Слушает ли оно, знает она одна.
    held: usize,
}

/// Микрофон и диск, которыми правит проверка. Копия — те же самые.
#[derive(Clone, Default)]
pub struct StandMicrophone {
    microphone: Arc<(Mutex<Microphone>, Condvar)>,
    pub disk: BadDisk,
    /// Кому запись говорит о переменах. Никто не слушает — новости никому не нужны.
    bell: Arc<Mutex<Option<Wake>>>,
    /// Терпение из настроек проверкам ни к чему: молчащий диск здесь ждут столько.
    patience: Option<Duration>,
    /// То же о молчащем устройстве.
    device_patience: Option<Duration>,
}

/// Устройство, которое просили открыть: отпускают его вместе с этим.
struct Held {
    stand: StandMicrophone,
    turn: usize,
}

impl Microphone {
    /// Чем держат вот это открытие.
    fn sulk_of(&self, turn: usize) -> Sulk {
        let stuck = self.stuck.filter(|(last, _)| turn <= *last);
        stuck.map_or(self.sulks, |(_, how)| how)
    }
}

impl Held {
    fn begin(stand: &StandMicrophone) -> Self {
        let mut microphone = stand.microphone();
        microphone.turns += 1;
        microphone.held += 1;
        Self {
            stand: stand.clone(),
            turn: microphone.turns,
        }
    }

    /// Ждёт, пока система перестанет молчать вот так.
    fn waits_while(&self, is_so: impl Fn(Sulk) -> bool) -> MutexGuard<'_, Microphone> {
        let (microphone, changed) = &*self.stand.microphone;
        let silent = microphone.lock().unwrap();
        let silent = changed.wait_while(silent, |own| is_so(own.sulk_of(self.turn)));
        silent.unwrap()
    }

    /// С этого мига устройство слышит.
    fn hears(&self, feed: Feed) -> Result<()> {
        let mut microphone = self.stand.microphone();
        if microphone.feed.is_some() {
            return Err(EngineError::Microphone("устройство одно".to_owned()));
        }
        microphone.given = 0;
        microphone.feed = Some(Open {
            feed,
            since: Instant::now(),
            turn: self.turn,
        });
        Ok(())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut microphone = self.waits_while(|sulk| sulk == Sulk::Closing);
        microphone.held -= 1;
        let own = microphone.feed.take_if(|own| own.turn == self.turn);
        drop(microphone);
        drop(own);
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

    /// Молчащее устройство ждут не дольше этого.
    pub fn waits_for_the_device(&mut self, within: Duration) {
        self.device_patience = Some(within);
    }

    /// Дальше о переменах говорят сюда.
    pub fn calls(&self, bell: Wake) {
        *self.bell.lock().unwrap() = Some(bell);
    }

    pub fn start(
        &self,
        folders: TakeFolders,
        mut rules: RecordingRules,
        cutoff: Cutoff,
    ) -> Recorder {
        if let Some(patience) = self.patience {
            rules.disk_answers_within = patience;
            rules.confirm_every = patience / 4;
        }
        if let Some(patience) = self.device_patience {
            rules.device_answers_within = patience;
        }
        let own = self.clone();
        let bell = self.bell.lock().unwrap().clone();
        let wake = bell.unwrap_or_else(|| Arc::new(|| {}));
        let place = (folders, Arc::new(self.disk.clone()) as Arc<dyn Disk>);
        Recorder::start_with(place, rules, (cutoff, wake), move |maker| own.opens(&maker))
    }

    /// Порядок вопросов и звука тот же, что у настоящего: [`super::microphone`].
    fn opens(self, maker: &FeedMaker) -> Result<(Held, u32)> {
        maker.may_open()?;
        let held = Held::begin(&self);
        let mut feed = Some(maker.feed(RATE, 1));
        let sulks = self.microphone().sulks;
        if sulks == (Sulk::Opening { is_heard: true }) {
            feed.take().map_or(Ok(()), |feed| held.hears(feed))?;
        }
        drop(held.waits_while(|sulk| matches!(sulk, Sulk::Opening { .. })));
        // Так и спрашивает настоящий: уже открытый, но ещё не пущенный.
        maker.may_listen()?;
        drop(held.waits_while(|sulk| sulk == Sulk::Starting));
        feed.map_or(Ok(()), |feed| held.hears(feed))?;
        Ok((held, RATE))
    }

    /// Дальше система молчит вот так. Прежнее молчание кончается.
    pub fn sulks(&self, how: Sulk) {
        let mut microphone = self.microphone();
        (microphone.sulks, microphone.stuck) = (how, None);
        drop(microphone);
        self.microphone.1.notify_all();
    }

    /// О прежних открытиях система так и молчит, а на новые отвечает.
    pub fn answers_only_anew(&self) {
        let mut microphone = self.microphone();
        microphone.stuck = Some((microphone.turns, microphone.sulks));
        microphone.sulks = Sulk::Nowhere;
    }

    /// Просили ли устройство, которого система ещё не отпустила. Слышит ли оно, знает она одна, и сказать «закрыто» о нём нельзя.
    pub fn is_held(&self) -> bool {
        self.microphone().held > 0
    }

    pub fn is_open(&self) -> bool {
        self.microphone().feed.is_some()
    }

    /// Слушают ли открытое устройство: закрыть его не велели.
    fn is_listened_to(&self) -> bool {
        let microphone = self.microphone();
        let feed = microphone.feed.as_ref();
        feed.is_some_and(|own| !own.feed.is_heard_out())
    }

    /// Говорят столько отсчётов подряд. Ответ — номера услышанных и сколько отсчётов от открытия прозвучало до них. `None` — микрофон закрыт, и слушать некому. Закрыть его могут и посреди
    /// речи: тогда услышано меньше.
    pub fn says(&self, samples: usize) -> Option<(Range<usize>, usize)> {
        /// Кусок, за которым поток микрофона успевает.
        const PIECE: usize = RATE as usize / 2;
        /// Не забирают и столько — карта ждать не станет, и не поместившееся пропадёт.
        const IS_TAKEN_WITHIN: Duration = Duration::from_millis(300);
        if !self.is_listened_to() {
            return None;
        }
        let (from, before) = {
            let microphone = self.microphone();
            (microphone.said, microphone.given)
        };
        let mut heard = 0;
        let mut waits_until = Instant::now() + IS_TAKEN_WITHIN;
        while heard < samples && self.is_listened_to() {
            let piece = PIECE.min(samples - heard);
            match self.says_piece(piece, Instant::now() >= waits_until) {
                Some(true) => {
                    heard += piece;
                    waits_until = Instant::now() + IS_TAKEN_WITHIN;
                }
                Some(false) => std::thread::sleep(Duration::from_millis(1)),
                None => break,
            }
        }
        Some((from..from + heard, before))
    }

    /// `Some(false)` — прошлое ещё не забрали, `None` — микрофон закрыт.
    fn says_piece(&self, samples: usize, is_impatient: bool) -> Option<bool> {
        let mut microphone = self.microphone();
        let (from, before) = (microphone.said, microphone.given);
        let Open { feed, since, .. } = microphone.feed.as_mut()?;
        if feed.room() < samples && !is_impatient {
            return Some(false);
        }
        let value = |number: usize| (number + 1) as f32 / (1 << 23) as f32;
        let sound: Vec<f32> = (from..from + samples).map(value).collect();
        let passed = Duration::from_secs_f64(before as f64 / f64::from(RATE));
        feed.accept(&sound, *since + passed);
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
