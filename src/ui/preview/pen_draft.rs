//! Перо: щелчок ставит точку, протяжка её гнёт, щелчок по первой замыкает путь.
use super::{
    canvas::{HANDLE_SIZE, ViewportTransform},
    guides::Snapped,
};
use crate::widgets::clicks::Clicks as _;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{mask::MaskVector, project::Project, shape::PenPath, time::Time},
    state::{UiState, canvas::ProjectPoint, draw_tool::DrawTool},
};
use egui::{Painter, PointerButton, Pos2, Response, Shape, Stroke, Ui};

pub(super) const HINT: &str =
    "Click: a point · Drag: a curve · First point: close · Enter or double click: finish";
/// Ближе этого, в точках экрана, протяжка — ещё щелчок, а не изгиб.
const BEND_REACH: f32 = 4.0;
/// Полточки проекта глаз на экране не различит.
const FLATNESS: f64 = 0.5;
const DASH: f32 = 5.0;

/// Кадр инструмента: что под рукой и куда рисовать.
pub(super) struct PenStage<'a> {
    pub(super) painter: &'a Painter,
    pub(super) viewport: ViewportTransform,
    pub(super) config: &'a AppConfig,
    pub(super) document: &'a Project,
    /// Когда появится путь, начатый сейчас.
    pub(super) at: Time,
}

impl PenStage<'_> {
    fn screen(&self, place: MaskVector) -> Pos2 {
        let (x, y) = (place.x, place.y);
        self.viewport.project_to_viewport(ProjectPoint { x, y })
    }

    /// `hand` — место указателя в кадре, `snapped` — насколько его тянут направляющие.
    pub(super) fn show(
        &self,
        ui: &Ui,
        response: &Response,
        (hand, snapped): (MaskVector, &Snapped),
        state: &mut UiState,
    ) -> Option<EditorAction> {
        let place = hand.plus(snapped.by);
        let tool = &mut state.draw_tool;
        // Двойной щелчок кончает путь там, где щёлкнули первый раз: второй точки он не ставит.
        if response.was_double_clicked() {
            return self.finish(tool, Ending::Open);
        }
        let pressed = ui.input(|input| input.pointer.button_pressed(PointerButton::Primary));
        if pressed && response.contains_pointer() {
            if self.is_on_first(tool, hand) {
                return self.finish(tool, Ending::Closed);
            }
            // Второе нажатие двойного щелчка приходится на ту же точку.
            if !self.is_on_last(tool, hand) {
                state.place_pen_point(self.at, place);
            }
        }
        let tool = &mut state.draw_tool;
        let is_down = ui.input(|input| input.pointer.primary_down());
        if let Some(pen) = tool.pen_mut() {
            if !is_down {
                pen.release();
            } else if let Some(last) = pen.points().last().map(|point| point.position) {
                let is_pulled = self.screen(last).distance(self.screen(hand)) >= BEND_REACH;
                pen.bend(if is_pulled {
                    hand.minus(last)
                } else {
                    MaskVector::ZERO
                });
            }
        }
        self.paint(tool, place, hand);
        None
    }

    fn is_on_first(&self, tool: &DrawTool, hand: MaskVector) -> bool {
        let Some(pen) = tool.pen().filter(|pen| pen.points().len() > 2) else {
            return false;
        };
        let first = pen.points()[0].position;
        self.screen(first).distance(self.screen(hand)) <= HANDLE_SIZE
    }

    fn is_on_last(&self, tool: &DrawTool, hand: MaskVector) -> bool {
        let last = tool.pen().and_then(|pen| pen.points().last());
        last.is_some_and(|last| {
            self.screen(last.position).distance(self.screen(hand)) <= BEND_REACH
        })
    }

    fn finish(&self, tool: &mut DrawTool, ending: Ending) -> Option<EditorAction> {
        let frame = self.viewport.frame_size();
        let is_closed = ending == Ending::Closed;
        let spec = tool.pen()?.finished(is_closed, frame)?;
        tool.put_away();
        let spec = self.document.fitted_inside(spec);
        Some(EditorAction::Command(EditorCommand::ConnectClip { spec }))
    }

    fn paint(&self, tool: &DrawTool, place: MaskVector, hand: MaskVector) {
        let Some(pen) = tool.pen() else {
            return;
        };
        let theme = &self.config.theme;
        let points = pen.points();
        if let Some(path) = PenPath::new(points.to_vec()) {
            let course = path.course(false, FLATNESS).into_iter();
            let course: Vec<Pos2> = course.map(|place| self.screen(place)).collect();
            for (width, ink) in [(4.0, theme.overlay_bg), (2.0, theme.accent)] {
                let line = Shape::line(course.clone(), Stroke::new(width, ink));
                self.painter.add(line);
            }
        }
        if let Some(last) = points.last() {
            let center = self.screen(last.position);
            if pen.is_bending() {
                let ends = [last.handle_in, last.handle_out];
                let ends = ends.map(|reach| self.screen(last.position.plus(reach)));
                self.painter
                    .line_segment(ends, Stroke::new(1.0, theme.accent));
            } else {
                let next = [center, self.screen(place)];
                let thin = Stroke::new(1.0, theme.overlay_text);
                let dashes = Shape::dashed_line(&next, thin, DASH, DASH);
                self.painter.extend(dashes);
            }
        }
        let closes = self.is_on_first(tool, hand);
        for (index, point) in points.iter().enumerate() {
            let is_marked = closes && index == 0;
            let radius = if is_marked { 6.0 } else { 3.5 };
            let center = self.screen(point.position);
            self.painter
                .circle_filled(center, radius + 1.0, theme.overlay_bg);
            let ink = if is_marked {
                theme.accent
            } else {
                theme.overlay_text
            };
            self.painter.circle_filled(center, radius, ink);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    Open,
    Closed,
}
