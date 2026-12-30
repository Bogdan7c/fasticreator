//! Чтение `diagnostics.chain`: путь от жеста или просьбы до показа, со всеми разветвлениями и погрешностью часов.
use super::diagnostics::valued;
use protocol::{Refusal, Value};
use recorder::Story;
use std::num::NonZeroUsize;
use trace::Id;

pub(super) const CHAIN: &str = "diagnostics.chain";

/// Чем кончается путь, лучшее первым: система показа кадр прошла, хотя бы приняла его, он отдан чужой программе, файл готов.
/// Увидел ли картинку человек, не знает никто.
const ARRIVALS: &[&str] = &[
    "card.present.passed",
    "card.present.accepted",
    "clients.frame",
    "export.finished",
    "project.saved",
];

/// Цепочка вокруг `about`, не длиннее `most` звеньев.
pub(super) fn told(story: &Story, about: Id, most: NonZeroUsize) -> Result<Value, Refusal> {
    valued(&story.chain(about, ARRIVALS, most))
}
