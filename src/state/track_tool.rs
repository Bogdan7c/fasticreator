//! Инструмент слежения: рамка, которую рисуют на кадре, идущие поиски и предмет, чей путь видно.
//!
//! В документ отсюда не попадает ничего: предмет появляется там, когда поиск закончен.
use super::surface_search::SurfaceSearch;
use crate::model::{
    ids::{ClipId, ObjectId},
    mask::MaskVector,
    project::{DrawnBox, Follower, TrackFor},
    time::Time,
    tracking::{Corners, MotionPath, Outline, Pose},
};

/// Что с поиском сейчас.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SearchStage {
    /// Ищут. Готовая доля, от нуля до единицы.
    Looking(f32),
    /// Видео на месте прежнего оказалось другим: рамку обводили не на нём, и искать ли её здесь, решает человек.
    OtherVideo,
}

/// Поиск глазами панелей.
#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    /// По этому номеру поиск отменяют.
    pub number: u64,
    pub subject: TrackFor,
    /// Клип, на котором обвели предмет.
    pub clip: ClipId,
    pub name: String,
    pub outline: Outline,
    pub stage: SearchStage,
    /// Что уже найдено. `None` — ещё ни одного кадра.
    pub path: Option<MotionPath>,
    /// Предмет документа, чей путь чинят. `None` — ищут новый.
    pub repairs: Option<ObjectId>,
    /// Предмет выбрали щелчком по поверхности: найдётся — и то, ради чего искали, ляжет на неё.
    pub is_laying: bool,
}

/// За что держат рамку, которую поправляют.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxGrip {
    pub part: BoxPart,
    /// Где её взяли и где она тогда стояла, в пикселях проекта от середины кадра.
    pub from: MaskVector,
    pub pose: Pose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxPart {
    Body,
    Corner,
}

/// За что держат поверхность предмета.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceGrip {
    pub part: SurfacePart,
    /// Где её взяли и где тогда стояли углы, в пикселях проекта от середины кадра.
    pub from: MaskVector,
    pub corners: Corners,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfacePart {
    Whole,
    /// Номер угла по часовой стрелке от левого верхнего.
    Corner(usize),
}

/// Углы поверхности открытого предмета ставят на картинку. Сами они сразу в документе.
#[derive(Debug, Clone, Default)]
struct Fitting {
    grip: Option<SurfaceGrip>,
    /// Насколько отошли от кадра, чтобы видеть все углы, и на каком кадре это решили.
    view: Option<(StepBack, f32)>,
}

/// Для чего отходят от кадра. Пока это не сменилось, картинка обратно не приближается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepBack {
    /// Монтаж стоит на этом кадре.
    Still(Time),
    /// Монтаж играет: на каждом кадре углы в другом месте, и картинка «дышала» бы.
    Playing,
}

/// Поправка рамки открытого предмета. В документ она не попадает: это место, откуда искать.
#[derive(Debug, Clone, Default)]
struct Fixing {
    /// Рамка и момент монтажа, в который её поставили. На другом кадре она ничего не значит.
    moved: Option<(Time, Pose)>,
    grip: Option<BoxGrip>,
}

/// Нейросеть, которая помогает искать, глазами панели.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum NetworkView {
    /// Говорить не о чем: она на месте или её выключили.
    #[default]
    Settled,
    Missing {
        /// Сколько осталось скачать.
        bytes: u64,
        /// Часть уже скачана.
        is_partial: bool,
        /// Чем кончилась прошлая попытка.
        failure: Option<String>,
    },
    Downloading {
        done: u64,
        total: u64,
    },
}

/// Готово ли то, что закрывает выделенный клип.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum VeilView {
    /// Говорить не о чем: всё готово или клип об этом не просил.
    #[default]
    Settled,
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct TrackTool {
    /// Для чего сейчас рисуют рамку.
    subject: Option<TrackFor>,
    /// Угол, с которого её начали, в пикселях проекта от середины кадра.
    corner: Option<MaskVector>,
    /// Готовая рамка, которую ещё не забрало приложение.
    drawn: Option<(TrackFor, DrawnBox)>,
    /// Предмет, чьи рамка и путь видны на кадре.
    open: Option<ObjectId>,
    /// Рамку открытого предмета поправляют.
    fixing: Option<Fixing>,
    /// Показывают, где его поверхность. С поправкой рамки одновременно не бывает.
    fitting: Option<Fitting>,
    /// Поверхности под рукой: их ищут и когда рисуют рамку, и когда ставят углы.
    pub surfaces: SurfaceSearch,
    pub searches: Vec<Search>,
    pub network: NetworkView,
    pub veil: VeilView,
}

impl TrackTool {
    pub const fn subject(&self) -> Option<TrackFor> {
        self.subject
    }

    pub const fn is_drawing(&self) -> bool {
        self.subject.is_some()
    }

    pub fn draw(&mut self, subject: TrackFor) {
        self.surfaces = SurfaceSearch::default();
        self.subject = Some(subject);
        self.corner = None;
        self.fixing = None;
        self.fitting = None;
    }

    /// Клип, картинку которого сейчас прячут: его кладут на поверхность, и пока её выбирают и ищут,
    /// он бы сам её закрывал. Спрятанный клип не берут и мышью: рамки и ручек у него нет.
    pub fn covering_clip(&self) -> Option<ClipId> {
        let is_going = |search: &&Search| matches!(search.stage, SearchStage::Looking(_));
        let searches = self.searches.iter().filter(is_going);
        let mut laying = searches.filter(|search| search.is_laying);
        let laid = self.subject.or_else(|| Some(laying.next()?.subject));
        match laid.and_then(TrackFor::follower) {
            Some(Follower::Clip(clip)) => Some(clip),
            // Маску и предмет для стабилизации обводят на картинке самого клипа, а линия предмету
            // не помеха: видно, какой её конец он поведёт.
            Some(Follower::Mask { .. } | Follower::LineEnd { .. } | Follower::Frame(_)) | None => {
                None
            }
        }
    }

    /// Убирает инструмент с кадра. Идущие поиски продолжаются.
    pub fn close(&mut self) {
        self.surfaces = SurfaceSearch::default();
        self.subject = None;
        self.corner = None;
    }

    pub const fn corner(&self) -> Option<MaskVector> {
        self.corner
    }

    pub const fn press(&mut self, corner: MaskVector) {
        self.corner = Some(corner);
    }

    /// Рамку отпустили слишком маленькой: это был щелчок, рисуют заново.
    pub const fn drop_corner(&mut self) {
        self.corner = None;
    }

    /// Рамка готова: дальше ищет приложение.
    pub fn finish(&mut self, drawn: DrawnBox) {
        self.drawn = self.subject.map(|subject| (subject, drawn));
        self.close();
    }

    pub fn take_drawn(&mut self) -> Option<(TrackFor, DrawnBox)> {
        self.drawn.take()
    }

    pub const fn open_object(&self) -> Option<ObjectId> {
        self.open
    }

    pub(super) fn open(&mut self, object: ObjectId) {
        self.open = Some(object);
        self.fixing = None;
        self.fitting = None;
    }

    pub fn close_object(&mut self) {
        self.open = None;
        self.fixing = None;
        self.fitting = None;
    }

    /// Открывает предмет и даёт поправить его рамку.
    pub(super) fn fix(&mut self, object: ObjectId) {
        if self.fixed_object() != Some(object) {
            self.close();
            self.open(object);
            self.fixing = Some(Fixing::default());
        }
    }

    /// Рамка встала на место. Путь остаётся на виду.
    pub const fn stop_fixing(&mut self) {
        self.fixing = None;
    }

    /// Предмет, чью рамку поправляют.
    pub const fn fixed_object(&self) -> Option<ObjectId> {
        match &self.fixing {
            Some(_) => self.open,
            None => None,
        }
    }

    /// Открывает предмет и даёт поставить углы его поверхности.
    pub(super) fn fit(&mut self, object: ObjectId) {
        if self.fitted_object() != Some(object) {
            self.close();
            self.open(object);
            self.fitting = Some(Fitting::default());
        }
    }

    pub fn stop_fitting(&mut self) {
        self.surfaces = SurfaceSearch::default();
        self.fitting = None;
    }

    /// Предмет, чью поверхность показывают.
    pub const fn fitted_object(&self) -> Option<ObjectId> {
        match &self.fitting {
            Some(_) => self.open,
            None => None,
        }
    }

    pub const fn hold_surface(&mut self, grip: Option<SurfaceGrip>) {
        if let Some(fitting) = &mut self.fitting {
            fitting.grip = grip;
        }
    }

    /// Во сколько раз уменьшить кадр, чтобы все углы были под рукой. `needed` — сколько нужно
    /// нынешним углам.
    ///
    /// На одном кадре и на ходу картинка только отходит и обратно не прыгает: углы ставят по очереди, и
    /// следующий должен остаться там, где его видели. Пока угол держат, она стоит на месте.
    pub fn step_back(&mut self, at: StepBack, needed: f32) -> f32 {
        let Some(fitting) = &mut self.fitting else {
            return 1.0;
        };
        let share = match fitting.view {
            Some((_, share)) if fitting.grip.is_some() => share,
            Some((known, share)) if known == at => share.min(needed),
            _ => needed,
        };
        fitting.view = Some((at, share));
        share
    }

    pub fn held_surface(&self) -> Option<SurfaceGrip> {
        self.fitting.as_ref()?.grip
    }

    pub fn move_box(&mut self, at: Time, pose: Pose) {
        if let Some(fixing) = &mut self.fixing {
            fixing.moved = Some((at, pose));
        }
    }

    /// Поправка починке больше не нужна: дальше рамка стоит там, где её нашли.
    pub const fn forget_moved_box(&mut self) {
        if let Some(fixing) = &mut self.fixing {
            fixing.moved = None;
        }
    }

    /// Рамка, поставленная рукой, и момент монтажа, в который её поставили.
    pub fn moved_anywhere(&self) -> Option<(Time, Pose)> {
        self.fixing.as_ref()?.moved
    }

    /// Куда поставили рамку на кадре `at`.
    pub fn moved_box(&self, at: Time) -> Option<Pose> {
        let (moved_at, pose) = self.fixing.as_ref()?.moved?;
        (moved_at == at).then_some(pose)
    }

    pub const fn hold_box(&mut self, grip: Option<BoxGrip>) {
        if let Some(fixing) = &mut self.fixing {
            fixing.grip = grip;
        }
    }

    pub fn held_box(&self) -> Option<BoxGrip> {
        self.fixing.as_ref()?.grip
    }

    pub fn is_repairing(&self, object: ObjectId) -> bool {
        self.searches.iter().any(|it| it.repairs == Some(object))
    }

    /// Поиски на клипе `clip` или для него.
    pub fn searches_on(&self, clip: ClipId) -> impl Iterator<Item = &Search> {
        let concerns = move |it: &&Search| it.clip == clip || it.subject.clip() == clip;
        self.searches.iter().filter(concerns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_box_belongs_to_its_frame_and_to_the_fixing() {
        let mut tool = TrackTool::default();
        let object = ObjectId::from_value(3);
        let (here, there) = (Time::ZERO, Time::from_ticks(5));
        let pose = Pose {
            place: MaskVector::new(4.0, 2.0),
            scale: 1.0,
            rotation: 0.0,
        };
        tool.open(object);
        tool.move_box(here, pose);
        assert_eq!(tool.moved_box(here), None, "рамку ещё не поправляют");
        tool.fix(object);
        tool.move_box(here, pose);
        tool.fix(object);
        assert_eq!(tool.moved_box(here), Some(pose));
        assert_eq!(tool.moved_box(there), None);
        tool.draw(TrackFor::Clip(ClipId::from_value(1)));
        assert_eq!(tool.fixed_object(), None);
        assert_eq!(tool.open_object(), Some(object));
    }

    #[test]
    fn one_hand_works_on_the_object_at_a_time() {
        let mut tool = TrackTool::default();
        let object = ObjectId::from_value(3);
        tool.fix(object);
        tool.fit(object);
        assert_eq!(
            (tool.fixed_object(), tool.fitted_object()),
            (None, Some(object))
        );
        let grip = SurfaceGrip {
            part: SurfacePart::Whole,
            from: MaskVector::ZERO,
            corners: Corners([MaskVector::ZERO; 4]),
        };
        tool.hold_surface(Some(grip));
        tool.fit(object);
        assert_eq!(
            tool.held_surface(),
            Some(grip),
            "та же просьба ничего не сбрасывает"
        );
        tool.fix(object);
        assert_eq!((tool.fitted_object(), tool.held_surface()), (None, None));
        tool.fit(object);
        tool.stop_fitting();
        assert_eq!(
            (tool.fitted_object(), tool.open_object()),
            (None, Some(object))
        );
    }

    #[test]
    fn the_picture_does_not_jump_while_corners_are_set() {
        let still = |ticks| StepBack::Still(Time::from_ticks(ticks));
        let (first, second) = (still(0), still(1000));
        let mut tool = TrackTool::default();
        assert_eq!(tool.step_back(first, 0.5), 1.0, "углов не ставят");
        tool.fit(ObjectId::from_value(1));
        assert_eq!(tool.step_back(first, 0.5), 0.5);
        assert_eq!(tool.step_back(first, 0.9), 0.5, "обратно не прыгает");
        let from = MaskVector::new(0.0, 0.0);
        tool.hold_surface(Some(SurfaceGrip {
            part: SurfacePart::Whole,
            from,
            corners: Corners([from; 4]),
        }));
        assert_eq!(tool.step_back(first, 0.4), 0.5, "угол в руке");
        tool.hold_surface(None);
        assert_eq!(tool.step_back(first, 0.4), 0.4);
        assert_eq!(
            tool.step_back(second, 1.0),
            1.0,
            "на другом кадре всё видно"
        );
        assert_eq!(tool.step_back(StepBack::Playing, 0.6), 0.6);
        assert_eq!(tool.step_back(StepBack::Playing, 1.0), 0.6, "на ходу тоже");
    }

    #[test]
    fn a_finished_box_is_given_once() {
        let mut tool = TrackTool::default();
        let clip = ClipId::from_value(1);
        let drawn = DrawnBox {
            center: MaskVector::ZERO,
            size: MaskVector::new(10.0, 10.0),
        };
        tool.finish(drawn);
        assert_eq!(tool.take_drawn(), None, "никто не просил рисовать");
        tool.draw(TrackFor::Clip(clip));
        tool.press(MaskVector::ZERO);
        tool.finish(drawn);
        assert!(!tool.is_drawing() && tool.corner().is_none());
        assert_eq!(tool.take_drawn(), Some((TrackFor::Clip(clip), drawn)));
        assert_eq!(tool.take_drawn(), None);
    }
}
