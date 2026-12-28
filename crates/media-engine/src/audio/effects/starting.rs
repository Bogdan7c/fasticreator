//! Откуда начинают графы цепочки: сколько звука прочитать до места пуска и когда перестать его читать.
use super::{EffectRun, Link, Request, Start};
use std::time::Instant;

impl EffectRun {
    /// Начинает звучание всех графов и отвечает, сколько отсчётов до места пуска надо прочитать.
    ///
    /// Графы стоят друг за другом, и каждому нужен звук того, кто выше, ещё до места пуска: на свой прогрев. Поэтому места
    /// считаются с конца цепочки.
    pub(super) fn begin_links(&mut self, request: &Request<'_>) -> i64 {
        let origin = request.origin.to_samples(request.format.sample_rate);
        let place = origin + request.start;
        let mut needed_from = place;
        let mut starts = Vec::new();
        for link in self.links.iter().rev() {
            if let Link::Graph { run, .. } = link {
                // До начала звука нет: ни у монтажа, ни у клипа.
                let wanted = needed_from.saturating_sub(run.warm_up_before(needed_from));
                let ready_from = wanted.max(origin).min(needed_from);
                starts.push((ready_from, needed_from));
                needed_from = ready_from;
            }
        }
        let from = needed_from;
        let graphs = self.links.iter_mut().filter_map(|link| match link {
            Link::Graph { run, .. } => Some(run),
            Link::Filters { .. } => None,
        });
        let mut hurries_at = None;
        for (run, (ready_from, needed_from)) in graphs.zip(starts.into_iter().rev()) {
            hurries_at = hurries_at.or_else(|| Some(Instant::now() + run.patience_for_entry()?));
            run.begin_at(Start {
                from,
                ready_from,
                needed_from,
                heard_from: place,
                earliest: origin,
            });
        }
        self.hurries_at = hurries_at;
        place - from
    }

    /// Прогрев читают слишком долго: файлы медленные или над графом стоят другие. Дальше звук начинается с места пуска, а
    /// хвосты того, что звучало раньше, пропадают. Отвечает, пришлось ли так сделать.
    pub(super) fn skips_warm_up(&mut self, request: &Request<'_>) -> bool {
        let is_reading = self.read_sample(request.channels()) < request.start;
        let is_late = self
            .hurries_at
            .is_some_and(|deadline| Instant::now() >= deadline);
        if !is_reading || !is_late {
            return false;
        }
        let origin = request.origin.to_samples(request.format.sample_rate);
        let place = origin + request.start;
        for link in &mut self.links {
            if let Link::Graph { run, .. } = link {
                run.begin_at(Start {
                    from: place,
                    ready_from: place,
                    needed_from: place,
                    heard_from: place,
                    earliest: origin,
                });
            }
        }
        self.untouched.clear();
        self.processed.clear();
        self.next_sample = request.start;
        self.hurries_at = None;
        true
    }
}
