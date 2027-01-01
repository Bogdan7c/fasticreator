//! Записи, которыми процессор задаёт мир, а видеокарта отвечает.
use crate::{gas::Gas, matter::Stuff, pond::Ripples, tie::Bond};
use bytemuck::{Pod, Zeroable};
use essence::Mark;

/// Больше сил на шаг не читают. То же число — в `solids.wgsl`.
pub const MOST_FORCES: usize = 32;

/// Тело мира.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Номер формы.
    pub form: usize,
    /// Чья это часть: буквы одного титра — один клип. По нему решают, кто сквозь кого проходит.
    pub clip: usize,
    /// Какая запись шага им правит. У твёрдого тела она своя, у всех узелков куска — общая.
    pub moment: usize,
    /// `None` — твёрдое тело.
    pub knot: Option<Knot>,
}

/// Узелок верёвки, ткани или мягкого тела: точка с толщиной, которая не вертится.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knot {
    /// Где он в самом предмете.
    pub spot: [f32; 2],
    /// Куда уходит, когда предмет надут.
    pub puff: [f32; 2],
    pub is_pinned: Pinned,
    pub depth: Depth,
    /// Соседи по ткани: слева, справа, сверху, снизу. По ним узнают, куда она повёрнута к ветру.
    pub around: [Option<usize>; 4],
}

essence::essence! {
    struct Knot { spot, puff, is_pinned }
    apart {
        depth: "следует из вида куска",
        around: "следует из места в куске",
    }
}

/// Держит ли узелок анимация и после того, как предмет отпустили.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pinned {
    Yes,
    No,
}

essence::essence! {
    enum Pinned { Yes, No }
}

/// Может ли узелок уйти из плоскости кадра.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Flat,
    /// Ткань собирается в складки.
    Deep,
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
    /// Завихрения воздуха: сдвиги трёх волн, в радианах.
    pub swirl: [f32; 3],
    /// Мир изменился: спящие тела должны заметить.
    pub is_stirred: bool,
    /// Записи, на которые ссылаются тела.
    pub moments: Vec<Moment>,
    /// Записи, на которые ссылаются связи и куски.
    pub bonds: Vec<Bond>,
    /// Точки, за которые держатся связи: где каждая в начале и в конце шага.
    pub anchors: Vec<[[f32; 2]; 2]>,
    /// Вещество мира на этом шаге: по записи на каждое.
    pub stuffs: Vec<Stuff>,
    /// Дым и огонь мира на этом шаге: по записи на каждый слой.
    pub gases: Vec<Gas>,
    /// Круги на воде на этом шаге: по записи на каждый слой.
    pub ripples: Vec<Ripples>,
    /// Номер шага от начала мира: по нему меняется узор завихрений.
    pub age: f32,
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

essence::essence! {
    struct Hold { place, turn }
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
    /// Насколько оно вязнет в воздухе, даже когда ветра нет: с этим гибкое успокаивается, а не качается без конца.
    pub thickness: f32,
    /// Куда анимация ведёт приколотые узелки, когда остальные уже отпущены.
    pub frame: [Hold; 2],
    /// Форма, которая меняется на глазах. `None` — всё время та, что у тела.
    pub living: Option<Living>,
    /// `None` — тело не бьётся, даже если под него оставлены осколки.
    pub fragile: Option<Fragile>,
}

/// Насколько легко разбить тело и что будет с осколками.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fragile {
    /// Как сильно надо тряхнуть: на сколько единиц в секунду удар меняет скорость тела.
    pub strength: f32,
    /// Какая доля предмета отколется вокруг удара. Единица — весь.
    pub breaks_off: f32,
    /// С какой скоростью осколки разлетаются от удара сами.
    pub burst: f32,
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
    /// Какие из своих связей тело уже порвало: по биту.
    torn: f32,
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

impl Body {
    /// Твёрдое тело со своей записью.
    pub const fn solid(form: usize, clip: usize, moment: usize) -> Self {
        Self {
            form,
            clip,
            moment,
            knot: None,
        }
    }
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

    /// Насколько узелок ближе к зрителю, чем плоскость кадра.
    pub const fn depth(&self) -> f32 {
        self.turn
    }

    /// Порвалась ли связь, которая у этого тела по счёту `place` среди своих.
    pub const fn is_torn(&self, place: usize) -> bool {
        (self.torn as u32 >> place) & 1 == 1
    }

    /// Все порванные связи тела сразу: по биту на каждую свою.
    pub const fn torn(&self) -> u32 {
        self.torn as u32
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
    anchors: u32,
    swirl: [f32; 4],
    fields: [ForceRecord; MOST_FORCES],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct MomentRecord {
    held_from: [f32; 4],
    held_to: [f32; 4],
    launch: [f32; 4],
    frame_from: [f32; 4],
    frame_to: [f32; 4],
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
    thickness: f32,
    fragile: [f32; 3],
}

impl Step {
    /// Отпечаток записи: одинаковые шаги после одинакового состояния дают одно и то же. Он лежит в файле с посчитанной физикой, и по нему узнают, докуда прежний расчёт ещё годится.
    pub fn print(&self) -> u64 {
        // Без `..`: о новом поле надо решить, доходит ли оно до карты с самой записью.
        let Self {
            gravity: _,
            wind: _,
            drag: _,
            edges: _,
            forces: _,
            swirl: _,
            is_stirred: _,
            moments,
            bonds,
            anchors,
            stuffs,
            gases,
            ripples,
            age,
        } = self;
        let mut mark = Mark::default();
        mark.write(bytemuck::bytes_of(&self.record()));
        mark.tell(&[moments.len(), bonds.len(), anchors.len()]);
        for moment in moments {
            mark.write(bytemuck::bytes_of(&moment.record()));
        }
        for bond in bonds {
            mark.write(bytemuck::bytes_of(&bond.record()));
        }
        mark.write(bytemuck::cast_slice(anchors));
        // Этим для записи нужны клетки сетки, а их шаг не знает.
        mark.tell(stuffs);
        mark.tell(ripples);
        mark.tell(gases);
        if !gases.is_empty() {
            mark.tell(age);
        }
        mark.number()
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
            anchors: self.anchors.len() as u32,
            swirl: [self.swirl[0], self.swirl[1], self.swirl[2], 0.0],
            fields,
        }
    }
}

impl Moment {
    /// Тела на этом шаге нет.
    pub const ABSENT: Self = Self {
        motion: Motion::Absent,
        edges: [false; 4],
        sizes: [1.0; 2],
        turns: Turns::Freely,
        friction: 0.0,
        bounce: 0.0,
        weight: 1.0,
        windage: 0.0,
        thickness: 0.0,
        frame: [Hold {
            place: [0.0; 2],
            turn: 0.0,
        }; 2],
        living: None,
        fragile: None,
    };

    pub(crate) fn record(&self) -> MomentRecord {
        /// Меньше не бывает: у точки нет ни края, ни веса.
        const LEAST_SIZE: f32 = 0.01;
        /// Так шейдер узнаёт, что форма не меняется: `NOBODY`.
        const UNCHANGING: u32 = u32::MAX;
        let [was, is] = self.sizes.map(|size| size.max(LEAST_SIZE));
        let held = |hold: Hold, size: f32| [hold.place[0], hold.place[1], hold.turn, size];
        let nowhere = Hold::default();
        let mut thrown = [0.0; 4];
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
                thrown = [x, y, spin, 0.0];
                (2, how, held(from, was), held(from, is))
            }
            Motion::Free => (2, 0, held(nowhere, was), held(nowhere, is)),
        };
        let edges = self.edges.iter().enumerate();
        MomentRecord {
            held_from: from,
            held_to: to,
            launch: thrown,
            frame_from: held(self.frame[0], was),
            frame_to: held(self.frame[1], is),
            motion,
            edges: edges.map(|(bit, is_on)| u32::from(*is_on) << bit).sum(),
            released,
            is_upright: u32::from(self.turns == Turns::Never),
            friction: self.friction.max(0.0),
            bounce: self.bounce.clamp(0.0, 1.0),
            weight: self.weight,
            windage: self.windage.max(0.0),
            thickness: self.thickness.max(0.0),
            // Ноль вместо прочности — не бьётся вовсе.
            fragile: self.fragile.map_or([0.0; 3], |own| {
                let least = f32::MIN_POSITIVE;
                [own.strength.max(least), own.breaks_off.max(0.0), own.burst]
            }),
            living: self.living.map_or([UNCHANGING; 2], |living| {
                living.between.map(|form| form as u32)
            }),
            parts: self.living.map_or([0.0; 2], |living| living.parts),
        }
    }
}
