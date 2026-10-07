//! Signed engine timebase и интервал показа кадра без нормализации в Duration.
pub use crate::model::time::mapping::{ClipTimeMapping, ProjectTime, SourceTime};
use crate::model::{
    error::ModelError,
    rational::Rational,
    time::{TICKS_PER_SECOND, Time},
};
use media_core::{TimeBase, TrackTimestamp, TrackTimestampUnits};

/// Тики в секунде как u64. Положительность проверяется при компиляции, поэтому
/// приведение знакового типа заведомо без потери знака.
const TICKS_PER_SECOND_U64: u64 = {
    assert!(TICKS_PER_SECOND > 0);
    TICKS_PER_SECOND as u64
};

/// Ошибка преобразования остаётся наблюдаемой; overflow никогда не становится нулём.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeError {
    InvalidTimeBase,
    Arithmetic(ModelError),
    InvalidCoverage,
}

impl From<ModelError> for TimeError {
    fn from(error: ModelError) -> Self {
        Self::Arithmetic(error)
    }
}

/// Владеет checked-преобразованием raw engine units в signed тики редактора.
/// Округление совпадает с моделью: ближайший тик, половина от нуля,
/// ненулевой минимум ±1. Поэтому мельчайший отрицательный PTS не теряет знак.
#[derive(Debug, Clone, Copy)]
pub struct EngineTimebase {
    ticks_per_unit: Rational,
}

impl EngineTimebase {
    pub fn new(base: TimeBase) -> Result<Self, TimeError> {
        if base.numer == 0 || base.denom == 0 {
            return Err(TimeError::InvalidTimeBase);
        }
        // u32 × 35_280_000 помещается в u64; дальнейший продукт вычисляет Time в i128.
        let ticks_per_unit = Rational::new(
            TICKS_PER_SECOND_U64 * u64::from(base.numer),
            u64::from(base.denom),
        )
        .ok_or(TimeError::InvalidTimeBase)?;
        Ok(Self { ticks_per_unit })
    }

    pub fn source_time(self, units: TrackTimestampUnits) -> Result<SourceTime, TimeError> {
        Ok(SourceTime::new(
            Time::from_ticks(units.get()).multiplied(self.ticks_per_unit)?,
        ))
    }

    /// Цель для engine; это округлённые units, а не обещание exact PTS ответа.
    pub fn source_units(self, at: SourceTime) -> Result<TrackTimestampUnits, TimeError> {
        Ok(TrackTimestampUnits::new(
            at.time().divided(self.ticks_per_unit)?.ticks(),
        ))
    }
}

/// Неизвестный PTS не подменяется requested time и не подтверждает seek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameTimestamp {
    Unknown,
    Known(SourceTime),
}

impl FrameTimestamp {
    pub fn from_engine(pts: Option<TrackTimestamp>) -> Result<Self, TimeError> {
        match pts {
            None => Ok(Self::Unknown),
            Some(pts) => Ok(Self::Known(
                EngineTimebase::new(pts.time_base)?.source_time(pts.units)?,
            )),
        }
    }
}

/// Полуоткрытое окно [actual PTS, end). End задаёт decoder: duration либо next PTS.
/// Номинальный FPS сам по себе не доказывает длительность VFR-кадра.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameCoverage {
    start: SourceTime,
    end: SourceTime,
}

impl FrameCoverage {
    pub fn new(start: SourceTime, end: SourceTime) -> Result<Self, TimeError> {
        if end <= start {
            return Err(TimeError::InvalidCoverage);
        }
        Ok(Self { start, end })
    }
    pub fn start(self) -> SourceTime {
        self.start
    }
    pub fn end(self) -> SourceTime {
        self.end
    }
    pub fn contains(self, target: SourceTime) -> bool {
        self.start <= target && target < self.end
    }
}
