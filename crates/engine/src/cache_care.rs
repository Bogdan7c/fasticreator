//! Уход за кешем: сколько места занял каждый вид расчётов, общий предел и очистка по просьбе.
//!
//! Своего потока здесь нет: на диск ходят в потоке того, кто попросил, а сколько там лежало в последний раз, помнит для остальных [`CacheFill`].
pub use crate::cache_kind::CacheKind;

use crate::cache_gate::{CacheGates, NotClosed, Writing};
use media_engine::stacks::OUTDATED_MARK;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

/// Этим пользовались только что: убирать такое ради места нельзя, его тут же посчитали бы снова.
const RECENT: Duration = Duration::from_secs(10 * 60);
/// Дольше этого занятую полку не ждут. Не настройка: занимают её на мгновение, и столько её держит только тот, кто завис на диске.
const LET_GO_WITHIN: Duration = Duration::from_secs(10);
/// Свободной держат такую долю предела.
const ROOM_SHARE: u64 = 20;
/// Длина имени готового расчёта: отпечаток того, из чего он сделан.
const NAME_LENGTH: usize = 16;

/// Сколько байт занимает каждый вид, в порядке [`CacheKind::ALL`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheUsage(pub [u64; CacheKind::ALL.len()]);

impl CacheUsage {
    pub fn whole(&self) -> u64 {
        self.0.iter().sum()
    }
}

/// Что можно держать в кеше.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Allowance {
    /// Больше этого, в байтах, кеш не занимает.
    pub limit: u64,
    /// Столько места хорошо бы держать свободным под новую работу. Ради него уходит только то, что
    /// открытому проекту не нужно.
    pub room: u64,
    /// Когда открыли проект: нужное ему с тех пор отмечено.
    pub opened: SystemTime,
    /// Сколько хранить кадры, которые больше не подходят монтажу. `None` — пока есть место.
    pub keep_outdated: Option<Duration>,
    /// Сколько хранить то, чем не пользуются. `None` — пока есть место.
    pub keep_unused: Option<Duration>,
}

impl Allowance {
    /// Сколько места в таком пределе хорошо бы держать свободным. Не настройка: доля, при которой новой работе есть куда лечь, а готовое не выбрасывают зря.
    pub const fn room_in(limit: u64) -> u64 {
        limit / ROOM_SHARE
    }
}

/// Сколько весит каждая полка сейчас. Ходит на диск, поэтому окну здесь не место: оно спрашивает [`CacheFill::usage`].
pub(crate) fn weigh_cache(home: &Path) -> CacheUsage {
    measure(home)
}

/// Сколько занято в кеше, по последнему взгляду. На диск за ответом не ходят. Копия — та же самая память.
#[derive(Clone, Default)]
pub struct CacheFill(Arc<Mutex<Option<CacheUsage>>>);

impl CacheFill {
    /// `None` — ещё не смотрели.
    pub fn usage(&self) -> Option<CacheUsage> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Не осталось ли в этом пределе места под новую работу. Пока не смотрели — осталось.
    pub fn is_full(&self, limit: u64) -> bool {
        let usage = self.usage();
        usage.is_some_and(|usage| usage.whole().saturating_add(Allowance::room_in(limit)) > limit)
    }

    fn learn(&self, usage: CacheUsage) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(usage);
    }

    /// Проверке, которой важно не то, что на диске, а что о нём известно.
    #[cfg(any(test, feature = "test-support"))]
    pub fn knows(&self, usage: CacheUsage) {
        self.learn(usage);
    }
}

/// Что вышло из уборки.
#[derive(Debug)]
pub struct Swept {
    /// Сколько байт стёрли на самом деле, даже если довести дело до конца не вышло.
    pub freed: u64,
    /// Полки, которых так и не отпустили: на них ничего не тронули.
    pub held: Vec<CacheKind>,
    /// Сколько занято теперь. Отказ — стёрлось не всё, бросили на полпути или не сосчитали.
    pub left: io::Result<CacheUsage>,
}

/// Кеш в этой папке. Копия — тот же самый кеш.
#[derive(Clone)]
pub struct CacheCare {
    home: PathBuf,
    fill: CacheFill,
    gates: CacheGates,
}

impl CacheCare {
    pub fn of(home: PathBuf) -> Self {
        Self {
            home,
            fill: CacheFill::default(),
            gates: CacheGates::default(),
        }
    }

    /// Папка такой полки.
    pub fn folder(&self, kind: CacheKind) -> PathBuf {
        self.home.join(kind.folder())
    }

    /// Что о нём известно.
    pub const fn fill(&self) -> &CacheFill {
        &self.fill
    }

    /// Кто сейчас на полках.
    pub const fn gates(&self) -> &CacheGates {
        &self.gates
    }

    /// Занимает полку: пока ответ жив, её не очищают. Подробнее — [`CacheGates::write`].
    pub fn write(&self, kind: CacheKind, should_stop: &dyn Fn() -> bool) -> Option<Writing> {
        self.gates.write(kind, should_stop)
    }

    /// Номер полки: стал другим — готового на ней уже нет. Подробнее — [`CacheGates::era`].
    pub fn era(&self, kind: CacheKind) -> u64 {
        self.gates.era(kind)
    }

    /// Прибирает кеш по правилам. Одно не стёрлось — остальное уходит всё равно, а беду отдают в конце.
    ///
    /// Полок для этого не закрывают: недавнего уборка не трогает, а то, что пишут, — всегда недавнее.
    pub fn tidy(&self, allowance: &Allowance, should_stop: &dyn Fn() -> bool) -> Swept {
        let mut freed = 0;
        let done = tidy(&self.home, allowance, should_stop, &mut freed);
        self.look_after(done, freed, should_stop)
    }

    /// Стирает всё готовое этих видов. На полку ещё пишут — ждёт, пока её отпустят, а не дождалась — оставляет как есть: остальных это не касается.
    pub fn clear(&self, kinds: &[CacheKind], should_stop: &dyn Fn() -> bool) -> Swept {
        self.clear_within(LET_GO_WITHIN, kinds, should_stop)
    }

    /// То же, но ждать полку можно вот столько.
    fn clear_within(
        &self,
        patience: Duration,
        kinds: &[CacheKind],
        should_stop: &dyn Fn() -> bool,
    ) -> Swept {
        let (mut freed, mut held) = (0, Vec::new());
        let mut done = Ok(());
        for kind in kinds {
            let closed = match self.gates.close(*kind, patience, should_stop) {
                Ok(closed) => closed,
                Err(NotClosed::Held) => {
                    held.push(*kind);
                    continue;
                }
                Err(NotClosed::Stopped) => {
                    done = Err(stopped());
                    break;
                }
            };
            let cleared = clear(&self.home.join(kind.folder()), should_stop, &mut freed);
            done = done.and(cleared);
            drop(closed);
        }
        let swept = self.look_after(done, freed, should_stop);
        Swept { held, ..swept }
    }

    /// Сколько занято теперь, узнают, чем бы уборка ни кончилась.
    fn look_after(
        &self,
        done: io::Result<()>,
        freed: u64,
        should_stop: &dyn Fn() -> bool,
    ) -> Swept {
        let left = measure_until(&self.home, should_stop).and_then(|usage| {
            self.fill.learn(usage);
            done.map(|()| usage)
        });
        Swept {
            freed,
            held: Vec::new(),
            left,
        }
    }
}

/// Дальше делать не велят.
fn stopped() -> io::Error {
    io::ErrorKind::Interrupted.into()
}

/// Один готовый расчёт: файл или папка.
struct Piece {
    path: PathBuf,
    bytes: u64,
    used: SystemTime,
    /// С какого времени не подходит монтажу. `None` — подходит, или об этом никто не сказал.
    outdated: Option<SystemTime>,
}

/// Сколько прошло с `then`. Часы могли перевести назад: тогда считаем, что нисколько.
fn age(then: SystemTime) -> Duration {
    then.elapsed().unwrap_or_default()
}

impl Piece {
    fn is_recent(&self) -> bool {
        age(self.used) < RECENT
    }

    /// Вышел ли срок по правилам хранения.
    fn has_expired(&self, allowance: &Allowance) -> bool {
        let is_over = |keep: Option<Duration>, since| keep.is_some_and(|keep| age(since) >= keep);
        let is_outdated = |since| is_over(allowance.keep_outdated, since);
        self.outdated.is_some_and(is_outdated) || is_over(allowance.keep_unused, self.used)
    }
}

/// Готовые расчёты папки. Чужого и недописанного здесь не видно, поэтому и удалить его нельзя.
fn pieces_of(folder: &Path, should_stop: &dyn Fn() -> bool) -> io::Result<Vec<Piece>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut pieces = Vec::new();
    for entry in entries {
        if should_stop() {
            return Err(stopped());
        }
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        let is_ours = name.is_some_and(|name| {
            name.len() == NAME_LENGTH && name.bytes().all(|letter| letter.is_ascii_hexdigit())
        });
        if !is_ours {
            continue;
        }
        // Пока мы смотрели, файл мог убрать сам движок.
        if let Some((bytes, used)) = weigh(&path)? {
            // Пометка появляется сама и сама же снимается: нет её — кусок годен.
            let mark = fs::metadata(path.join(OUTDATED_MARK));
            let outdated = mark.and_then(|mark| mark.modified()).ok();
            pieces.push(Piece {
                path,
                bytes,
                used,
                outdated,
            });
        }
    }
    Ok(pieces)
}

/// Размер и последнее использование. У папки последним считается самый свежий её файл.
fn weigh(path: &Path) -> io::Result<Option<(u64, SystemTime)>> {
    let about = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        about => about?,
    };
    let used = about.modified()?;
    if !about.is_dir() {
        return Ok(Some((about.len(), used)));
    }
    let (mut bytes, mut latest) = (0, used);
    for entry in fs::read_dir(path)? {
        if let Some((size, used)) = weigh(&entry?.path())? {
            bytes += size;
            latest = latest.max(used);
        }
    }
    Ok(Some((bytes, latest)))
}

fn measure(home: &Path) -> CacheUsage {
    // Не бросают — значит, и отказать нечему: папку, которая не читается, считают пустой.
    measure_until(home, &|| false).unwrap_or_default()
}

fn measure_until(home: &Path, should_stop: &dyn Fn() -> bool) -> io::Result<CacheUsage> {
    let mut usage = CacheUsage::default();
    for (kind, bytes) in CacheKind::ALL.into_iter().zip(&mut usage.0) {
        match pieces_of(&home.join(kind.folder()), should_stop) {
            Ok(pieces) => *bytes = pieces.iter().map(|piece| piece.bytes).sum(),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(error) => eprintln!("Папка кеша {} не читается: {error}", kind.folder()),
        }
    }
    Ok(usage)
}

/// Убирает всё, чему вышел срок, а потом самое ненужное, пока остальное не уместится в предел.
fn tidy(
    home: &Path,
    allowance: &Allowance,
    should_stop: &dyn Fn() -> bool,
    freed: &mut u64,
) -> io::Result<()> {
    let mut done = Ok(());
    let mut pieces = Vec::new();
    for kind in CacheKind::ALL {
        match pieces_of(&home.join(kind.folder()), should_stop) {
            Ok(own) => pieces.extend(own),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            // Одна папка не читается — остальные прибирают всё равно.
            Err(error) => done = done.and(Err(error)),
        }
    }
    // Сначала то, что уже не подходит монтажу, потом давно забытое.
    pieces.sort_by_key(|piece| (piece.outdated.is_none(), piece.used));
    let mut whole: u64 = pieces.iter().map(|piece| piece.bytes).sum();
    for piece in pieces {
        if should_stop() {
            return Err(stopped());
        }
        let is_foreign = piece.used < allowance.opened && !piece.is_recent();
        let is_spare = piece.outdated.is_some() || is_foreign;
        let is_crowded = whole > allowance.limit && !piece.is_recent()
            || whole.saturating_add(allowance.room) > allowance.limit && is_spare;
        if is_crowded || piece.has_expired(allowance) {
            // Пока шли до него, он мог снова понадобиться: тогда и время у него уже другое.
            if weigh(&piece.path)?.is_some_and(|(_, used)| used != piece.used) {
                continue;
            }
            match remove(&piece.path) {
                Ok(()) => {
                    whole -= piece.bytes;
                    *freed += piece.bytes;
                }
                Err(error) => done = done.and(Err(error)),
            }
        }
    }
    done
}

fn clear(folder: &Path, should_stop: &dyn Fn() -> bool, freed: &mut u64) -> io::Result<()> {
    let mut done = Ok(());
    for piece in pieces_of(folder, should_stop)? {
        if should_stop() {
            return Err(stopped());
        }
        match remove(&piece.path) {
            Ok(()) => *freed += piece.bytes,
            Err(error) => done = done.and(Err(error)),
        }
    }
    done
}

fn remove(path: &Path) -> io::Result<()> {
    let outcome = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match outcome {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        outcome => outcome,
    }
}

#[cfg(test)]
#[path = "cache_care_tests.rs"]
mod tests;
