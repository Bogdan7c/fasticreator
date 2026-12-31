//! Снимки кадра изнутри: что лежало в названных точках сборки — после декодера, после правок клипа, в маске, в расчёте
//! физики — и сам готовый кадр. Нужны, чтобы разобраться, почему кадр вышел таким.
//!
//! Снимает кадр тот же рисовальщик, который его собирает: уменьшенная копия ложится в буфер видеокарты одним вычислением, в
//! той же записи. Пока никто не просил ([`SnapOrder`]), рисовальщик не выделяет ни байта и не добавляет ни одного прохода.
//! В память процессора снимок уходит потом, отдельно и фоновой полосой ([`FrameSnaps::read`]): показ кадра его не ждёт.
mod room;
mod sound_tape;

pub use room::{SnapRoom, TakenRoom};
pub use sound_tape::{HeardSound, SoundTape, Stretch, TapeFormat};

use crate::{error::Result, time::MediaTime, timeline::PixelSize};
use gpu::{Buffer, Gpu, Purpose, Slice, Submission};
use std::{collections::BTreeSet, fmt, num::NonZeroU32, sync::Arc, time::Duration};
use trace::FrameTrace;

/// Дольше исправная видеокарта снимок не отдаёт. Не настройка: это сторож от повисшего драйвера, а не темп.
const PATIENCE: Duration = Duration::from_secs(20);

/// Место сборки кадра, в котором снимают.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SnapPoint {
    /// Кадр файла сразу после декодера: свет, до правок клипа.
    Source,
    /// Картинка клипа после его эффектов и цвета, до укладки на холст.
    Clip,
    /// Маска клипа.
    Mask,
    /// Числа расчёта, из которых рисуют воду, песок, дым и огонь.
    Matter,
    /// Готовый кадр, каким его отдали окну.
    Frame,
}

/// Что снимать. Пределы называет вызывающий: своих умолчаний у движка нет.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapOrder {
    pub points: BTreeSet<SnapPoint>,
    /// Только этот клип. `None` — каждый клип кадра.
    pub clip: Option<u64>,
    /// Картинка с длинной стороной больше этой уменьшается.
    pub longest_side: NonZeroU32,
    /// Столько байт одного расчёта берут самое большее, с начала.
    pub most_numbers: u64,
    /// Откуда берут место под снимки. Оно одно на все кадры, где бы они ни ждали.
    pub room: Arc<SnapRoom>,
    /// Снимать каждый такой по счёту кадр проигрывания.
    pub every: NonZeroU32,
    /// Новый номер велит снять кадр на паузе заново, даже если остальное в заказе прежнее: сам собой он не сменится.
    pub turn: u64,
    /// Куда складывать звук, который ушёл к звуковой карте. `None` — звук не нужен.
    pub sound: Option<Arc<SoundTape>>,
}

impl SnapOrder {
    /// Снимают ли этот кадр проигрывания.
    pub fn takes(&self, frame: FrameTrace) -> bool {
        let number = frame.frame.map_or(0, |frame| frame.number());
        self.takes_still() && number.is_multiple_of(self.every.get().into())
    }

    /// Снимают ли кадр, за которым другого не будет: на паузе он один, а программа просит каждый отдельно.
    pub fn takes_still(&self) -> bool {
        !self.points.is_empty()
    }
}

/// В каком виде записан цвет снимка. Основные цвета у всех одни — [`color::WORKING`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapColour {
    /// Свет без верхней границы: 1 — белый лист.
    Light,
    /// Сигнал экрана от 0 до 1.
    Screen,
    /// Не цвет: доля, в которой клип виден.
    Coverage,
}

/// Чем записана одна точка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapPixel {
    /// Четыре байта: красный, зелёный, синий, непрозрачность.
    Rgba8,
    /// Четыре половинных числа в том же порядке.
    Rgba16Float,
    /// Одно половинное число; второе в том же слове — ноль.
    R16Float,
}

impl SnapPixel {
    /// Слов по четыре байта на точку.
    pub(crate) const fn words(self) -> u64 {
        match self {
            Self::Rgba8 | Self::R16Float => 1,
            Self::Rgba16Float => 2,
        }
    }
}

/// Какой расчёт сняли.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnapNumbers {
    /// Крупинки: в каждом слове две доли сторон сетки, все единицы — крупинки нет.
    Grains { corner: [f32; 2], sides: [f32; 2] },
    /// Дым: в каждом слове две соседние клетки по 16 бит, корень из густоты.
    Smoke { size: [u32; 2] },
    /// Огонь: в каждом слове две клетки, у каждой по байту корень из густоты и корень из жара.
    Flame { size: [u32; 2] },
}

/// Которая из двух записей расчёта: показанное мгновение лежит между ними.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapSide {
    Before,
    After,
}

/// Что лежит в снимке и как это читать.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnapContent {
    Picture {
        size: PixelSize,
        /// Сколько точек было до уменьшения.
        from: PixelSize,
        pixel: SnapPixel,
        colour: SnapColour,
    },
    Numbers {
        what: SnapNumbers,
        side: SnapSide,
        /// Слов по четыре байта в снимке и всего у расчёта.
        words: u64,
        of: u64,
    },
}

/// Почему точку не сняли.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapRefusal {
    /// Снимки кадра не помещаются в отведённое.
    NoRoom,
    /// Отказала видеокарта или не собрался шейдер снимка.
    Failed,
}

/// Один снимок, пока он лежит на видеокарте.
pub struct Snap {
    pub point: SnapPoint,
    /// Клип и составные клипы, внутри которых он лежит, начиная с внешнего. У готового кадра пусто.
    pub clip: Vec<u64>,
    pub content: SnapContent,
    pub(crate) buffer: Buffer,
    pub(crate) taken: TakenRoom,
}

impl Snap {
    pub const fn bytes(&self) -> u64 {
        self.taken.bytes()
    }
}

/// Все снимки одного кадра.
pub struct FrameSnaps {
    pub frame: FrameTrace,
    /// Момент монтажа.
    pub at: MediaTime,
    pub pieces: Vec<Snap>,
    pub refused: Vec<(SnapPoint, SnapRefusal)>,
    pub(crate) gpu: Gpu,
    pub(crate) submission: Submission,
}

impl fmt::Debug for FrameSnaps {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FrameSnaps")
            .field("frame", &self.frame)
            .field("at", &self.at)
            .field("pieces", &self.pieces.len())
            .finish_non_exhaustive()
    }
}

impl FrameSnaps {
    /// Сколько видеопамяти занимают все снимки кадра.
    pub fn bytes(&self) -> u64 {
        self.pieces.iter().map(Snap::bytes).sum()
    }

    /// Отдаёт снимки процессору по порядку [`pieces`](Self::pieces). Идёт фоновой полосой и ждёт видеокарту, поэтому зовут это из
    /// потока, который никого не держит.
    pub fn read(&self) -> Result<Vec<Arc<[u8]>>> {
        if self.pieces.is_empty() {
            return Ok(Vec::new());
        }
        let mut work = self.gpu.computation()?;
        work.after(self.submission);
        let ordered = self.pieces.iter().map(|piece| {
            let whole = Slice {
                buffer: &piece.buffer,
                offset: 0,
            };
            work.download(whole, piece.bytes())
        });
        let ordered = ordered.collect::<gpu::Result<Vec<_>>>()?;
        let submission = work.submit()?;
        let read = ordered.iter().map(|copy| {
            let bytes = copy.read(&self.gpu, submission, PATIENCE)?;
            Ok(Arc::from(bytes))
        });
        read.collect()
    }
}

/// Буфер под снимок. Пишет в него только шейдер снимка.
pub(crate) fn storage(gpu: &Gpu, bytes: u64) -> Result<Buffer> {
    Ok(gpu.create_storage(Purpose::Capture, bytes)?)
}
