//! Терпение к опоздавшему кадру: пока новый кадр собирается доли секунды, подпись молчит.
//!
//! При прокрутке кадр почти всегда чуть отстаёт от курсора. Подпись об этом мигала бы поверх
//! картинки, поэтому она появляется, только если один и тот же старый кадр висит заметно долго.

use std::time::Duration;

use egui::{Id, Ui};

use crate::model::time::Time;
use crate::widgets::deadline::wake_after;

/// Меньшую задержку глаз не успевает прочитать.
const PATIENCE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq)]
struct Waiting {
    /// Кадр, который висит на экране вместо нужного.
    shown_at: Option<Time>,
    since: f64,
}

fn memory_key() -> Id {
    Id::new("preview-late-frame")
}

/// Нужный кадр на экране: следующее ожидание начнётся заново.
pub(super) fn arrived(ui: &Ui) {
    ui.data_mut(|memory| memory.remove::<Waiting>(memory_key()));
}

/// Пора ли объяснить, что на экране старый кадр. Сам просит перерисовку к этому моменту.
pub(super) fn is_noticeable(ui: &Ui, shown_at: Option<Time>) -> bool {
    let now = ui.input(|input| input.time);
    let waiting = ui.data_mut(|memory| {
        let started = Waiting {
            shown_at,
            since: now,
        };
        let waiting = memory.get_temp_mut_or_insert_with(memory_key(), || started);
        if waiting.shown_at != shown_at {
            *waiting = started;
        }
        *waiting
    });
    let left = PATIENCE.as_secs_f64() - (now - waiting.since);
    if left <= 0.0 {
        return true;
    }
    wake_after(ui.ctx(), Duration::from_secs_f64(left));
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noticeable(context: &egui::Context, time: f64, shown_at: Option<Time>) -> bool {
        let mut answer = false;
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| answer = is_noticeable(ui, shown_at));
        output.textures_delta.clear();
        answer
    }

    #[test]
    fn only_a_frame_that_hangs_is_explained() {
        let context = egui::Context::default();
        let first = Some(Time::ZERO);
        assert!(!noticeable(&context, 1.0, first));
        assert!(!noticeable(&context, 1.3, first));
        assert!(noticeable(&context, 1.5, first));
        // Кадры идут, хоть и с опозданием: каждый новый начинает ожидание заново.
        assert!(!noticeable(&context, 1.6, None));
        assert!(noticeable(&context, 2.1, None));
    }

    #[test]
    fn an_arrived_frame_restarts_the_wait() {
        let context = egui::Context::default();
        assert!(!noticeable(&context, 1.0, None));
        let mut output = context.run_ui(Default::default(), |ui| arrived(ui));
        output.textures_delta.clear();
        assert!(!noticeable(&context, 5.0, None));
    }
}
