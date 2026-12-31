//! Просьбы окна к службам, конца которых ждёт тот, кто просил: чего он хотел и чем это кончилось.
//!
//! Делают работу службы ядра, а ход её показывает общая полоса ([`works_desk`](super::works_desk)). Здесь — только что сказать человеку и что делать дальше.
use super::{
    EditorApp,
    asked_files::{AskedFiles, OtherFile},
    caption_actions::SubtitlesOrder,
};
use crate::session::works::{Look, Ticket};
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
    Files(AskedFiles),
    OtherFile(OtherFile),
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
        for mut asked in std::mem::take(&mut self.asked_works) {
            let Look { state, counted } = self.controller.look_at_work(&asked.work);
            let is_over = state.is_over();
            let is_same_project = asked.project == self.controller.project_turn();
            if let AskedFor::Files(files) = &mut asked.what {
                // Заказа, который не взяли, никто не считал: кончилось в нём всё разом.
                let over = counted.map_or(0, |own| own.over);
                let over = if is_over { files.count() } else { over };
                let states = |count| self.controller.each_work(&asked.work, count);
                let ended = files.newly_over(over, states);
                let place = files.place();
                if !ended.is_empty() {
                    // Работа могла кончиться уже после того, как окно в этом кадре прочитало новости: пусть документ её догонит.
                    self.follow_others();
                }
                for (file, state) in ended {
                    let ending = Ending {
                        state,
                        is_same_project,
                    };
                    self.end_file(place, &file, ending);
                }
            }
            if !is_over {
                self.asked_works.push(asked);
                continue;
            }
            let ending = Ending {
                state,
                is_same_project,
            };
            match asked.what {
                AskedFor::Subtitles(order) => self.end_subtitles(order, ending),
                AskedFor::OtherFile(order) => self.end_other_file(&order, ending),
                // О каждом уже сказано.
                AskedFor::Files(_) => {}
            }
        }
    }
}
