//! Конец прокрутки, о котором Wayland мог не сообщить.
//!
//! Тачпад говорит, когда пальцы подняли, а колесо с мелким шагом — нет: winit открывает
//! прокрутку и не закрывает её. egui тогда вечно считает, что колесо крутят: подсказки не
//! появляются, а зажатый при первом шаге Ctrl действует и после отпускания.
use std::time::{Duration, Instant};
use winit::event::TouchPhase;

/// Следит за прокруткой, начатой системой, и называет срок, когда её пора закрыть.
#[derive(Debug)]
pub(super) struct WheelGesture {
    /// Тишина такой длины значит, что крутить перестали.
    quiet_time: Duration,
    /// Есть только у начатой и ещё не законченной прокрутки.
    closes_at: Option<Instant>,
}

impl WheelGesture {
    pub(super) const fn new(quiet_time: Duration) -> Self {
        Self {
            quiet_time,
            closes_at: None,
        }
    }

    pub(super) fn on_wheel(&mut self, phase: TouchPhase, now: Instant) {
        self.closes_at = match phase {
            TouchPhase::Started => now.checked_add(self.quiet_time),
            // Обычное колесо шлёт только движения: такую прокрутку egui закрывает сам.
            TouchPhase::Moved => self
                .closes_at
                .and_then(|_| now.checked_add(self.quiet_time)),
            TouchPhase::Ended | TouchPhase::Cancelled => None,
        };
    }

    pub(super) const fn closes_at(&self) -> Option<Instant> {
        self.closes_at
    }

    /// Событие конца, если прокрутка затихла. Второй раз его не отдаёт.
    pub(super) fn take_end(&mut self, now: Instant) -> Option<egui::Event> {
        self.closes_at.take_if(|at| *at <= now)?;
        Some(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::Vec2::ZERO,
            phase: egui::TouchPhase::End,
            modifiers: egui::Modifiers::NONE,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Duration = Duration::from_millis(150);

    fn frame(context: &egui::Context, time: f64, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |_| {});
        output.textures_delta.clear();
    }

    /// Без нашего события egui остаётся в прокрутке навсегда.
    #[test]
    fn a_wheel_without_an_end_is_closed_after_silence() {
        let context = egui::Context::default();
        let start = Instant::now();
        let mut gesture = WheelGesture::new(QUIET);
        gesture.on_wheel(TouchPhase::Started, start);
        let begun = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 5.0),
            phase: egui::TouchPhase::Start,
            modifiers: egui::Modifiers::CTRL,
        };
        frame(&context, 0.0, vec![begun]);
        frame(&context, 10.0, Vec::new());
        assert!(context.input(egui::InputState::is_scrolling));

        assert!(gesture.take_end(start + QUIET / 2).is_none());
        let end = gesture.take_end(start + QUIET).expect("прокрутка затихла");
        frame(&context, 11.0, vec![end]);
        assert!(!context.input(egui::InputState::is_scrolling));
        assert!(gesture.take_end(start + QUIET * 2).is_none());
    }

    #[test]
    fn movement_prolongs_only_an_open_gesture() {
        let start = Instant::now();
        let mut gesture = WheelGesture::new(QUIET);
        gesture.on_wheel(TouchPhase::Moved, start);
        assert_eq!(gesture.closes_at(), None);
        gesture.on_wheel(TouchPhase::Started, start);
        gesture.on_wheel(TouchPhase::Moved, start + QUIET / 2);
        assert_eq!(gesture.closes_at(), Some(start + QUIET / 2 + QUIET));
        // Тачпад сам сказал, что пальцы подняли.
        gesture.on_wheel(TouchPhase::Ended, start + QUIET);
        assert_eq!(gesture.closes_at(), None);
    }
}
