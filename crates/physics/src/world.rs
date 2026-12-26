//! Записи, которыми процессор задаёт мир, а видеокарта отвечает.
use bytemuck::{Pod, Zeroable};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Больше сил на шаг не читают. То же число — в `solids.wgsl`.
pub const MOST_FORCES: usize = 32;

/// Тело мира.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Номер формы.
    pub form: usize,
    /// Чья это часть: буквы одного титра — один клип. По нему решают, кто сквозь кого проходит.
    pub clip: usize,
}

/// Погода одного шага. Длины — в единицах расчёта, время — в секундах.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub gravity: [f32; 2],
    pub wind: [f32; 2],
    /// Насколько воздух тормозит тело с площадью в одну единицу, долей скорости в секунду.
    pub drag: f32,
    pub edges: Edges,
    pub forces: Vec<Force>,
    /// Мир изменился: спящие тела должны заметить.
    pub is_stirred: bool,
    /// По записи на тело, в том же порядке.
    pub moments: Vec<Moment>,
}

/// Где края кадра.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub bottom: f32,
    pub top: f32,
    pub left: f32,
    pub right: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Push {
    Attract,
    Vortex,
    Blow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Force {
    pub push: Push,
    pub place: [f32; 2],
    pub radius: f32,
    /// Ускорение, а у вихря — скорость, к которой он разгоняет.
    pub strength: f32,
    /// Куда дует, в радианах.
    pub turn: f32,
}

/// Место центра тяжести и поворот в радианах.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    pub place: [f32; 2],
    pub turn: f32,
}

/// Как тело отпускают.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    /// Из покоя, как бы его до этого ни вели.
    AtRest,
    /// С той скоростью, с какой его вели.
    KeepsPush,
    /// Висит, пока его кто-нибудь не тронет.
    WaitsForTouch,
}

/// Кто двигает тело на этом шаге.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Его ещё или уже нет.
    Absent,
    /// Его ведёт анимация: от одного места к другому за шаг. Остальные об него стукаются, а он не замечает.
    Held {
        from: Hold,
        to: Hold,
    },
    /// Только что отпустили с этого места. `launch` добавляет скорость: вправо, вниз и вращение.
    Released {
        from: Hold,
        how: Release,
        launch: [f32; 3],
    },
    Free,
}

/// Поворачивают ли тело удары.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turns {
    Freely,
    /// Едет и падает, но остаётся прямым.
    Never,
}

/// Тело на одном шаге.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub motion: Motion,
    /// Каких краёв кадра оно касается: низ, верх, лево, право.
    pub edges: [bool; 4],
    /// Во сколько раз оно больше своей формы в начале и в конце шага.
    pub sizes: [f32; 2],
    pub turns: Turns,
    pub friction: f32,
    pub bounce: f32,
    /// Во сколько раз оно тяжелее своей площади.
    pub weight: f32,
    /// Насколько его слушается ветер.
    pub windage: f32,
    /// Форма, которая меняется на глазах. `None` — всё время та, что у тела.
    pub living: Option<Living>,
}

/// Силуэт между двумя своими кадрами. Обе формы отсчитаны от одной и той же точки: край переходит из одной в другую
/// и толкает то, на что наступает.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Living {
    /// Номера форм.
    pub between: [usize; 2],
    /// Какая доля пути между ними пройдена в начале и в конце шага.
    pub parts: [f32; 2],
}

/// Состояние тела после шага: с него можно считать дальше.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct State {
    place: [f32; 2],
    turn: f32,
    /// Сколько шагов тело спокойно.
    calm: f32,
    speed: [f32; 2],
    spin: f32,
    unused: f32,
    /// Скорость сближения самого сильного удара шага, место и номер другого тела.
    hit: [f32; 4],
}

/// Удар за шаг.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Скорость сближения, единиц в секунду.
    pub speed: f32,
    pub place: [f32; 2],
    /// `None` — край кадра.
    pub other: Option<usize>,
}

impl State {
    pub const fn hold(&self) -> Hold {
        Hold {
            place: self.place,
            turn: self.turn,
        }
    }

    pub const fn speed(&self) -> [f32; 2] {
        self.speed
    }

    /// Радианов в секунду.
    pub const fn spin(&self) -> f32 {
        self.spin
    }

    /// `None` — тело ни обо что не ударилось.
    pub fn hit(&self) -> Option<Hit> {
        /// Больше тел в мире не бывает: такими номерами шейдер зовёт края кадра.
        const EDGE: f32 = 16_000_000.0;
        let [speed, x, y, other] = self.hit;
        (speed > 0.0).then(|| Hit {
            speed,
            place: [x, y],
            other: (0.0..EDGE).contains(&other).then_some(other as usize),
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct ForceRecord {
    push: u32,
    radius: f32,
    strength: f32,
    turn: f32,
    place: [f32; 2],
    unused: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct StepRecord {
    gravity: [f32; 2],
    wind: [f32; 2],
    edges: [f32; 4],
    drag: f32,
    forces: u32,
    is_stirred: u32,
    unused: u32,
    fields: [ForceRecord; MOST_FORCES],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct MomentRecord {
    held_from: [f32; 4],
    held_to: [f32; 4],
    motion: u32,
    edges: u32,
    released: u32,
    is_upright: u32,
    friction: f32,
    bounce: f32,
    weight: f32,
    windage: f32,
    living: [u32; 2],
    parts: [f32; 2],
}

impl Step {
    /// Отпечаток записи: одинаковые шаги после одинакового состояния дают одно и то же.
    pub fn print(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        bytemuck::bytes_of(&self.record()).hash(&mut hasher);
        for moment in &self.moments {
            bytemuck::bytes_of(&moment.record()).hash(&mut hasher);
        }
        hasher.finish()
    }

    pub(crate) fn record(&self) -> StepRecord {
        let mut fields = [ForceRecord::default(); MOST_FORCES];
        for (place, force) in fields.iter_mut().zip(&self.forces) {
            *place = ForceRecord {
                push: match force.push {
                    Push::Attract => 0,
                    Push::Vortex => 1,
                    Push::Blow => 2,
                },
                radius: force.radius,
                strength: force.strength,
                turn: force.turn,
                place: force.place,
                unused: [0.0; 2],
            };
        }
        let Edges {
            bottom,
            top,
            left,
            right,
        } = self.edges;
        StepRecord {
            gravity: self.gravity,
            wind: self.wind,
            edges: [bottom, top, left, right],
            drag: self.drag,
            forces: self.forces.len().min(MOST_FORCES) as u32,
            is_stirred: u32::from(self.is_stirred),
            unused: 0,
            fields,
        }
    }
}

impl Moment {
    pub(crate) fn record(&self) -> MomentRecord {
        /// Меньше не бывает: у точки нет ни края, ни веса.
        const LEAST_SIZE: f32 = 0.01;
        /// Так шейдер узнаёт, что форма не меняется: `NOBODY`.
        const UNCHANGING: u32 = u32::MAX;
        let [was, is] = self.sizes.map(|size| size.max(LEAST_SIZE));
        let held = |hold: Hold, size: f32| [hold.place[0], hold.place[1], hold.turn, size];
        let nowhere = Hold::default();
        let (motion, released, from, to) = match self.motion {
            Motion::Absent => (0, 0, held(nowhere, was), held(nowhere, is)),
            Motion::Held { from, to } => (1, 0, held(from, was), held(to, is)),
            Motion::Released { from, how, launch } => {
                let how = match how {
                    Release::AtRest => 1,
                    Release::KeepsPush => 2,
                    Release::WaitsForTouch => 3,
                };
                let [x, y, spin] = launch;
                (2, how, held(from, was), [x, y, spin, is])
            }
            Motion::Free => (2, 0, held(nowhere, was), held(nowhere, is)),
        };
        let edges = self.edges.iter().enumerate();
        MomentRecord {
            held_from: from,
            held_to: to,
            motion,
            edges: edges.map(|(bit, is_on)| u32::from(*is_on) << bit).sum(),
            released,
            is_upright: u32::from(self.turns == Turns::Never),
            friction: self.friction.max(0.0),
            bounce: self.bounce.clamp(0.0, 1.0),
            weight: self.weight,
            windage: self.windage.max(0.0),
            living: self.living.map_or([UNCHANGING; 2], |living| {
                living.between.map(|form| form as u32)
            }),
            parts: self.living.map_or([0.0; 2], |living| living.parts),
        }
    }
}
