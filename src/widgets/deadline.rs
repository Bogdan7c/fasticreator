//! Кадр к назначенному сроку: окно спит до него и просыпается один раз.
use core::time::Duration;
use egui::Context;

/// Просит кадр через столько времени, не раньше.
///
/// egui будит окно на длину кадра раньше просьбы, чтобы не опоздать. Кто считает, сколько осталось, видит тогда «ещё чуть-чуть» и просит снова: вместо одного кадра
/// к сроку окно рисует десяток пустых. Поэтому просить о сроке в обход этой функции запрещено в `clippy.toml`.
#[expect(
    clippy::disallowed_methods,
    reason = "единственное место, где зовут сам egui"
)]
pub fn wake_after(context: &Context, left: Duration) {
    let early = context.input(|input| input.predicted_dt);
    let early = Duration::try_from_secs_f32(early).unwrap_or_default();
    context.request_repaint_after(left.saturating_add(early));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::RawInput;

    /// Один кадр окна, которому рисовать нечего. Ответ — через сколько egui просит следующий.
    fn frame(context: &Context, now: f64, draw: impl FnOnce()) -> Duration {
        context.begin_pass(RawInput {
            time: Some(now),
            ..Default::default()
        });
        draw();
        let mut output = context.end_pass();
        // Картинки шрифтов показывать негде.
        output.textures_delta.clear();
        let delays = output.viewport_output.values().map(|own| own.repaint_delay);
        delays.min().unwrap_or(Duration::MAX)
    }

    /// Окно будят ровно тогда, когда попросил egui: до срока оно не просыпается ни разу.
    #[test]
    fn a_deadline_costs_one_frame() {
        let context = Context::default();
        // Новое окно egui первые кадры перерисовывает само.
        let warm_up = 3;
        for number in 0..warm_up {
            frame(&context, f64::from(number) * 0.01, || ());
        }
        let deadline = 12.0;
        let mut now = 1.0;
        let mut frames = 0;
        while now < deadline && frames < 100 {
            let left = Duration::from_secs_f64(deadline - now);
            let delay = frame(&context, now, || wake_after(&context, left));
            // Просьбу «сейчас же» исполняют со следующим кадром экрана, раньше не выходит.
            now += delay.as_secs_f64().max(0.001);
            frames += 1;
        }
        assert_eq!(frames, 1, "до срока окно проснулось лишний раз");
    }
}
