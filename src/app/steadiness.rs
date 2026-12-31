//! Стабилизация глазами окна: какие пути камеры взять для картинки, о чём просит то, что под рукой, и что сказать о выделенном клипе.
//!
//! Считает пути служба [`stabilize.study`](crate::session::services::objects::steady::study), и чаще всего сама. Готовые знает документ.
use super::EditorApp;
use crate::{
    engine::steady_making::SteadyAsk,
    session::services::objects::steady::SteadyState,
    state::steadiness::{Holding, SteadyView},
    ui::notices,
};

impl EditorApp {
    /// Собирает картинку по путям, которые документ уже знает, и рассказывает службе о просьбе под рукой: пока ползунок ведут, в подтверждённом документе её нет, а показать
    /// ответ надо сразу.
    pub(super) fn follow_steady_paths(&mut self) {
        let document = self.controller.document();
        let version = self.controller.seen_version();
        let knowledge = self.controller.knowledge();
        let Some(asks) = self.playback.take_steady(document, version, knowledge) else {
            return;
        };
        let in_hand = if self.controller.gesture_active() {
            asks
        } else {
            Vec::new()
        };
        let steady = self.engine_ports.objects().steady();
        if steady.holds(self.controller.project_turn(), in_hand) {
            self.engine_ports.afresh().ask_again();
        }
    }

    /// Обновляет сведения о выделенном клипе: о других в окне не говорится.
    pub(super) fn follow_steadiness(&mut self) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let order = selected.and_then(|clip| document.steady_order_of(clip.id()));
        let ask = order.and_then(|order| SteadyAsk::of(document, &order));
        let knowledge = self.controller.knowledge();
        let steady = self.engine_ports.objects().steady();
        let state = ask.map(|ask| steady.state_of(&ask, knowledge));
        self.state.steady = match state {
            None => SteadyView::Absent,
            Some(SteadyState::Queued) => SteadyView::Working(0.0),
            Some(SteadyState::Working(share)) => SteadyView::Working(share),
            Some(SteadyState::Ready(path)) => SteadyView::Ready {
                zoom: path.zoom() as f32,
                holding: Holding::of(path.hold_zoom()),
                unseen: (path.unseen() * 100.0).round() as f32,
            },
            Some(SteadyState::Failed(error)) => {
                SteadyView::Failed(notices::steady_error_text(&error))
            }
        };
    }
}

#[cfg(test)]
#[path = "steadiness_tests.rs"]
pub(in crate::app) mod tests;
