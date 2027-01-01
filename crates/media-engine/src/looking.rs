//! Взгляд на один кадр: как ждут ответа сети.
//!
//! Спрашивают двое. Разведчики окна живут в своём потоке и отвечают о последней точке под рукой, а тому, кто спрашивает об одной точке и ждёт сам, годится обычный вызов:
//! [`faces_in`](crate::faces::faces_in), [`things_at`](crate::cutouts::things_at), [`facets_at`](crate::facets::facets_at). Считает у обоих один и тот же код.
use crate::error::{EngineError, Result};
use neural::{NeuralError, Ticket, Waited};
use std::time::Duration;

/// Слышит готовую долю, от нуля до единицы, и отвечает, нужен ли ответ ещё. Спрашивают много раз в секунду, даже пока задание стоит за чужим.
pub type Watching<'a> = &'a dyn Fn(f32) -> bool;

/// Раскодировать кадр и занять сеть ради ответа, который уже не нужен, незачем. Спрашивают и перед долгим делом: короткая сеть успевает ответить раньше,
/// чем об этом спросят в ожидании.
pub(crate) fn still_wanted(is_wanted: Watching<'_>) -> Result<()> {
    if is_wanted(0.0) {
        Ok(())
    } else {
        Err(EngineError::Cancelled)
    }
}

/// Ждёт ответа, пока он нужен. Больше не нужен — [`EngineError::Cancelled`].
pub(crate) fn answered<T>(
    ticket: &Ticket<T>,
    patience: Duration,
    is_wanted: Watching<'_>,
) -> Result<T> {
    match ticket.wait_while_wanted(patience, &|| is_wanted(ticket.progress())) {
        Waited::Answered(outcome) => Ok(outcome?),
        Waited::NotWanted => Err(EngineError::Cancelled),
        Waited::Late => Err(NeuralError::Stopped.into()),
    }
}
