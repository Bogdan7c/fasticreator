//! Последние мгновения звука, который ушёл к звуковой карте. Память занимает тот, кто ленту завёл, и заранее: поток звука не
//! выделяет ничего и никого не ждёт.
//!
//! Лента — листы, и замок у каждого свой. Пишут всегда на самом старом. Читатель держит один лист за раз, а поток звука, застав свой лист
//! занятым, просто начинает следующий: пока ленту читают, звук в неё ложится дальше.
//!
//! Ленту можно удлинить на ходу ([`grow`](SoundTape::grow)): чистые листы встают рядом с исписанными. Написанное остаётся, а поток звука
//! ничего не замечает: чистый лист для него старше любого другого.
//!
//! На листе звук без разрывов. После паузы, прыжка или заминки начинается новый, поэтому звук по разные стороны тишины не склеить:
//! читатель получает отдельные отрезки, и у каждого своё время.
use super::room::{SnapRoom, TakenRoom};
use std::{
    fmt, iter,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError,
        atomic::{AtomicU64, Ordering},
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
    first: Shelf,
    /// Место пишущего. Берёт его только поток звука.
    pen: Mutex<Pen>,
    missed: AtomicU64,
}

/// Листы, заведённые за один раз. Прибавляют их следующей полкой, а прежние с места не сходят: ни писать, ни читать это не мешает.
struct Shelf {
    sheets: Vec<Sheet>,
    more: OnceLock<Box<Shelf>>,
    room: TakenRoom,
}

struct Sheet {
    /// Которым по счёту его начали. Ноль — на нём ещё не писали. Меняет его только тот, кто держит сам лист.
    number: AtomicU64,
    content: Mutex<Content>,
}

struct Content {
    /// Чей это отрезок: у соседних листов одного отрезка звук продолжается.
    stretch: u64,
    format: TapeFormat,
    /// Место под все отсчёты занято заранее.
    samples: Vec<f32>,
    until: Option<Instant>,
}

#[derive(Default)]
struct Pen {
    /// Сколько листов уже начато. Пишут на последнем из них.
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

/// Сколько листов нужно, чтобы поместилось столько отсчётов.
const fn sheets_for(samples: usize) -> usize {
    samples.div_ceil(SHEET) + SPARE
}

const fn bytes_of(sheets: usize) -> u64 {
    (sheets * SHEET * size_of::<f32>()) as u64
}

impl Shelf {
    /// Вся память занимается здесь. `None` — места ей не нашлось.
    fn of(sheets: usize, room: &Arc<SnapRoom>) -> Option<Self> {
        let room = room.take(bytes_of(sheets))?;
        let sheet = || Sheet {
            number: AtomicU64::new(0),
            content: Mutex::new(Content {
                stretch: 0,
                format: TapeFormat::default(),
                samples: Vec::with_capacity(SHEET),
                until: None,
            }),
        };
        Some(Self {
            sheets: iter::repeat_with(sheet).take(sheets).collect(),
            more: OnceLock::new(),
            room,
        })
    }
}

impl Sheet {
    fn number(&self) -> u64 {
        self.number.load(Ordering::Relaxed)
    }
}

impl SoundTape {
    /// Лента, на которой помещается столько отсчётов вместе со всеми каналами. Вся память занимается здесь. `None` — места ей не
    /// нашлось.
    pub fn of(samples: usize, room: &Arc<SnapRoom>) -> Option<Self> {
        Some(Self {
            first: Shelf::of(sheets_for(samples), room)?,
            pen: Mutex::default(),
            missed: AtomicU64::new(0),
        })
    }

    /// Удлиняет ленту, пока на ней не поместится столько отсчётов: звук в это время пишут и читают как обычно. Память занимается здесь.
    /// `false` — места не нашлось, и лента осталась прежней.
    pub fn grow(&self, samples: usize, room: &Arc<SnapRoom>) -> bool {
        let lacking = sheets_for(samples).saturating_sub(self.sheets().count());
        if lacking == 0 {
            return true;
        }
        let Some(shelf) = Shelf::of(lacking, room) else {
            return false;
        };
        let mut shelf = Box::new(shelf);
        loop {
            let last = self.shelves().last().unwrap_or(&self.first);
            match last.more.set(shelf) {
                Ok(()) => return true,
                // Кто-то прибавил свою раньше: эта встанет за ней.
                Err(own) => shelf = own,
            }
        }
    }

    /// Сколько байтов ещё занять, чтобы на ленте поместилось столько отсчётов. `None` — ленты пока нет.
    pub fn lacking_bytes(tape: Option<&Self>, samples: usize) -> u64 {
        let known = tape.map_or(0, |tape| tape.sheets().count());
        bytes_of(sheets_for(samples).saturating_sub(known))
    }

    pub fn bytes(&self) -> u64 {
        self.shelves().map(|shelf| shelf.room.bytes()).sum()
    }

    fn shelves(&self) -> impl Iterator<Item = &Shelf> {
        iter::successors(Some(&self.first), |shelf| shelf.more.get().map(Box::as_ref))
    }

    fn sheets(&self) -> impl Iterator<Item = &Sheet> {
        self.shelves().flat_map(|shelf| &shelf.sheets)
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
            let mut sheet = self.sheet_for(&mut pen, length)?;
            let (now, later) = rest.split_at(rest.len().min(length - sheet.samples.len()));
            sheet.format = format;
            sheet.samples.extend_from_slice(now);
            sheet.until = Some(at);
            rest = later;
        }
        pen.last = Some((run, format, at));
        Some(())
    }

    /// Лист, на котором ещё есть место: прежний или самый старый. `None` — заняты и он, и следующий за ним.
    fn sheet_for<'tape>(
        &'tape self,
        pen: &mut Pen,
        length: usize,
    ) -> Option<MutexGuard<'tape, Content>> {
        let mut begun = self.sheets().filter(|sheet| sheet.number() > 0);
        let own = begun.find(|sheet| sheet.number() == pen.begun);
        let own = own.and_then(|sheet| at_once(&sheet.content));
        let has_room = |content: &MutexGuard<'_, Content>| {
            content.stretch == pen.stretch && content.samples.len() < length
        };
        if let Some(content) = own.filter(has_room) {
            return Some(content);
        }
        // Читатель держит самое большее один лист, поэтому из двух самых старых свободен хотя бы один.
        let mut busy: Option<&Sheet> = None;
        for _ in 0..2 {
            let is_busy = |sheet: &Sheet| busy.is_some_and(|busy| std::ptr::eq(busy, sheet));
            let others = self.sheets().filter(|sheet| !is_busy(sheet));
            let oldest = others.min_by_key(|sheet| sheet.number())?;
            if let Some(mut content) = at_once(&oldest.content) {
                pen.begun += 1;
                oldest.number.store(pen.begun, Ordering::Relaxed);
                content.stretch = pen.stretch;
                content.samples.clear();
                content.until = None;
                return Some(content);
            }
            busy = Some(oldest);
        }
        None
    }

    /// Всё, что ещё помнится. Лента при этом остаётся и пишется дальше. Копирует её всю, поэтому зовут не из потока окна.
    pub fn heard(&self) -> HeardSound {
        // Начинают с самого старого: если поток звука обгонит читателя, пропадёт оно, а не свежее.
        let numbered = self.sheets().map(|sheet| (sheet.number(), sheet));
        let mut sheets: Vec<_> = numbered.filter(|(number, _)| *number > 0).collect();
        sheets.sort_by_key(|(number, _)| *number);
        let mut read: Vec<(u64, u64, Stretch)> = Vec::new();
        for (_, sheet) in sheets {
            let content = sheet.content.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(until) = content.until else {
                continue;
            };
            let own = Stretch {
                format: content.format,
                samples: content.samples.clone(),
                until,
            };
            read.push((sheet.number(), content.stretch, own));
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

#[cfg(test)]
mod tests;
