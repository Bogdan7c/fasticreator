//! Последние мгновения звука, который ушёл к звуковой карте. Память занимает тот, кто ленту завёл, и заранее: поток звука не
//! выделяет ничего и никого не ждёт.
//!
//! Лента — кольцо листов, и замок у каждого свой. Читатель держит один лист за раз, а поток звука, застав свой лист занятым, просто
//! начинает следующий: пока ленту читают, звук в неё ложится дальше.
//!
//! На листе звук без разрывов. После паузы, прыжка или заминки начинается новый, поэтому звук по разные стороны тишины не склеить:
//! читатель получает отдельные отрезки, и у каждого своё время.
use super::room::{SnapRoom, TakenRoom};
use std::{
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// Отсчётов на листе. Не настройка: лист короче пары кусков звука только гонял бы замки, а длиннее — терял бы больше на паузах.
const SHEET: usize = 4096;
/// Листов сверх нужной длины: на одном пишут, а другой наполовину пуст после паузы.
const SPARE: usize = 2;
/// Если кусок пришёл позже прежнего на столько, карта успела замолчать: её буфер короче. Не настройка по той же причине.
const SILENCE: Duration = Duration::from_millis(400);

/// Чем звучала карта.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TapeFormat {
    pub sample_rate: u32,
    pub channels: u32,
}

/// Звук без единого разрыва.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    pub format: TapeFormat,
    /// Отсчёты подряд, каналы вперемежку.
    pub samples: Vec<f32>,
    /// Когда свели последний из них. Слышно его позже — на столько, сколько было в буфере карты.
    pub until: Instant,
}

/// Снятый звук.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeardSound {
    /// По порядку времени. Между соседними карта молчала или играла другое место.
    pub stretches: Vec<Stretch>,
    /// Кусков, которые в ленту не попали.
    pub missed: u64,
}

pub struct SoundTape {
    sheets: Vec<Mutex<Sheet>>,
    /// Место пишущего. Берёт его только поток звука.
    pen: Mutex<Pen>,
    /// На каком листе пишут: читателю, чтобы начать с самого старого.
    newest: AtomicUsize,
    missed: AtomicU64,
    room: TakenRoom,
}

struct Sheet {
    /// Которым по счёту его начали. Ноль — на нём ещё не писали.
    number: u64,
    /// Чей это отрезок: у соседних листов одного отрезка звук продолжается.
    stretch: u64,
    format: TapeFormat,
    /// Место под все отсчёты занято заранее.
    samples: Vec<f32>,
    until: Option<Instant>,
}

#[derive(Default)]
struct Pen {
    /// На каком листе пишут.
    place: usize,
    /// Сколько листов уже начато.
    begun: u64,
    stretch: u64,
    /// Чем кончился последний кусок: какой пуск, какая карта и когда. `None` — следующий ничего не продолжает.
    last: Option<(u64, TapeFormat, Instant)>,
}

/// Лента — вещь, а не значение: два одинаковых заказа на снимки ведут в одну и ту же.
impl PartialEq for SoundTape {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl fmt::Debug for SoundTape {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SoundTape")
    }
}

/// Замок, которого не ждут. `None` — занят.
fn at_once<T>(guarded: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match guarded.try_lock() {
        Ok(own) => Some(own),
        // Под этими замками только перекладывают: упавший поток оставил целое.
        Err(TryLockError::Poisoned(own)) => Some(own.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

impl SoundTape {
    /// Лента, на которой помещается столько отсчётов вместе со всеми каналами. Вся память занимается здесь. `None` — места ей не
    /// нашлось.
    pub fn of(samples: usize, room: &Arc<SnapRoom>) -> Option<Self> {
        let sheets = samples.div_ceil(SHEET) + SPARE;
        let room = room.take((sheets * SHEET * size_of::<f32>()) as u64)?;
        let sheet = || {
            Mutex::new(Sheet {
                number: 0,
                stretch: 0,
                format: TapeFormat::default(),
                samples: Vec::with_capacity(SHEET),
                until: None,
            })
        };
        Some(Self {
            sheets: std::iter::repeat_with(sheet).take(sheets).collect(),
            pen: Mutex::default(),
            newest: AtomicUsize::new(0),
            missed: AtomicU64::new(0),
            room,
        })
    }

    pub const fn bytes(&self) -> u64 {
        self.room.bytes()
    }

    /// Кладёт сведённый кусок пуска `run`. Зовёт поток звука: занятого листа он не ждёт.
    pub fn hear(&self, block: &[f32], run: u64, format: TapeFormat, at: Instant) {
        if self.write(block, run, format, at).is_none() {
            self.missed.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn write(&self, block: &[f32], run: u64, format: TapeFormat, at: Instant) -> Option<()> {
        let mut pen = at_once(&self.pen)?;
        let goes_on = pen.last.take().is_some_and(|(own, sounded, until)| {
            (own, sounded) == (run, format) && at.saturating_duration_since(until) < SILENCE
        });
        if !goes_on {
            pen.stretch += 1;
        }
        // Кадр звука не разрывают между листами: иначе каналы поменялись бы местами.
        let length = SHEET - SHEET % (format.channels.max(1) as usize);
        let mut rest = block;
        while !rest.is_empty() {
            let mut sheet = pen.sheet(&self.sheets, length)?;
            let (now, later) = rest.split_at(rest.len().min(length - sheet.samples.len()));
            sheet.format = format;
            sheet.samples.extend_from_slice(now);
            sheet.until = Some(at);
            rest = later;
        }
        self.newest.store(pen.place, Ordering::Relaxed);
        pen.last = Some((run, format, at));
        Some(())
    }

    /// Всё, что ещё помнится. Лента при этом остаётся и пишется дальше. Копирует её всю, поэтому зовут не из потока окна.
    pub fn heard(&self) -> HeardSound {
        let mut read: Vec<(u64, u64, Stretch)> = Vec::new();
        // Начинают с самого старого: если поток звука обгонит читателя, пропадёт оно, а не свежее.
        let oldest = self.newest.load(Ordering::Relaxed) + 1;
        for place in 0..self.sheets.len() {
            let sheet = &self.sheets[(oldest + place) % self.sheets.len()];
            let sheet = sheet.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(until) = sheet.until.filter(|_| sheet.number > 0) else {
                continue;
            };
            let own = Stretch {
                format: sheet.format,
                samples: sheet.samples.clone(),
                until,
            };
            read.push((sheet.number, sheet.stretch, own));
        }
        read.sort_by_key(|(number, ..)| *number);
        let mut stretches: Vec<(u64, u64, Stretch)> = Vec::new();
        for (number, stretch, own) in read {
            match stretches.last_mut() {
                Some((last, same, joined)) if (*last + 1, *same) == (number, stretch) => {
                    *last = number;
                    joined.samples.extend(own.samples);
                    joined.until = own.until;
                }
                _ => stretches.push((number, stretch, own)),
            }
        }
        HeardSound {
            stretches: stretches.into_iter().map(|(.., own)| own).collect(),
            missed: self.missed.load(Ordering::Relaxed),
        }
    }
}

impl Pen {
    /// Лист, на котором ещё есть место: прежний или следующий. `None` — заняты оба.
    fn sheet<'a>(
        &mut self,
        sheets: &'a [Mutex<Sheet>],
        length: usize,
    ) -> Option<MutexGuard<'a, Sheet>> {
        let own = at_once(&sheets[self.place]);
        let has_room = |sheet: &MutexGuard<'_, Sheet>| {
            let is_own = (sheet.number, sheet.stretch) == (self.begun, self.stretch);
            is_own && sheet.number > 0 && sheet.samples.len() < length
        };
        if let Some(sheet) = own.filter(has_room) {
            return Some(sheet);
        }
        // Читатель держит самое большее один лист, поэтому из двух следующих свободен хотя бы один.
        for step in 1..=2 {
            let place = (self.place + step) % sheets.len();
            if let Some(mut sheet) = at_once(&sheets[place]) {
                self.place = place;
                self.begun += 1;
                sheet.number = self.begun;
                sheet.stretch = self.stretch;
                sheet.samples.clear();
                sheet.until = None;
                return Some(sheet);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
