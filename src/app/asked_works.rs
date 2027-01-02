//! Просьбы окна к службам, конца которых ждёт тот, кто просил: чего он хотел и чем это кончилось.
//!
//! Делают работу службы ядра, а ход её показывает общая полоса ([`works_desk`](super::works_desk)). Здесь — только что сказать человеку и что делать дальше.
use super::{
    EditorApp,
    asked_files::{AskedFiles, OtherFile},
    caption_actions::SubtitlesOrder,
};
use crate::session::{services::media::unfinished::ShownVoice, works::Ticket};
use kernel::ProjectTurn;
use protocol::JobState;
use serde::Serialize;
use std::path::PathBuf;

/// Просьба, которая ещё не кончилась.
#[derive(Debug)]
pub(super) struct AskedWork {
    pub(super) work: Ticket,
    project: ProjectTurn,
    pub(super) what: AskedFor,
}

/// Чего хотел человек. Каждому — свой стол.
#[derive(Debug)]
pub(super) enum AskedFor {
    Subtitles(SubtitlesOrder),
    /// Места на диске.
    Room,
    Files(AskedFiles),
    OtherFile(OtherFile),
    /// Незаконченных записей голоса.
    UnfinishedVoices,
    /// Вернуть одну из них.
    RestoredVoice(RestoredVoice),
    /// Ввезти возвращённую: вот эту. О самом ввозе говорит [`Self::Files`], а здесь помнят, что у записи ещё нет проекта.
    LandingVoice(ShownVoice),
    /// Отложить возвращённую для проекта, который уже закрыли.
    VoiceSetAside,
    /// Убрать её в корзину.
    DiscardedVoice,
}

/// Запись голоса, которую возвращают.
#[derive(Debug)]
pub(super) struct RestoredVoice {
    /// Где она лежала, когда о ней спросили.
    pub(super) found: PathBuf,
    /// Просьба ввезти её следом.
    pub(super) import: Ticket,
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
        let work = self.controller.order(action, input);
        self.await_work(work, what);
    }

    /// Дальше за этой просьбой смотрят здесь.
    pub(super) fn await_work(&mut self, work: Ticket, what: AskedFor) {
        self.asked_works.push(AskedWork {
            work,
            project: self.controller.project_turn(),
            what,
        });
    }

    /// Раз в кадр: что кончилось с прошлого раза.
    pub(super) fn follow_asked_works(&mut self) {
        for mut asked in std::mem::take(&mut self.asked_works) {
            let state = self.controller.work_state(&asked.work);
            let mut is_over = state.is_over();
            let is_same_project = asked.project == self.controller.project_turn();
            if let AskedFor::Files(files) = &mut asked.what {
                let left = files.left(is_over).into_iter();
                let states = left.map(|at| (at, self.controller.look_at_nth_work(&asked.work, at)));
                let states: Vec<_> = states.collect();
                if states.iter().any(|(_, state)| state.is_over()) {
                    // Работа могла кончиться уже после того, как окно в этом кадре прочитало новости: пусть документ её догонит.
                    self.follow_others();
                }
                for (at, state) in states {
                    let ending = Ending {
                        state,
                        is_same_project,
                    };
                    self.follow_file(files, at, ending);
                }
                // Взгляд на файл мог разойтись со взглядом на всю просьбу: между ними пришла новость, и «готово» о файле
                // отложено до следующего кадра. Забыть просьбу раньше, чем сказано о каждом, значит оставить карточку навсегда.
                is_over &= files.is_all_told();
            }
            if !is_over {
                self.asked_works.push(asked);
                continue;
            }
            let is_done_here = is_same_project && matches!(state, JobState::Done { .. });
            let ending = Ending {
                state,
                is_same_project,
            };
            match asked.what {
                AskedFor::Subtitles(order) => self.end_subtitles(order, ending),
                AskedFor::OtherFile(order) => self.end_other_file(&order, ending),
                AskedFor::LandingVoice(voice) if is_done_here => self.voice_has_landed(&voice),
                // О каждом уже сказано.
                AskedFor::Files(_) | AskedFor::LandingVoice(_) => {}
                AskedFor::Room => self.end_clearing(ending.state),
                AskedFor::UnfinishedVoices => self.end_voice_search(ending),
                AskedFor::RestoredVoice(voice) => self.end_voice_restoring(voice, ending),
                AskedFor::VoiceSetAside => self.end_voice_setting_aside(&ending),
                AskedFor::DiscardedVoice => self.end_voice_discarding(&ending),
            }
        }
    }
}
