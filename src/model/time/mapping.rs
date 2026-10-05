//! Единая монтажная проекция времени для модели, scheduler и playback.
use super::{Time, TimeRange};
use crate::model::{error::ModelError, project::Speed};

/// Позиция на общей шкале проекта; не PTS источника.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProjectTime(Time);

impl ProjectTime {
    pub const fn new(time: Time) -> Self {
        Self(time)
    }
    pub const fn time(self) -> Time {
        self.0
    }
}

/// Signed позиция источника; отрицательный preroll сохраняется.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceTime(Time);

impl SourceTime {
    pub const fn new(time: Time) -> Self {
        Self(time)
    }
    pub const fn time(self) -> Time {
        self.0
    }
}

/// Неизменяемая проекция одного клипа. Не владеет часами, документом или seek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipTimeMapping {
    timeline: TimeRange,
    source_start: SourceTime,
    speed: Speed,
}

impl ClipTimeMapping {
    pub fn new(timeline: TimeRange, source_start: SourceTime, speed: Speed) -> Self {
        Self {
            timeline,
            source_start,
            speed,
        }
    }

    /// Активность полуоткрытая: конец клипа уже принадлежит следующему instance.
    pub fn contains(self, at: ProjectTime) -> bool {
        self.timeline.contains(at.time())
    }

    /// Экстраполяция допустима для preroll; проверка активности принадлежит caller.
    /// Округление модели: ближайший тик, половина от нуля, ненулевой минимум ±1.
    pub fn source_at(self, at: ProjectTime) -> Result<SourceTime, ModelError> {
        let local = at.time().checked_sub(self.timeline.start())?;
        let offset = local.multiplied(self.speed.ratio())?;
        self.source_start
            .time()
            .checked_add(offset)
            .map(SourceTime::new)
    }

    /// Проекция фактического PTS, а не requested target. Не зажимает preroll в ноль.
    /// После округления обратимость ограничена разрешением тика; равенства не требуем.
    pub fn project_at(self, at: SourceTime) -> Result<ProjectTime, ModelError> {
        let local = at.time().checked_sub(self.source_start.time())?;
        let offset = local.divided(self.speed.ratio())?;
        self.timeline
            .start()
            .checked_add(offset)
            .map(ProjectTime::new)
    }
}
