//! Конец работы полок: новых просьб от чужих не берут, а начатое и то, о чём успело попросить окно, доделывают, но диска ждут не дольше
//! срока.
use super::ShelvesHome;
use crate::{
    ending::{DISK_ANSWERS_WITHIN, HURRIED_PLACE_ANSWERS_WITHIN},
    session::project::in_time,
    terminal::say,
};
use std::{sync::PoisonError, time::Instant};

impl ShelvesHome {
    /// С этого мига чужим программам отвечают отказом: положить их вещь на полку уже некому.
    pub fn stop_accepting(&self) {
        self.known().is_ending = true;
    }

    /// Программа остаётся: человек передумал или его работе не нашлось места.
    pub fn accept_again(&self) {
        self.known().is_ending = false;
    }

    /// Доделывает всё, за что взялись. Зовут, когда окна на экране уже нет, а проект записан. `false` — не вышло.
    pub fn finish(&self, is_hurried: &dyn Fn() -> bool) -> bool {
        // Ответ, за которым окно не успело прийти, — тоже дело: в нём может быть отказ, и сказать о нём больше некому.
        let is_idle = {
            let known = self.known();
            known.asked.is_empty() && known.at_work == 0 && known.answers.is_empty()
        };
        if is_idle {
            return true;
        }
        let began = Instant::now();
        let is_over = || {
            began.elapsed()
                >= match is_hurried() {
                    true => HURRIED_PLACE_ANSWERS_WITHIN,
                    false => DISK_ANSWERS_WITHIN,
                }
        };
        let home = self.clone();
        let done = in_time(&is_over, move || home.do_the_last());
        match done {
            None => {
                say(format_args!(
                    "The disk did not answer in time. The program is closing, so what was being put on your shelves may be lost."
                ));
                false
            }
            Some(failed) => failed == 0,
        }
    }

    /// Исполняет последние просьбы окна и ждёт тех, кто уже взялся. Отдаёт, сколько не вышло: показать отказ человеку уже негде.
    fn do_the_last(&self) -> usize {
        self.do_asked();
        let mut known = self.known();
        while known.at_work > 0 || !known.asked.is_empty() {
            known = self
                .0
                .bell
                .wait(known)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let answers = std::mem::take(&mut known.answers);
        drop(known);
        let mut failed = 0;
        for (_, answer) in answers {
            // Шрифт без копии на диске окно ещё показало бы, а после закрытия его нет.
            let failure = match answer {
                Ok(done) => self.unkept(&done),
                Err(why) => Some(why),
            };
            if let Some(why) = failure {
                failed += 1;
                say(format_args!(
                    "{} The program is closing, so it is not on your shelves.",
                    crate::shelves::words::not_done(&why)
                ));
            }
        }
        failed
    }
}
