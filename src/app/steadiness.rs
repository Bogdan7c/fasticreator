//! Стабилизация глазами окна: какие пути камеры взять для картинки, о чём просит то, что под рукой, и что сказать о выделенном клипе.
//!
//! Считает пути служба [`stabilize.study`](crate::session::services::objects::steady::study), и чаще всего сама. Готовые знает документ.
use super::{EditorApp, window_controller::SeenVersion};
use crate::{
    engine::steady_making::{PrintedAsk, SteadyAsk},
    model::{ids::ClipId, project::Project},
    session::services::objects::steady::SteadyState,
    state::steadiness::{Holding, SteadyView},
    ui::notices,
};

/// Просьба выделенного клипа. Кадр окна рисуют десятки раз в секунду, а собирать её дорого: у предмета, который держат, в неё входит весь его путь. Поэтому помнят её, пока не
/// сменились ни документ, ни выделение.
#[derive(Default)]
pub(super) struct SelectedSteady(Option<(SeenVersion, ClipId, Option<PrintedAsk>)>);

impl SelectedSteady {
    /// `None` — стабилизации у клипа нет или считать нечего.
    fn of(&mut self, document: &Project, version: SeenVersion, clip: ClipId) -> Option<PrintedAsk> {
        if let Some((seen, own, ask)) = &self.0
            && (*seen, *own) == (version, clip)
        {
            return ask.clone();
        }
        let order = document.steady_order_of(clip);
        let ask = order.and_then(|order| SteadyAsk::of(document, &order));
        let ask = ask.map(PrintedAsk::from);
        self.0 = Some((version, clip, ask.clone()));
        ask
    }
}

impl EditorApp {
    /// О чём просит выделенный клип.
    pub(super) fn selected_steady(&mut self) -> Option<PrintedAsk> {
        let document = self.controller.document();
        let clip = document.sole_subject(self.state.selection().clips())?.id();
        let version = self.controller.seen_version();
        self.playback.selected_steady.of(document, version, clip)
    }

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
        let ask = self.selected_steady();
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
