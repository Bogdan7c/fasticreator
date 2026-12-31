//! Помощник кеша под присмотром ряда: когда ему начинать, когда замереть и когда уйти.
//!
//! Правила те же, что у всей работы впрок. Показ важнее: пока он идёт, помощник стоит. Экспорту нужен тот же кодер, и рядом с ним помощника не бывает: его закрывают, а дело
//! начинают заново, когда видео записано. Кодер берут под расписку ([`Coder`]): отдают её, когда процесс вышел, и до этого не начнут ни экспорт, ни другой помощник.
//!
//! [`Coder`]: crate::engine::coder::Coder
use super::nurse::ByTheRow;
use crate::{
    cache_making::{CacheTask, Minder, Stop, Wish},
    engine::{helper_channel::HelperFailure, helpers::Nurse},
    session::works::underway::{Underway, left},
};
use kernel::reasons;
use protocol::{Refusal, RefusalCode};
use std::time::Duration;

/// Как часто спрашивать, свободен ли кодер: прежний помощник выходит сам, и обычно это мгновение.
const LOOKS_EVERY: Duration = Duration::from_millis(30);

/// Делает от начала до конца то, о чём попросили сейчас: ждут только показ и экспорт. Внутренний ответ — чем кончил сам помощник, внешний отказ — ему и не дали: остановили работу или он не завёлся.
pub(super) fn make(
    underway: &Underway<'_>,
    task: &CacheTask,
    say: &mut dyn FnMut(f32),
) -> Result<Result<(), HelperFailure>, Refusal> {
    let tools = underway.tools();
    let minder = ByTheRules(ByTheRow(underway));
    loop {
        if !underway.wait_until_free(Duration::ZERO) {
            return Err(left());
        }
        let Some(_coder) = tools.attention.borrow_coder() else {
            underway.step();
            underway.wait_for_news_within(LOOKS_EVERY);
            continue;
        };
        match (tools.ahead.making)(task, &minder, say) {
            Ok(()) => return Ok(Ok(())),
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

struct ByTheRules<'a>(ByTheRow<'a>);

impl Minder for ByTheRules<'_> {
    fn nurse(&self) -> &dyn Nurse {
        &self.0
    }

    fn wish(&self) -> Wish {
        let underway = self.0.0;
        let attention = &underway.tools().attention;
        if !self.0.keeps_waiting() || attention.is_exporting() {
            Wish::Leave
        } else if attention.eyes_wait() {
            Wish::Hold
        } else {
            Wish::Go
        }
    }

    /// Помощник уже стоит, и пока глаза ждут, стоит и работа: заказчик видит паузу. О конце показа и о начале экспорта позвонят.
    fn rests(&self) {
        let underway = self.0.0;
        if underway.tools().attention.eyes_wait() {
            // Чем кончилось ожидание, спросят следом.
            let _ = underway.wait_for_eyes();
        }
    }
}
