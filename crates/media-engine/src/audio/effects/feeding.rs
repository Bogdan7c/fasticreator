//! Вход вперёд: граф получает звук раньше, чем у него спросят ответ, и его блоки уезжают вместе с чужими.
use super::{EffectRun, Link, PORTION, Request};
use crate::error::Result;

/// На чём остановилась подача входа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio) enum Fed {
    /// Готового хватит на весь кусок.
    Enough,
    /// Графу нужен ответ на блок, который ещё не уехал.
    NeedsDeparture,
    /// Дальше разрешённого места не читали: вход нужен с отсчёта `from`.
    NeedsEntry { from: i64 },
}

impl EffectRun {
    /// Подаёт звеньям вход до отсчёта `until`, но не больше, чем нужно куску `request`. Сам кусок потом отдаст
    /// [`Self::read`], и звук от того, что вход подали заранее, не меняется: порядок и дробление те же.
    pub(in crate::audio) fn feed(
        &mut self,
        request: &Request<'_>,
        until: i64,
        mut pull: impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<Fed> {
        self.prepare(request)?;
        let channels = request.channels();
        loop {
            self.drop_warm_up(request.start, channels);
            let is_warm = self.next_sample == request.start;
            // О звене, которое не отдаёт звук вовсе, скажет `read`.
            let is_enough = is_warm && self.processed.len() >= request.length;
            if is_enough || self.is_stuck(request, request.length) {
                return Ok(Fed::Enough);
            }
            if self.needs_departure() {
                return Ok(Fed::NeedsDeparture);
            }
            let from = self.read_sample(channels);
            if from.saturating_add(PORTION as i64) > until {
                return Ok(Fed::NeedsEntry { from });
            }
            let mut portion = vec![0.0; PORTION * channels];
            pull(from, &mut portion)?;
            self.accept(request, &portion)?;
        }
    }

    fn needs_departure(&self) -> bool {
        self.links
            .iter()
            .any(|link| matches!(link, Link::Graph { run, .. } if run.needs_departure()))
    }

    /// Выбрасывает готовый прогрев: его никто не услышит.
    fn drop_warm_up(&mut self, heard_from: i64, channels: usize) {
        let unheard = usize::try_from(heard_from - self.next_sample).unwrap_or(0);
        let ready = self.processed.len().min(self.untouched.len()) / channels;
        let dropped = unheard.min(ready);
        self.untouched.drain(..dropped * channels);
        self.processed.drain(..dropped * channels);
        self.next_sample += dropped as i64;
    }
}
