//! Чтение `diagnostics.chain`: путь от жеста или просьбы до показа, со всеми разветвлениями и погрешностью часов.
use super::diagnostics::valued;
use crate::black_box::ARRIVALS;
use protocol::{Refusal, Value};
use recorder::Story;
use std::num::NonZeroUsize;
use trace::Id;

pub(super) const CHAIN: &str = "diagnostics.chain";

/// Цепочка вокруг `about`, не длиннее `most` звеньев.
pub(super) fn told(story: &Story, about: Id, most: NonZeroUsize) -> Result<Value, Refusal> {
    valued(&story.chain(about, ARRIVALS, most))
}
