//! Отмена и повтор глазами пользователя: что выделено и что написано после шага истории.

use std::collections::HashSet;

use super::{EditorApp, window_controller::WindowController};
use crate::editor::HistoryOutcome;
use crate::model::difference::DocumentObject;
use crate::model::ids::ClipId;
use crate::model::project::Project;
use crate::ui::notices;
use protocol::Refusal;

impl EditorApp {
    /// Делает шаг по истории и приводит интерфейс в соответствие с вернувшимся документом.
    pub(super) fn step_through_history(
        &mut self,
        step: fn(&mut WindowController) -> Result<HistoryOutcome, Refusal>,
        notice: fn(&HistoryOutcome) -> &'static str,
    ) {
        let outcome = match step(&mut self.controller) {
            Ok(outcome) => outcome,
            Err(error) => return self.state.notify(notices::core_refusal_text(&error)),
        };
        if let HistoryOutcome::Restored(step) = &outcome {
            // Клип или маркер мог исчезнуть: выделение не должно на него показывать.
            self.resync_selection();
            self.resync_marker();
            // Вернувшееся выделено: видно, что вернулось, и с ним сразу можно работать.
            // Шаг мог перейти в другой монтаж: клип, который просто лежал там, не «вернулся».
            let returned: HashSet<_> = step.created().collect();
            let returned: Vec<ClipId> = clips_of(self.controller.document())
                .filter(|clip| returned.contains(&DocumentObject::Clip(*clip)))
                .collect();
            if !returned.is_empty() {
                self.state.set_selection(&returned, false);
            }
        }
        self.state.notify(notice(&outcome));
    }
}

fn clips_of(document: &Project) -> impl Iterator<Item = ClipId> + '_ {
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    clips.map(|clip| clip.id())
}
