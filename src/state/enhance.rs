//! Раздел «Enhance» выделенного клипа: как идёт работа и с чем она включается.
use crate::{preferences::DetailSettings, state::prepared::PreparedView};
use std::time::Duration;

/// Сколько ждать, пока клип целиком сделают быстро или точно. `None` — судить пока не по чему.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DetailWaits {
    pub fast: Option<Duration>,
    pub best: Option<Duration>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EnhanceView {
    /// Как идёт чистка от шума.
    pub noise: PreparedView,
    /// С какой силой чистка включается, в процентах.
    pub noise_strength: u8,
    /// Как прибавляются детали.
    pub detail: PreparedView,
    /// Сколько ещё прибавлять их.
    pub detail_waits: DetailWaits,
    /// С чем детали включаются.
    pub detail_start: DetailSettings,
}
