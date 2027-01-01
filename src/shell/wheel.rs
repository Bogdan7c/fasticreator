//! Прокрутка доходит до egui целиком: и её конец, о котором Wayland мог не сообщить, и сдвиг, который egui иначе выбросил бы.
//!
//! Тачпад говорит, когда пальцы подняли, а колесо с мелким шагом — нет: winit открывает
//! прокрутку и не закрывает её. egui тогда вечно считает, что колесо крутят: подсказки не
//! появляются, а зажатый при первом шаге Ctrl действует и после отпускания.
//!
//! Сдвиг egui берёт только из движений. Тот, что пришёл вместе с началом, он не читает, а конец стирает всё, что накопилось
//! за этот же кадр. Короткое движение пальцев целиком умещается в кадр, и без [`WheelGesture::whole`] от него не осталось бы ничего.
use std::time::{Duration, Instant};
use winit::event::TouchPhase;

/// Следит за прокруткой, начатой системой, и называет срок, когда её пора закрыть.
#[derive(Debug)]
pub(super) struct WheelGesture {
    /// Тишина такой длины значит, что крутить перестали.
    quiet_time: Duration,
    /// Есть только у начатой и ещё не законченной прокрутки.
    closes_at: Option<Instant>,
    /// Конец прокрутки, чьи движения показывает уже отданный кадр, и всё, что крутили после него.
    for_next_frame: Vec<egui::Event>,
}

impl WheelGesture {
    pub(super) const fn new(quiet_time: Duration) -> Self {
        Self {
            quiet_time,
            closes_at: None,
            for_next_frame: Vec::new(),
        }
    }

    pub(super) fn on_wheel(&mut self, phase: TouchPhase, now: Instant) {
        // Тишина уже кончилась, а сказать о ней не успели: новое движение — это другая прокрутка.
        let ended = self.take_end(now);
        self.for_next_frame.extend(ended);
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

    /// События кадра, из которых egui не потеряет ни одного сдвига.
    ///
    /// Всё повёрнутое за кадр egui понимает одинаково: либо листает, либо, с Ctrl, меняет масштаб. Поэтому в кадре живёт одна прокрутка, а её
    /// конец и то, что крутили уже после него, достаются следующему.
    pub(super) fn whole(&mut self, events: Vec<egui::Event>) -> Vec<egui::Event> {
        let events = std::mem::take(&mut self.for_next_frame)
            .into_iter()
            .chain(events);
        let mut whole = Vec::new();
        let mut has_moved = false;
        for event in events {
            let egui::Event::MouseWheel {
                unit,
                delta,
                phase,
                modifiers,
            } = event
            else {
                whole.push(event);
                continue;
            };
            if !self.for_next_frame.is_empty() {
                self.for_next_frame.push(event);
                continue;
            }
            let wheel = |delta, phase| egui::Event::MouseWheel {
                unit,
                delta,
                phase,
                modifiers,
            };
            let moved = (delta != egui::Vec2::ZERO).then(|| wheel(delta, egui::TouchPhase::Move));
            has_moved |= moved.is_some();
            match phase {
                egui::TouchPhase::Move => whole.push(event),
                egui::TouchPhase::Start => {
                    whole.push(wheel(egui::Vec2::ZERO, phase));
                    whole.extend(moved);
                }
                egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                    whole.extend(moved);
                    let end = wheel(egui::Vec2::ZERO, phase);
                    if has_moved {
                        self.for_next_frame.push(end);
                    } else {
                        whole.push(end);
                    }
                }
            }
        }
        whole
    }

    /// Осталось ли что-то следующему кадру: тогда он нужен, даже если больше ничего не случится.
    pub(super) const fn awaits_frame(&self) -> bool {
        !self.for_next_frame.is_empty()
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

    /// Событие колеса: `down` — на сколько точек вниз.
    fn wheel(phase: egui::TouchPhase, down: f32) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -down),
            phase,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Окно с длинным списком, по которому крутят.
    struct Page {
        context: egui::Context,
        gesture: WheelGesture,
        time: f64,
    }

    impl Page {
        fn new() -> Self {
            let mut page = Self {
                context: egui::Context::default(),
                gesture: WheelGesture::new(QUIET),
                time: 0.0,
            };
            // Список должен узнать, что курсор над ним.
            page.scrolled_by(vec![egui::Event::PointerMoved(egui::pos2(50.0, 50.0))]);
            page.scrolled_by(Vec::new());
            page
        }

        /// Один кадр: где список стоит после него.
        fn scrolled_by(&mut self, events: Vec<egui::Event>) -> f32 {
            self.time += 1.0 / 60.0;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0));
            let input = egui::RawInput {
                time: Some(self.time),
                screen_rect: Some(screen),
                events: self.gesture.whole(events),
                ..Default::default()
            };
            let mut offset = 0.0;
            let mut output = self.context.run_ui(input, |ui| {
                let list = egui::ScrollArea::vertical().animated(false);
                let shown = list.show(ui, |ui| ui.allocate_space(egui::vec2(50.0, 5_000.0)));
                offset = shown.state.offset.y;
            });
            output.textures_delta.clear();
            offset
        }
    }

    #[test]
    fn a_swipe_that_fits_into_one_frame_scrolls_the_page() {
        use egui::TouchPhase::{End, Move, Start};
        let mut page = Page::new();
        page.scrolled_by(vec![wheel(Start, 20.0), wheel(Move, 30.0), wheel(End, 0.0)]);
        assert!(page.gesture.awaits_frame());
        assert_eq!(page.scrolled_by(Vec::new()), 50.0);
        assert!(!page.gesture.awaits_frame());
        assert!(!page.context.input(egui::InputState::is_scrolling));
    }

    #[test]
    fn a_long_swipe_loses_neither_its_first_nor_its_last_step() {
        use egui::TouchPhase::{End, Move, Start};
        let mut page = Page::new();
        page.scrolled_by(vec![wheel(Start, 7.0)]);
        page.scrolled_by(vec![wheel(Move, 11.0)]);
        page.scrolled_by(vec![wheel(Move, 13.0), wheel(End, 0.0)]);
        assert_eq!(page.scrolled_by(Vec::new()), 31.0);
    }

    /// Пальцы подняли и тут же повели снова: вторая прокрутка идёт следующим кадром и не обрывается концом первой.
    #[test]
    fn a_swipe_right_after_another_stays_open() {
        use egui::TouchPhase::{End, Move, Start};
        let mut page = Page::new();
        page.scrolled_by(vec![wheel(Start, 5.0), wheel(End, 0.0), wheel(Start, 6.0)]);
        assert!(page.gesture.awaits_frame());
        page.scrolled_by(Vec::new());
        assert!(!page.gesture.awaits_frame());
        assert!(page.context.input(egui::InputState::is_scrolling));
        page.scrolled_by(vec![wheel(Move, 4.0), wheel(End, 0.0)]);
        assert_eq!(page.scrolled_by(Vec::new()), 15.0);
    }

    /// Масштаб колесом с Ctrl и сразу за ним листание без Ctrl: второе не становится масштабом, и порядок остаётся прежним.
    #[test]
    fn a_wheel_turned_after_the_end_belongs_to_the_next_frame() {
        use egui::TouchPhase::{End, Move, Start};
        let with_ctrl = |phase, down: f32| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -down),
            phase,
            modifiers: egui::Modifiers::CTRL,
        };
        let mut gesture = WheelGesture::new(QUIET);
        let first = gesture.whole(vec![
            with_ctrl(Start, 5.0),
            with_ctrl(End, 0.0),
            egui::Event::PointerGone,
            wheel(Move, 6.0),
        ]);
        let expected = [
            with_ctrl(Start, 0.0),
            with_ctrl(Move, 5.0),
            egui::Event::PointerGone,
        ];
        assert_eq!(first, expected);
        let second = gesture.whole(Vec::new());
        assert_eq!(second, [with_ctrl(End, 0.0), wheel(Move, 6.0)]);
        assert!(!gesture.awaits_frame());
    }

    /// Редактор был занят дольше тишины: прежняя прокрутка закрывается раньше, чем начнётся новая.
    #[test]
    fn movement_after_an_unnoticed_silence_starts_anew() {
        let start = Instant::now();
        let mut gesture = WheelGesture::new(QUIET);
        gesture.on_wheel(TouchPhase::Started, start);
        gesture.on_wheel(TouchPhase::Moved, start + QUIET * 2);
        assert_eq!(gesture.closes_at(), None);
        let moved = wheel(egui::TouchPhase::Move, 9.0);
        let given = gesture.whole(vec![moved.clone()]);
        assert_eq!(given, [wheel(egui::TouchPhase::End, 0.0), moved]);
    }

    /// Мышь с обычным колесом шлёт одни движения, а тишина закрывает прокрутку сразу.
    #[test]
    fn plain_movement_and_a_quiet_end_pass_unchanged() {
        use egui::TouchPhase::{End, Move};
        let mut gesture = WheelGesture::new(QUIET);
        let moved = vec![wheel(Move, 40.0), egui::Event::PointerGone];
        assert_eq!(gesture.whole(moved.clone()), moved);
        assert_eq!(gesture.whole(vec![wheel(End, 0.0)]), [wheel(End, 0.0)]);
        assert!(!gesture.awaits_frame());
    }
}
