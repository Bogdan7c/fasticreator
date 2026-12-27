//! Звук составного клипа: его монтаж сводится своей стопкой читателей, а дальше идёт тем же
//! путём, что и звук файла, — поэтому скорость, обратный ход и эффекты действуют одинаково.
use super::{Faults, Scene, Stack, layers::Ceiling, on_card::Urgency};
use crate::{
    decode::plain_sound::PlainSound,
    error::{EngineError, Result},
    timeline::{AudioFormat, Timeline},
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Вложенный монтаж, который сейчас звучит. Общий у сведения и у читателя: содержимое могут
/// поправить, пока читатель стоит посреди него.
#[derive(Clone)]
pub(super) struct Desk(Rc<RefCell<State>>);

struct State {
    timeline: Arc<Timeline>,
    faults: Faults,
    urgency: Urgency,
    /// Следующий кусок не продолжает прошлый: читателю пора забыть прежнее звучание.
    starts_over: bool,
}

impl Desk {
    pub(super) fn new(timeline: Arc<Timeline>, urgency: Urgency) -> Self {
        Self(Rc::new(RefCell::new(State {
            timeline,
            faults: Faults::default(),
            urgency,
            starts_over: false,
        })))
    }

    /// Подменяет содержимое свежим. Отвечает, изменилось ли оно: тогда прочитанное вперёд
    /// уже устарело.
    pub(super) fn show(&self, timeline: &Arc<Timeline>) -> bool {
        let mut state = self.0.borrow_mut();
        let changed = !Arc::ptr_eq(&state.timeline, timeline);
        if changed {
            state.timeline = timeline.clone();
            state.faults.broken.clear();
        }
        changed
    }

    /// Просит забыть прежнее звучание. Стопка дорожек живёт в читателе, а он узнает об этом,
    /// когда его спросят о звуке.
    pub(super) fn start_over(&self) {
        self.0.borrow_mut().starts_over = true;
    }

    /// Сбои внутри, о которых ещё не говорили.
    pub(super) fn take_errors(&self) -> Vec<EngineError> {
        let fresh = std::mem::take(&mut self.0.borrow_mut().faults.fresh);
        fresh.into_iter().map(|issue| issue.error).collect()
    }

    pub(super) fn sound(&self, format: AudioFormat) -> Box<dyn PlainSound> {
        Box::new(NestedSound {
            desk: self.clone(),
            stack: Stack::default(),
            format,
        })
    }
}

struct NestedSound {
    desk: Desk,
    stack: Stack,
    format: AudioFormat,
}

impl PlainSound for NestedSound {
    fn format(&self) -> AudioFormat {
        self.format
    }

    fn read_at(&mut self, at: i64, target: &mut [f32]) -> Result<()> {
        // Монтаж не бывает вложен сам в себя, поэтому внутри этот стол никто не займёт.
        let mut state = self.desk.0.borrow_mut();
        if std::mem::take(&mut state.starts_over) {
            self.stack.start_over();
        }
        let State {
            timeline,
            faults,
            urgency,
            ..
        } = &mut *state;
        let scene = Scene {
            timeline,
            format: self.format,
            // После правки внутри содержимое перечитывается заново, и переходить не от чего.
            edge: 0,
            urgency: *urgency,
        };
        self.stack.render(scene, Ceiling::Open, at, target, faults);
        Ok(())
    }

    fn length(&self) -> i64 {
        let duration = self.desk.0.borrow().timeline.duration;
        duration.to_samples(self.format.sample_rate)
    }
}
