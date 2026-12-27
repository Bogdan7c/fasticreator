//! Захваченные куски: кадры, буферы, звук. Лежат только в памяти, в своём пределе, и наружу выходят одним
//! путём — экспортом пакета. Пока захват выключен, здесь не выделяется ничего.
use crate::{
    entry::Period,
    forms::named_kinds,
    fragments::Holds,
    package::{PieceKind, Sensitivity},
    settings::Captures,
};
use std::{
    collections::{BTreeSet, VecDeque},
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};
use trace::{FrameId, Moment};

/// Один захваченный кусок.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Captured {
    pub kind: PieceKind,
    pub title: String,
    /// Как читать байты: размер, формат точек, частота, раскладка.
    pub format: String,
    pub sensitivity: BTreeSet<Sensitivity>,
    pub frame: Option<FrameId>,
    pub at: Moment,
    pub content: Arc<[u8]>,
}

named_kinds! {
    pub enum CaptureRefused {
        /// Захват выключен.
        Off = "off",
        /// Не сказано, содержимое каких видов в куске: разрешить такое нельзя.
        Unlabelled = "unlabelled",
        /// Содержимое такого вида захватывать не разрешено.
        NotAllowed = "not_allowed",
        /// Кусок больше предела или предел занят закреплёнными фрагментами.
        NoRoom = "no_room",
    }
}

impl fmt::Display for CaptureRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Off => "захват выключен",
            Self::Unlabelled => "не сказано, что за содержимое в куске",
            Self::NotAllowed => "содержимое такого вида захватывать не разрешено",
            Self::NoRoom => "для захваченного нет места",
        })
    }
}

impl std::error::Error for CaptureRefused {}

/// Ноль значит «захват выключен»: настоящий шаг не меньше единицы.
const OFF: u32 = 0;

pub(crate) struct CaptureStore {
    every_frame: AtomicU32,
    holds: Holds,
    kept: Mutex<Kept>,
}

struct Kept {
    settings: Captures,
    pieces: VecDeque<Captured>,
    bytes: u64,
}

impl CaptureStore {
    pub fn new(settings: &Captures, holds: Holds) -> Self {
        let store = Self {
            every_frame: AtomicU32::new(OFF),
            holds,
            kept: Mutex::new(Kept {
                settings: settings.clone(),
                pieces: VecDeque::new(),
                bytes: 0,
            }),
        };
        store.apply(settings);
        store
    }

    /// Выключенный захват отдаёт память сразу, кроме взятого в закреплённые фрагменты.
    pub fn apply(&self, settings: &Captures) {
        let every_frame = if settings.enabled {
            settings.every_frame.max(1)
        } else {
            OFF
        };
        self.every_frame.store(every_frame, Ordering::Relaxed);
        let mut kept = self.kept();
        kept.settings = settings.clone();
        let limit = if settings.enabled {
            settings.memory_bytes
        } else {
            0
        };
        kept.shrink_to(limit, &self.holds);
        kept.pieces.shrink_to_fit();
    }

    pub fn is_on(&self) -> bool {
        self.every_frame.load(Ordering::Relaxed) != OFF
    }

    pub fn wants(&self, frame: FrameId) -> bool {
        let every_frame = self.every_frame.load(Ordering::Relaxed);
        every_frame != OFF && frame.number().is_multiple_of(every_frame.into())
    }

    pub fn keep(&self, piece: Captured) -> Result<(), CaptureRefused> {
        if !self.is_on() {
            return Err(CaptureRefused::Off);
        }
        if piece.sensitivity.is_empty() {
            return Err(CaptureRefused::Unlabelled);
        }
        let mut kept = self.kept();
        if !piece.sensitivity.is_subset(&kept.settings.contents) {
            return Err(CaptureRefused::NotAllowed);
        }
        let bytes = piece.content.len() as u64;
        let Some(room) = kept.settings.memory_bytes.checked_sub(bytes) else {
            return Err(CaptureRefused::NoRoom);
        };
        kept.shrink_to(room, &self.holds);
        if kept.bytes > room {
            return Err(CaptureRefused::NoRoom);
        }
        kept.bytes += bytes;
        kept.pieces.push_back(piece);
        Ok(())
    }

    pub fn during(&self, period: Period) -> Vec<Captured> {
        let kept = self.kept();
        let wanted = kept.pieces.iter().filter(|piece| period.contains(piece.at));
        wanted.cloned().collect()
    }

    pub fn bytes(&self) -> u64 {
        self.kept().bytes
    }

    /// Под замком нет ни чужого кода, ни ожиданий: упавший поток не мог оставить полку испорченной.
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Kept {
    /// Старые уступают место, пока не станет не больше `limit`. Закреплённые остаются.
    fn shrink_to(&mut self, limit: u64, holds: &Holds) {
        let mut bytes = self.bytes;
        self.pieces.retain(|piece| {
            let at = Period {
                from: piece.at,
                to: piece.at,
            };
            let stays = bytes <= limit || holds.covers(at);
            if !stays {
                bytes -= piece.content.len() as u64;
            }
            stays
        });
        self.bytes = bytes;
    }
}
