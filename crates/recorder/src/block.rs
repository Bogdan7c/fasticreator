//! Файл журнала: подпись и блоки подряд. У каждого блока длина и две контрольные суммы — заголовка и
//! содержимого, поэтому читатель отличает целый блок от испорченного и от оборванного, а после порчи находит
//! следующий целый.
//!
//! ```text
//! файл:      SIGNATURE, блок, блок, …
//! заголовок: MARK, версия u16, вид u8, сжатие u8, длина до сжатия u32, длина в файле u32,
//!            сумма содержимого u32, сумма заголовка u32       (числа — little-endian)
//! ```
use crate::forms::named_kinds;
use flate2::{Compression, Crc, read::ZlibDecoder, write::ZlibEncoder};
use std::{
    fmt,
    io::{self, Read, Write},
    ops::Range,
};

pub(crate) const SIGNATURE: &[u8; 8] = b"FCREC\r\n\x1a";
const MARK: [u8; 4] = *b"\xfcBLK";
/// Меняется, когда прежний читатель перестаёт понимать содержимое.
pub const FORMAT_VERSION: u16 = 1;

pub(crate) const HEADER_BYTES: usize = 24;
const HEADER_SUMMED: usize = 20;
/// Больше блоков не пишет никто; предел не даёт испорченному или чужому файлу забрать всю память.
const MOST_CONTENT: usize = 64 << 20;

const PLAIN: u8 = 0;
const ZLIB: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum BlockKind {
    /// Чей это файл. Первый блок.
    Opening = 1,
    /// Записи, потери и сверки часов.
    Chapter = 2,
    /// Файл закончен как положено. Последний блок.
    Closing = 3,
    /// Закреплённый момент: единственный блок своего файла.
    Pin = 4,
    /// Первый блок копии, сложенной для отчёта. Содержимое то же, что у [`Opening`](Self::Opening), а вид другой: такой файл принадлежит
    /// человеку, и рекордер его не стирает, где бы он ни лежал.
    Copied = 5,
}

impl BlockKind {
    fn from_code(code: u8) -> Option<Self> {
        let known = [
            Self::Opening,
            Self::Chapter,
            Self::Closing,
            Self::Pin,
            Self::Copied,
        ];
        known.into_iter().find(|kind| *kind as u8 == code)
    }
}

pub(crate) fn checksum(bytes: &[u8]) -> u32 {
    let mut sum = Crc::new();
    sum.update(bytes);
    sum.sum()
}

/// Блок целиком, готовый к записи одним куском. `compression` — от 0 (без сжатия) до 9.
pub(crate) fn sealed(kind: BlockKind, content: &[u8], compression: u32) -> io::Result<Vec<u8>> {
    let content_length = fitting(content.len())?;
    let mut block = vec![0; HEADER_BYTES];
    let coding = if compression == 0 {
        block.extend_from_slice(content);
        PLAIN
    } else {
        let mut encoder = ZlibEncoder::new(block, Compression::new(compression));
        encoder.write_all(content)?;
        block = encoder.finish()?;
        ZLIB
    };
    let stored = &block[HEADER_BYTES..];
    let (stored_length, stored_sum) = (fitting(stored.len())?, checksum(stored));
    let mut header = Vec::with_capacity(HEADER_BYTES);
    header.extend_from_slice(&MARK);
    header.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    header.extend_from_slice(&[kind as u8, coding]);
    for number in [content_length, stored_length, stored_sum] {
        header.extend_from_slice(&number.to_le_bytes());
    }
    header.extend_from_slice(&checksum(&header).to_le_bytes());
    block[..HEADER_BYTES].copy_from_slice(&header);
    Ok(block)
}

fn fitting(length: usize) -> io::Result<u32> {
    let too_big = || io::Error::new(io::ErrorKind::InvalidInput, "блок журнала больше предела");
    if length > MOST_CONTENT {
        return Err(too_big());
    }
    u32::try_from(length).map_err(|_| too_big())
}

struct Header {
    version: u16,
    kind: u8,
    coding: u8,
    content_length: usize,
    stored_length: usize,
    stored_sum: u32,
}

impl Header {
    /// `None` — здесь не начало блока или заголовок испорчен.
    fn read(bytes: &[u8]) -> Option<Self> {
        let header: &[u8; HEADER_BYTES] = bytes.first_chunk()?;
        let number = |at: usize| {
            header[at..]
                .first_chunk()
                .copied()
                .map_or(0, u32::from_le_bytes)
        };
        if header[..MARK.len()] != MARK
            || checksum(&header[..HEADER_SUMMED]) != number(HEADER_SUMMED)
        {
            return None;
        }
        Some(Self {
            version: u16::from_le_bytes([header[4], header[5]]),
            kind: header[6],
            coding: header[7],
            content_length: number(8) as usize,
            stored_length: number(12) as usize,
            stored_sum: number(16),
        })
    }
}

/// Столько байт в начале файла говорят, что он за файл.
pub(crate) const BEGINNING_BYTES: usize = SIGNATURE.len() + HEADER_BYTES;

/// Что за файл, судя по первым [`BEGINNING_BYTES`] байтам.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Beginning {
    /// Подписи рекордера нет.
    Strangers,
    /// Подпись есть, а первый блок испорчен, оборван или его вида эта версия не знает.
    Unclear,
    Known(BlockKind),
}

impl Beginning {
    pub fn of(bytes: &[u8]) -> Self {
        let Some(block) = bytes.strip_prefix(SIGNATURE) else {
            return Self::Strangers;
        };
        let kind = Header::read(block).and_then(|header| BlockKind::from_code(header.kind));
        kind.map_or(Self::Unclear, Self::Known)
    }
}

named_kinds! {
    /// Что не так с местом в файле.
    pub enum Fault {
        /// Отсюда и до конца файла целых блоков нет: запись оборвали. Всё до этого места прочитано.
        CutOff = "cut_off",
        /// Байты не сходятся с контрольной суммой. Соседние блоки целы.
        Damaged = "damaged",
        /// Блок написан более новой версией программы.
        TooNew = "too_new",
        /// Блок цел, но не понят: чужая версия или ошибка в программе, которая его писала.
        NotUnderstood = "not_understood",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Block {
        kind: BlockKind,
        content: Vec<u8>,
        bytes: Range<usize>,
    },
    Fault {
        fault: Fault,
        bytes: Range<usize>,
    },
}

/// Файл по частям, от начала к концу. Байты приходят целиком: размер файла ограничен настройками.
pub(crate) struct Parts<'a> {
    file: &'a [u8],
    at: usize,
}

pub(crate) fn parts(file: &[u8]) -> Parts<'_> {
    Parts { file, at: 0 }
}

impl Iterator for Parts<'_> {
    type Item = Part;

    fn next(&mut self) -> Option<Part> {
        if self.at == 0 {
            if self.file.starts_with(SIGNATURE) {
                self.at = SIGNATURE.len();
            } else if !self.file.is_empty() {
                return Some(self.skip_to_next_block());
            }
        }
        let rest = self.file.get(self.at..).filter(|rest| !rest.is_empty())?;
        let Some(header) = Header::read(rest) else {
            return Some(self.skip_to_next_block());
        };
        let stored_end = HEADER_BYTES + header.stored_length;
        let Some(stored) = rest.get(HEADER_BYTES..stored_end) else {
            // Заголовок цел, а содержимого нет: дальше в файле ничего и не было.
            let bytes = self.at..self.file.len();
            self.at = self.file.len();
            let fault = Fault::CutOff;
            return Some(Part::Fault { fault, bytes });
        };
        let bytes = self.at..self.at + stored_end;
        self.at = bytes.end;
        Some(match opened(&header, stored) {
            Ok((kind, content)) => Part::Block {
                kind,
                content,
                bytes,
            },
            Err(fault) => Part::Fault { fault, bytes },
        })
    }
}

impl Parts<'_> {
    /// Пропускает непонятное до следующего целого заголовка.
    fn skip_to_next_block(&mut self) -> Part {
        let start = self.at;
        // Совпавшая метка внутри чужого содержимого не обманет: заголовок сверяется с суммой.
        let next = (start + 1..self.file.len()).find(|at| {
            self.file[*at..].starts_with(&MARK) && Header::read(&self.file[*at..]).is_some()
        });
        self.at = next.unwrap_or(self.file.len());
        Part::Fault {
            fault: match next {
                Some(_) => Fault::Damaged,
                None => Fault::CutOff,
            },
            bytes: start..self.at,
        }
    }
}

fn opened(header: &Header, stored: &[u8]) -> Result<(BlockKind, Vec<u8>), Fault> {
    if checksum(stored) != header.stored_sum {
        return Err(Fault::Damaged);
    }
    if header.version > FORMAT_VERSION {
        return Err(Fault::TooNew);
    }
    let kind = BlockKind::from_code(header.kind).ok_or(Fault::NotUnderstood)?;
    if header.content_length > MOST_CONTENT {
        return Err(Fault::NotUnderstood);
    }
    let content = match header.coding {
        PLAIN => stored.to_vec(),
        ZLIB => {
            let mut content = Vec::with_capacity(header.content_length);
            // На байт больше обещанного: раздувшийся блок узнаётся, но памяти не занимает.
            let most = header.content_length as u64 + 1;
            ZlibDecoder::new(stored)
                .take(most)
                .read_to_end(&mut content)
                .map_err(|_| Fault::NotUnderstood)?;
            content
        }
        _ => return Err(Fault::NotUnderstood),
    };
    if content.len() != header.content_length {
        return Err(Fault::NotUnderstood);
    }
    Ok((kind, content))
}

impl fmt::Display for Fault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CutOff => "файл оборван",
            Self::Damaged => "место в файле испорчено",
            Self::TooNew => "блок записан более новой версией программы",
            Self::NotUnderstood => "блок цел, но не понят",
        })
    }
}
