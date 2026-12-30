//! Захваченные куски: картинки, числа расчётов, звук. Лежат только в памяти, в своём пределе, пока жив фрагмент, ради
//! которого их взяли, и на диск уходят одним путём — экспортом пакета. Что и когда снимать, решает владелец программы.
use crate::{
    forms::named_kinds,
    fragments::{FragmentId, Holds},
    package::{PieceKind, Sensitivity},
    settings::Captures,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use trace::Moment;

named_kinds! {
    /// Место, в котором снимают.
    pub enum CapturePoint {
        /// Кадр файла сразу после декодера.
        Source = "source",
        /// Клип после своих эффектов и цвета.
        Clip = "clip",
        Mask = "mask",
        /// Числа расчёта физики: вода, песок, дым, огонь.
        Matter = "matter",
        /// Готовый кадр.
        Frame = "frame",
        /// Звук, который ушёл к звуковой карте.
        Sound = "sound",
    }
}

impl CapturePoint {
    pub const fn piece(self) -> PieceKind {
        match self {
            Self::Source | Self::Clip | Self::Frame => PieceKind::Frame,
            Self::Mask | Self::Matter => PieceKind::Buffer,
            Self::Sound => PieceKind::Sound,
        }
    }

    /// Что узнает чужой человек из такого куска.
    pub fn sensitivity(self) -> BTreeSet<Sensitivity> {
        BTreeSet::from_iter(match self {
            Self::Source => vec![Sensitivity::SourceMedia, Sensitivity::Picture],
            Self::Clip | Self::Mask | Self::Frame => vec![Sensitivity::Picture],
            Self::Matter => vec![Sensitivity::ResourceContents],
            Self::Sound => vec![Sensitivity::Sound],
        })
    }
}

/// Как понимать цвет картинки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureColor {
    /// «scene» — свет без верхней границы, «display» — сигнал экрана, «coverage» — не цвет, а доля видимости.
    pub stage: String,
    pub primaries: String,
    pub transfer: String,
}

named_kinds! {
    /// Чем записана одна точка картинки. Имя и размер точки сказаны только здесь: этой таблицей и описывают снимок, и проверяют
    /// сохранённый отчёт.
    pub enum CapturePixel {
        /// Четыре байта: красный, зелёный, синий, непрозрачность.
        Rgba8 = "rgba8",
        /// Четыре половинных числа в том же порядке.
        Rgba16Float = "rgba16f",
        /// Одно половинное число и два пустых байта.
        R16Float = "r16f+0",
    }
}

impl CapturePixel {
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Rgba8 | Self::R16Float => 4,
            Self::Rgba16Float => 8,
        }
    }
}

/// Что лежит в байтах.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum CaptureLayout {
    /// Точки подряд, строками сверху вниз, без пропусков. Цвет умножен на непрозрачность.
    Picture {
        width: u32,
        height: u32,
        /// Имя из [`CapturePixel`]. Строкой, чтобы отчёт более новой программы открылся и там, где такого вида ещё не знают.
        pixel: String,
        color: CaptureColor,
    },
    /// Слова по четыре байта, младший байт первый.
    Numbers { words: u64, meaning: String },
    /// Числа `f32`, младший байт первый, каналы вперемежку.
    Sound {
        sample_rate: u32,
        channels: u32,
        frames: u64,
    },
}

impl CaptureLayout {
    /// Сколько байт обещает раскладка. `None` — такого вида точек эта версия не знает или число не бывает настоящим.
    pub fn bytes(&self) -> Option<u64> {
        /// Число `f32` и слово расчёта занимают по столько.
        const WORD: u64 = 4;
        match self {
            Self::Picture {
                width,
                height,
                pixel,
                ..
            } => {
                let points = u64::from(*width) * u64::from(*height);
                points.checked_mul(CapturePixel::named(pixel)?.bytes())
            }
            Self::Numbers { words, .. } => words.checked_mul(WORD),
            Self::Sound {
                channels, frames, ..
            } => {
                let samples = frames.checked_mul(u64::from(*channels))?;
                samples.checked_mul(WORD)
            }
        }
    }
}

/// Чего в захваченном меньше, чем было.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Reduction {
    /// Картинка уменьшена: точка — среднее всех, что в неё попали.
    Scaled { from_width: u32, from_height: u32 },
    /// Взято начало: всего слов было столько.
    Cut { of_words: u64 },
    /// Кусков звука, которые лента пропустила, чтобы не держать поток звука.
    MissedBlocks { blocks: u64 },
}

/// Чей это кадр, если рисовали его не для человека за экраном.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawnFor {
    /// Номер подключения программы, которая его попросила.
    pub client: u64,
    /// Номер ветки, о которой она спрашивала.
    pub branch: u64,
}

/// Описание куска: по нему байты читают без программы.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaptureNote {
    pub point: CapturePoint,
    /// Номера составных клипов снаружи и самого клипа. Пусто — кадр или звук целиком.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clip: Vec<u64>,
    /// Кадр в журнале: «frame:5».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// Момент монтажа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_seconds: Option<f64>,
    /// Пусто — кадр видел человек.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_for: Option<DrawnFor>,
    /// Когда кадр показали, а у звука — когда свели последний его отсчёт. Наносекунды от запуска журнала.
    #[serde(rename = "taken_ns", with = "crate::forms::moment")]
    pub taken: Moment,
    pub layout: CaptureLayout,
    /// Пусто — байты те же, что были.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reduced: Vec<Reduction>,
}

/// Одной строкой, для списка состава.
impl fmt::Display for CaptureNote {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.layout {
            CaptureLayout::Picture {
                width,
                height,
                pixel,
                ..
            } => write!(formatter, "raw {pixel}, {width}x{height}"),
            CaptureLayout::Numbers { words, .. } => write!(formatter, "raw u32le, {words} words"),
            CaptureLayout::Sound {
                sample_rate,
                channels,
                frames,
            } => write!(
                formatter,
                "raw f32le, {sample_rate} Hz, {channels} channels, {frames} frames"
            ),
        }
    }
}

/// Один захваченный кусок.
#[derive(Clone, Debug, PartialEq)]
pub struct Captured {
    /// Подпись для списка состава.
    pub title: String,
    pub note: CaptureNote,
    pub content: Arc<[u8]>,
}

named_kinds! {
    pub enum CaptureRefused {
        /// Содержимое такого вида захватывать не разрешено.
        NotAllowed = "not_allowed",
        /// Предел памяти занят захваченным для других происшествий.
        NoRoom = "no_room",
        /// Происшествия, ради которого снимали, уже нет.
        IncidentGone = "incident_gone",
    }
}

impl fmt::Display for CaptureRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NotAllowed => "содержимое такого вида захватывать не разрешено",
            Self::NoRoom => "для захваченного нет места",
            Self::IncidentGone => "происшествия, ради которого снимали, уже нет",
        })
    }
}

impl std::error::Error for CaptureRefused {}

/// Захваченное хранится, пока жив хоть один фрагмент, ради которого его взяли: само оно места не уступает.
pub(crate) struct CaptureStore {
    holds: Holds,
    kept: Mutex<Kept>,
}

struct Kept {
    settings: Captures,
    pieces: Vec<(BTreeSet<FragmentId>, Captured)>,
}

impl CaptureStore {
    pub fn new(settings: &Captures, holds: Holds) -> Self {
        Self {
            holds,
            kept: Mutex::new(Kept {
                settings: settings.clone(),
                pieces: Vec::new(),
            }),
        }
    }

    /// Новые пределы — для новых кусков: взятое ради происшествия из-под него не выдёргивают.
    pub fn apply(&self, settings: &Captures) {
        self.kept().settings = settings.clone();
    }

    pub fn keep(
        &self,
        piece: Captured,
        fragments: &BTreeSet<FragmentId>,
    ) -> Result<(), CaptureRefused> {
        let mut kept = self.kept();
        let sensitivity = piece.note.point.sensitivity();
        if !sensitivity.is_subset(&kept.settings.contents) {
            return Err(CaptureRefused::NotAllowed);
        }
        let mut fragments = fragments.clone();
        fragments.retain(|id| self.holds.has(*id));
        if fragments.is_empty() {
            return Err(CaptureRefused::IncidentGone);
        }
        let bytes = piece.content.len() as u64;
        if kept.bytes().saturating_add(bytes) > kept.settings.memory_bytes {
            return Err(CaptureRefused::NoRoom);
        }
        kept.pieces.push((fragments, piece));
        Ok(())
    }

    /// Отпускает то, чьих фрагментов уже нет.
    pub fn forget_released(&self) {
        let mut kept = self.kept();
        if kept.pieces.is_empty() {
            return;
        }
        kept.pieces.retain_mut(|(fragments, _)| {
            fragments.retain(|id| self.holds.has(*id));
            !fragments.is_empty()
        });
        if kept.pieces.is_empty() {
            kept.pieces = Vec::new();
        }
    }

    pub fn of(&self, fragment: FragmentId) -> Vec<Captured> {
        let kept = self.kept();
        let own = kept.pieces.iter();
        let own = own.filter(|(fragments, _)| fragments.contains(&fragment));
        own.map(|(_, piece)| piece.clone()).collect()
    }

    pub fn bytes(&self) -> u64 {
        self.kept().bytes()
    }

    /// Под замком нет ни чужого кода, ни ожиданий: упавший поток не мог оставить полку испорченной.
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Kept {
    fn bytes(&self) -> u64 {
        let pieces = self.pieces.iter();
        pieces.map(|(_, piece)| piece.content.len() as u64).sum()
    }
}
