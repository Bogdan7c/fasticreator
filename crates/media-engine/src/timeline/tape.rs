//! Запись расчёта, за которой идут в последний момент.
//!
//! Описание кадра переживает сам кадр: его сравнивают, по нему ищут готовое в кеше, его перебирают на секунды вперёд. Для
//! этого хватает отпечатка, и держать ради него видеопамять нельзя. Поэтому описание помнит, откуда запись взять, а берёт
//! её рисование.
use crate::error::{EngineError, Result};
use gpu::Buffer;
use std::{fmt, sync::Arc};

/// Тот, кто хранит записи и умеет вернуть выброшенную.
pub trait TapeKeeper: Send + Sync {
    /// Ждёт, пока запись окажется в видеопамяти. `None` — её уже не будет.
    fn bring(&self) -> Option<Buffer>;
    /// Чем эта запись отличается от остальных: мир, кусок его ленты и что в куске лежит.
    fn key(&self) -> [usize; 3];
}

/// Запись в видеопамяти: уже лежащая там или та, которую ещё достанут.
#[derive(Clone)]
pub struct TapePiece(Place);

#[derive(Clone)]
enum Place {
    Here(Buffer),
    Kept(Arc<dyn TapeKeeper>),
}

impl TapePiece {
    pub fn kept(keeper: impl TapeKeeper + 'static) -> Self {
        Self(Place::Kept(Arc::new(keeper)))
    }

    /// Сама запись. Звать это может только тот, кто сейчас будет её читать: возвращённое занимает видеопамять.
    pub(crate) fn buffer(&self) -> Result<Buffer> {
        match &self.0 {
            Place::Here(buffer) => Ok(buffer.clone()),
            Place::Kept(keeper) => keeper
                .bring()
                .ok_or_else(|| EngineError::Gpu("расчёт физики прервался".into())),
        }
    }
}

impl From<Buffer> for TapePiece {
    fn from(buffer: Buffer) -> Self {
        Self(Place::Here(buffer))
    }
}

impl PartialEq for TapePiece {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Place::Here(own), Place::Here(others)) => own == others,
            (Place::Kept(own), Place::Kept(others)) => own.key() == others.key(),
            _ => false,
        }
    }
}

impl fmt::Debug for TapePiece {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Имя записи не повторяется при следующем запуске, а описания сравнивают и между запусками.
        formatter.write_str("TapePiece")
    }
}
