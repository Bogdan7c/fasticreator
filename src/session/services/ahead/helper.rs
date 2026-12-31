//! Помощник кеша под присмотром ряда: когда ему начинать, когда замереть и когда уйти.
//!
//! Правила те же, что у всей работы впрок. Показ важнее: пока он идёт, помощник стоит. Экспорту нужен тот же кодер, и рядом с ним помощника не бывает: его закрывают, а дело
//! начинают заново, когда видео записано. Кодер берут под расписку ([`Coder`]): отдают её, когда процесс вышел, и до этого не начнут ни экспорт, ни другой помощник.
//!
//! [`Coder`]: crate::engine::coder::Coder
use super::nurse::ByTheRow;
use crate::{
    cache_making::{CacheTask, Minder, Stop, Wish},
    engine::{
        helper_channel::{HelperFailure, Skipped},
        helpers::Nurse,
    },
    session::works::underway::{Underway, left},
};
use kernel::reasons;
use protocol::{Refusal, RefusalCode};
use std::time::Duration;

/// Как часто спрашивать, свободен ли кодер: прежний помощник выходит сам, и обычно это мгновение.
const LOOKS_EVERY: Duration = Duration::from_millis(30);

/// Сколько покоя ждать. Показ и экспорт ждут всегда.
#[derive(Clone, Copy)]
pub(super) struct Pace {
    /// Прежде чем занять видеокарту.
    pub before: Duration,
    /// Посреди дела: рука на ползунке снова важнее, пока не успокоится на столько.
    pub during: Duration,
}

impl Pace {
    /// Об этом попросили сейчас.
    pub const ASKED: Self = Self {
        before: Duration::ZERO,
        during: Duration::ZERO,
    };
}

/// Кто следит за помощником: окно говорит человеку, чем тот занят и сколько осталось.
pub(super) trait Watch {
    /// Кодер в руках, и процесс вот-вот начнётся. После экспорта начинают заново.
    fn begins(&self);
    /// Стоит ли он сейчас. Говорят об этом много раз в секунду.
    fn holds(&self, is_held: bool);
}

/// Следить некому.
impl Watch for () {
    fn begins(&self) {}
    fn holds(&self, _: bool) {}
}

/// Чем помощник кончил, если ничего не сломалось.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Done {
    Written,
    /// Писать было нечего или рано.
    Skipped(Skipped),
}

/// Делает дело от начала до конца. Внутренний ответ — чем кончил сам помощник, внешний отказ — ему и не дали: остановили работу или он не завёлся.
pub(super) fn make(
    underway: &Underway<'_>,
    task: &CacheTask,
    pace: Pace,
    watch: &dyn Watch,
    say: &mut dyn FnMut(f32),
) -> Result<Result<Done, HelperFailure>, Refusal> {
    let tools = underway.tools();
    let minder = ByTheRules {
        nurse: ByTheRow(underway),
        pace,
        watch,
    };
    loop {
        if !underway.wait_until_free(pace.before) {
            return Err(left());
        }
        let Some(_coder) = tools.attention.borrow_coder() else {
            underway.step();
            underway.wait_for_news_within(LOOKS_EVERY);
            continue;
        };
        watch.begins();
        match (tools.ahead.making)(task, &minder, say) {
            Ok(()) => return Ok(Ok(Done::Written)),
            Err(Stop::Skipped(why)) => return Ok(Ok(Done::Skipped(why))),
            Err(Stop::Failed(failure)) => return Ok(Err(failure)),
            Err(Stop::NotStarted(why)) => {
                let refusal = Refusal::new(RefusalCode::Failed);
                return Err(refusal
                    .because(reasons::HELPER_NOT_STARTED)
                    .with("why", why));
            }
            // Закрыли ради экспорта: начнут заново, когда он кончится.
            Err(Stop::Cancelled) => {}
        }
    }
}

struct ByTheRules<'a> {
    nurse: ByTheRow<'a>,
    pace: Pace,
    watch: &'a dyn Watch,
}

impl Minder for ByTheRules<'_> {
    fn nurse(&self) -> &dyn Nurse {
        &self.nurse
    }

    fn wish(&self) -> Wish {
        let underway = self.nurse.0;
        let attention = &underway.tools().attention;
        if !self.nurse.keeps_waiting() || attention.is_exporting() {
            return Wish::Leave;
        }
        let is_held = attention.eyes_wait() || attention.calm_in(self.pace.during).is_some();
        self.watch.holds(is_held);
        if is_held { Wish::Hold } else { Wish::Go }
    }

    /// Помощник уже стоит, и пока глаза ждут, стоит и работа: заказчик видит паузу. О конце показа и о начале экспорта позвонят. А покой наступает сам, и смотрят на него
    /// чаще: рука отпускает ползунок на мгновения.
    fn rests(&self) {
        let underway = self.nurse.0;
        if underway.tools().attention.eyes_wait() {
            // Чем кончилось ожидание, спросят следом.
            let _ = underway.wait_for_eyes();
        } else {
            underway.wait_for_news_within(LOOKS_EVERY);
        }
    }
}
