//! Правка вырезанного предмета руками: чем правят, какой мазок ведут и какой край тянут.
//!
//! Все места здесь — в долях сторон кадра файла: так мазок не зависит от того, как клип лежит на экране. В документ
//! отсюда не попадает ничего: готовый мазок забирает приложение.
use super::outline_pull::{Pull, Ring};
use crate::model::{
    mask::{FixAction, FixFigure, FixStroke},
    project::PictureSpot,
};

/// Чем правят.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixTool {
    Add,
    Remove,
    Hair,
    /// Край тянут прямо за линию.
    Outline,
}

impl FixTool {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Add => "Add",
            Self::Remove => "Remove",
            Self::Hair => "Hair",
            Self::Outline => "Outline",
        }
    }

    /// Что делает кисть. `None` — это не кисть.
    pub const fn action(self) -> Option<FixAction> {
        match self {
            Self::Add => Some(FixAction::Add),
            Self::Remove => Some(FixAction::Remove),
            Self::Hair => Some(FixAction::Hair),
            Self::Outline => None,
        }
    }
}

/// Прилипнет ли отпущенный край к настоящему краю предмета.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snapping {
    On,
    /// С зажатым Alt линия встаёт ровно туда, куда её привели.
    Off,
}

/// Что видно на этом кадре: обновляет приложение.
#[derive(Debug, Clone, Default)]
pub struct FixScene {
    /// Как кадр файла лежит в кадре проекта. `None` — клипа под курсором времени нет.
    pub spot: Option<PictureSpot>,
    /// Линии вокруг предмета. Пусто — кадр ещё не посчитан.
    pub outline: Vec<Ring>,
    /// Номер правки, на кадре которой стоит плеер.
    pub fix: Option<usize>,
    /// Ближайшие правки до этого кадра и после него.
    pub fixes_around: (Option<usize>, Option<usize>),
    /// Половина ширины кисти в долях высоты кадра файла.
    pub reach: f32,
    /// Как далеко прилипает край, в тех же долях.
    pub snap: f32,
}

#[derive(Debug, Clone, Default)]
pub struct ObjectFixing {
    tool: Option<FixTool>,
    pub scene: FixScene,
    /// Мазок, который ведут.
    path: Vec<[f32; 2]>,
    pull: Option<Pull>,
    done: Vec<FixStroke>,
    /// Мазки, которых на готовой маске ещё не видно.
    pub pending: Vec<FixStroke>,
    /// На сколько шагов крупнее или мельче просят кисть.
    steps: f32,
}

impl ObjectFixing {
    pub const fn tool(&self) -> Option<FixTool> {
        self.tool
    }

    /// Берёт инструмент или, с `None`, кладёт его на место. Начатое бросается.
    pub fn take(&mut self, tool: Option<FixTool>) {
        self.tool = tool;
        self.drop_unfinished();
    }

    pub fn drop_unfinished(&mut self) {
        self.path.clear();
        self.pull = None;
    }

    pub fn path(&self) -> &[[f32; 2]] {
        &self.path
    }

    pub const fn pull(&self) -> Option<&Pull> {
        self.pull.as_ref()
    }

    /// Ведёт кисть дальше. Стоящая на месте рука точек не добавляет.
    pub fn draw(&mut self, at: [f32; 2]) {
        if self.path.last() != Some(&at) {
            self.path.push(at);
        }
    }

    /// Берётся за край. `reach` — как далеко от точки ещё можно взяться. `false` — рядом края нет.
    pub fn grab(&mut self, at: [f32; 2], reach: f32) -> bool {
        self.pull = Pull::grab(&self.scene.outline, at, reach, self.aspect());
        self.pull.is_some()
    }

    pub fn pull_to(&mut self, at: [f32; 2]) {
        let spread = self.scene.reach;
        if let Some(pull) = &mut self.pull {
            pull.lead(at, spread);
        }
    }

    /// Мазок закончен. Отпущенный край становится мазками «добавить» и «убрать» между старой линией и новой.
    pub fn finish(&mut self, snapping: Snapping) {
        if let Some(pull) = self.pull.take() {
            let snap = match snapping {
                Snapping::On => self.scene.snap,
                Snapping::Off => 0.0,
            };
            let figure = FixFigure::Pulled { snap };
            let swept = pull.swept(&self.scene.outline).into_iter();
            self.done.extend(swept.map(|(action, points)| FixStroke {
                action,
                figure,
                points,
            }));
        }
        let points = std::mem::take(&mut self.path);
        if let Some(action) = self.tool.and_then(FixTool::action)
            && !points.is_empty()
        {
            self.done.push(FixStroke {
                action,
                figure: FixFigure::Brush {
                    reach: self.scene.reach,
                },
                points,
            });
        }
    }

    /// Есть то, что рука уже сделала, а исполнитель ещё не забрал: мазки или прокрутка ширины кисти.
    pub fn has_wishes(&self) -> bool {
        !self.done.is_empty() || self.steps != 0.0
    }

    /// Готовые мазки: каждый забирают один раз.
    pub fn take_done(&mut self) -> Vec<FixStroke> {
        std::mem::take(&mut self.done)
    }

    pub const fn resize(&mut self, steps: f32) {
        self.steps += steps;
    }

    pub const fn take_steps(&mut self) -> f32 {
        std::mem::replace(&mut self.steps, 0.0)
    }

    /// Ширина кадра файла, делённая на высоту.
    pub fn aspect(&self) -> f32 {
        let spot = self.scene.spot.as_ref();
        spot.map_or(16.0 / 9.0, PictureSpot::wideness)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixing(tool: FixTool) -> ObjectFixing {
        let mut fixing = ObjectFixing::default();
        fixing.take(Some(tool));
        fixing.scene.reach = 0.05;
        fixing.scene.snap = 0.02;
        // Квадрат посередине.
        fixing.scene.outline = vec![vec![[0.4, 0.3], [0.6, 0.3], [0.6, 0.7], [0.4, 0.7]]];
        fixing
    }

    #[test]
    fn a_brush_leaves_one_stroke_and_a_tap_is_enough() {
        let mut fixing = fixing(FixTool::Hair);
        for x in [0.1, 0.1, 0.2] {
            fixing.draw([x, 0.5]);
        }
        fixing.finish(Snapping::On);
        fixing.draw([0.9, 0.9]);
        fixing.finish(Snapping::On);
        let done = fixing.take_done();
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].points, [[0.1, 0.5], [0.2, 0.5]]);
        assert_eq!(done[0].action, FixAction::Hair);
        assert_eq!(done[0].figure, FixFigure::Brush { reach: 0.05 });
        assert_eq!(fixing.take_done(), vec![]);
        // Отпустили, ничего не начав.
        fixing.finish(Snapping::On);
        assert_eq!(fixing.take_done(), vec![]);
    }

    #[test]
    fn a_pulled_edge_remembers_whether_it_may_snap() {
        for (snapping, snap) in [(Snapping::On, 0.02), (Snapping::Off, 0.0)] {
            let mut fixing = fixing(FixTool::Outline);
            assert!(!fixing.grab([0.1, 0.1], 0.02), "края рядом нет");
            assert!(fixing.grab([0.6, 0.5], 0.02));
            fixing.pull_to([0.7, 0.5]);
            fixing.finish(snapping);
            let done = fixing.take_done();
            assert_eq!(done.len(), 1);
            assert_eq!(done[0].action, FixAction::Add);
            assert_eq!(done[0].figure, FixFigure::Pulled { snap });
        }
    }
}
