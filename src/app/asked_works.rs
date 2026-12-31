//! Просьбы окна к службам, конца которых ждёт тот, кто просил: чего он хотел и чем это кончилось.
//!
//! Делают работу службы ядра, а ход её показывает общая полоса ([`works_desk`](super::works_desk)). Здесь — только что сказать человеку и что делать дальше.
use super::{EditorApp, caption_actions::SubtitlesOrder};
use crate::session::works::Ticket;
use kernel::ProjectTurn;
use protocol::JobState;
use serde::Serialize;

/// Просьба, которая ещё не кончилась.
#[derive(Debug)]
pub(super) struct AskedWork {
    work: Ticket,
    project: ProjectTurn,
    what: AskedFor,
}

/// Чего хотел человек. Каждому — свой стол.
#[derive(Debug)]
pub(super) enum AskedFor {
    Subtitles(SubtitlesOrder),
}

/// Чем кончилась просьба.
#[derive(Debug)]
pub(super) struct Ending {
    pub(super) state: JobState,
    /// Открыт ли ещё тот проект, для которого просили. Сказать, чем кончилось, надо в любом случае, а просить снова или показывать уже нечего.
    pub(super) is_same_project: bool,
}

impl EditorApp {
    pub(super) fn ask_work(&mut self, action: &str, input: &impl Serialize, what: AskedFor) {
        self.asked_works.push(AskedWork {
            work: self.controller.order(action, input),
            project: self.controller.project_turn(),
            what,
        });
    }

    /// Раз в кадр: что кончилось с прошлого раза.
    pub(super) fn follow_asked_works(&mut self) {
        for asked in std::mem::take(&mut self.asked_works) {
            let state = self.controller.work_state(&asked.work);
            if !state.is_over() {
                self.asked_works.push(asked);
                continue;
            }
            let ending = Ending {
                state,
                is_same_project: asked.project == self.controller.project_turn(),
            };
            match asked.what {
                AskedFor::Subtitles(order) => self.end_subtitles(order, ending),
            }
        }
    }
}
