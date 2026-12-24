//! Правка цвета прямо на кадре: что меняет в коррекции рука, взявшаяся за цвет.
//!
//! Своих настроек у такой правки нет. Рука двигает те же ручки, что стоят на открытой вкладке:
//! цвет под ней только подсказывает, какую именно. Поэтому правка анимируется, отменяется и
//! остаётся видна в панели.
use effect_catalog::{Effect, KnobValues};
use media_engine::scopes::{chroma, luma};
use property::{Curve, CurveAxis, CurveEnds, Grid, Id, Knob, KnobKind, KnobValue, WarperKnob};

/// Какой ход руки в точках экрана меняет яркость на ступень.
const POINTS_PER_STOP: f32 = 120.0;
/// Ход от середины ручки до её края.
const POINTS_PER_SIDE: f32 = 240.0;
/// Ход по кривой от чёрного до белого.
const POINTS_PER_CURVE: f32 = 300.0;
/// Ход по кругу цвета от середины до края.
const POINTS_PER_RADIUS: f32 = 150.0;
/// Ближе этого новая точка кривой не нужна: рука берётся за соседнюю.
const NEAR: f32 = 0.035;
/// Слабее этого (в радиусах круга цвета) у цвета нет оттенка, за который можно взяться.
const COLORLESS: f32 = 0.05;
const MIDDLE_GRAY: f64 = 0.18;
/// Темнее этого яркость в ступенях не считается: у чёрного их бесконечно много.
const DARKEST: f64 = 1e-5;

/// Инструмент, который открыт в панели.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorTool {
    Wheels,
    /// Кривая тона с этим именем.
    Tone(Id),
    /// Кривые по оттенку.
    Hue,
    Ranges,
    Warper,
}

impl ColorTool {
    /// Инструмент вкладки с этими ручками. `open_curve` говорит, какая из кривых одного графика
    /// открыта. `None` — на вкладке нет ничего, что можно вести по цвету на кадре.
    pub fn among(knobs: &[&Knob], open_curve: impl Fn(&[&Knob]) -> Option<Id>) -> Option<Self> {
        knobs.iter().find_map(|knob| match knob.kind() {
            KnobKind::Wheel(_) => Some(Self::Wheels),
            KnobKind::Range(_) => Some(Self::Ranges),
            KnobKind::Warper(_) => Some(Self::Warper),
            KnobKind::Curve(curve) => match curve.axis() {
                CurveAxis::Tone => {
                    let together: Vec<&Knob> = knobs
                        .iter()
                        .copied()
                        .filter(|other| is_tone_curve(other))
                        .collect();
                    open_curve(&together).map(Self::Tone)
                }
                CurveAxis::Hue => Some(Self::Hue),
                CurveAxis::Plain | CurveAxis::Saturation => None,
            },
            _ => None,
        })
    }

    fn owns(self, knob: &Knob) -> bool {
        match self {
            Self::Wheels => matches!(knob.kind(), KnobKind::Wheel(_)),
            Self::Tone(_) => is_tone_curve(knob),
            Self::Hue => {
                matches!(knob.kind(), KnobKind::Curve(curve) if curve.axis() == CurveAxis::Hue)
            }
            Self::Ranges => matches!(knob.kind(), KnobKind::Range(_)),
            Self::Warper => matches!(knob.kind(), KnobKind::Warper(_)),
        }
    }

    /// Ручки, которые ещё не сработали, когда цвет доходит до инструмента: его собственные и все
    /// следующие. Описание эффекта перечисляет ручки в порядке работы.
    pub fn not_yet_applied(self, effect: &Effect) -> Vec<Id> {
        let knobs = effect.knobs().iter();
        knobs
            .skip_while(|knob| !self.owns(knob))
            .map(Knob::id)
            .collect()
    }
}

fn is_tone_curve(knob: &Knob) -> bool {
    matches!(knob.kind(), KnobKind::Curve(curve) if curve.axis() == CurveAxis::Tone)
}

/// Что рука меняет, двигаясь вбок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sideways {
    Saturation,
    Hue,
}

/// Путь руки от нажатия в точках экрана.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pull {
    pub up: f32,
    pub right: f32,
    pub sideways: Sideways,
}

impl Pull {
    /// Рука ещё не двинулась.
    pub const NONE: Self = Self {
        up: 0.0,
        right: 0.0,
        sideways: Sideways::Saturation,
    };
}

/// Название того, что меняется, и нынешнее значение словами.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub name: String,
    pub amount: String,
}

/// Чем стали ручки.
#[derive(Debug, Clone, PartialEq)]
pub struct Pulled {
    pub values: KnobValues,
    /// Что меняется вверх и вниз.
    pub upright: Reading,
    /// Что меняется вбок. Кривая тона вбок ничего не меняет.
    pub sideways: Option<Reading>,
}

/// Почему за это место не взяться.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoGrip {
    /// Инструмент работает с оттенком, а место серое.
    Colorless,
    /// В этой версии эффекта нет нужных ручек.
    MissingKnobs,
}

/// Рука, взявшаяся за цвет. Каждый шаг считается от значений на момент нажатия, поэтому ошибка не
/// копится, а возврат руки возвращает и картинку.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorGrip(Held);

#[derive(Debug, Clone, PartialEq)]
enum Held {
    Zone {
        wheel: Handle<[f32; 3]>,
        saturation: Handle<f32>,
    },
    Tone(Spot),
    Hue(Box<HueSpots>),
    Range(Handle<[f32; 4]>),
    Node {
        grid: Handle<Grid>,
        index: usize,
    },
}

/// Одно и то же место круга оттенков на трёх кривых.
#[derive(Debug, Clone, PartialEq)]
struct HueSpots {
    brightness: Spot,
    saturation: Spot,
    turn: Spot,
}

/// Ручка и её значение на момент нажатия.
#[derive(Debug, Clone, PartialEq)]
struct Handle<T> {
    knob: Knob,
    start: T,
}

impl<T> Handle<T> {
    /// Значение, каким его примет документ.
    fn accepted(&self, value: KnobValue) -> KnobValue {
        self.knob.accepted(&value).unwrap_or(value)
    }
}

/// Место на кривой, за которое взялись.
#[derive(Debug, Clone, PartialEq)]
struct Spot {
    curve: Handle<Curve>,
    /// Та же кривая с точкой на этом месте и номер точки.
    held: Curve,
    index: usize,
}

impl ColorGrip {
    /// Берётся за цвет `signal`, каким его видит инструмент. `value_of` отвечает, как стоят ручки.
    pub fn take(
        tool: ColorTool,
        signal: [f32; 3],
        effect: &Effect,
        value_of: &dyn Fn(Id) -> Option<KnobValue>,
    ) -> Result<Self, NoGrip> {
        let hand = Hand { effect, value_of };
        let held = match tool {
            ColorTool::Wheels => hand.zone(signal),
            ColorTool::Tone(curve) => hand.tone(curve, signal),
            ColorTool::Hue => return hand.hue(signal).map(Self),
            ColorTool::Ranges => return hand.range(signal).map(Self),
            ColorTool::Warper => return hand.node(signal).map(Self),
        };
        held.map(Self).ok_or(NoGrip::MissingKnobs)
    }

    /// Ручка, которую рука ведёт вверх и вниз.
    pub const fn main_knob(&self) -> Id {
        match &self.0 {
            Held::Zone { wheel, .. } => wheel.knob.id(),
            Held::Tone(spot) => spot.curve.knob.id(),
            Held::Hue(spots) => spots.brightness.curve.knob.id(),
            Held::Range(range) => range.knob.id(),
            Held::Node { grid, .. } => grid.knob.id(),
        }
    }

    /// Умеет ли рука вести вбок ещё и оттенок.
    pub const fn turns_hue(&self) -> bool {
        matches!(self.0, Held::Hue(_) | Held::Range(_))
    }

    /// Куда встали ручки, когда рука прошла `pull`.
    pub fn pulled(&self, pull: Pull) -> Pulled {
        match &self.0 {
            Held::Zone { wheel, saturation } => pulled_zone(wheel, saturation, pull),
            Held::Tone(spot) => {
                let (value, y) = spot.lifted(pull.up / POINTS_PER_CURVE);
                Pulled {
                    values: [(spot.id(), value)].into(),
                    upright: reading(spot.curve.knob.name(), percent(y)),
                    sideways: None,
                }
            }
            Held::Hue(spots) => {
                let HueSpots {
                    brightness,
                    saturation,
                    turn,
                } = &**spots;
                let (side, name) = match pull.sideways {
                    Sideways::Saturation => (saturation, "Saturation"),
                    Sideways::Hue => (turn, "Hue"),
                };
                let (light, up) = brightness.lifted(pull.up / POINTS_PER_SIDE);
                let (shifted, aside) = side.lifted(pull.right / POINTS_PER_SIDE);
                // Клавишу могли нажать посреди движения: вторая кривая возвращается на место.
                let at_start = [saturation, turn].map(|spot| (spot.id(), spot.start()));
                let mut values = KnobValues::from(at_start);
                values.insert(brightness.id(), light);
                values.insert(side.id(), shifted);
                Pulled {
                    values,
                    upright: reading("Brightness", signed_percent(up)),
                    sideways: Some(reading(name, signed_percent(aside))),
                }
            }
            Held::Range(range) => pulled_range(range, pull),
            Held::Node { grid, index } => pulled_node(grid, *index, pull),
        }
    }
}

fn pulled_zone(wheel: &Handle<[f32; 3]>, saturation: &Handle<f32>, pull: Pull) -> Pulled {
    let [blue, red, stops] = wheel.start;
    let lit = KnobValue::Vector3([blue, red, stops + pull.up / POINTS_PER_STOP]);
    let lit = wheel.accepted(lit);
    let richer = saturation.start + pull.right / POINTS_PER_SIDE * 100.0;
    let richer = saturation.accepted(KnobValue::Number(richer));
    let stops = match lit {
        KnobValue::Vector3([.., stops]) => stops,
        _ => stops,
    };
    let share = richer.number().unwrap_or(saturation.start) / 100.0;
    Pulled {
        upright: reading(wheel.knob.name(), signed(stops, 2, "")),
        sideways: Some(reading(saturation.knob.name(), signed_percent(share))),
        values: [(wheel.knob.id(), lit), (saturation.knob.id(), richer)].into(),
    }
}

fn pulled_range(range: &Handle<[f32; 4]>, pull: Pull) -> Pulled {
    let mut next = range.start;
    // Середина, оттенок, насыщенность, яркость.
    let (aside, name) = match pull.sideways {
        Sideways::Saturation => (2, "saturation"),
        Sideways::Hue => (1, "hue"),
    };
    next[aside] += pull.right / POINTS_PER_SIDE;
    next[3] += pull.up / POINTS_PER_SIDE;
    let value = range.accepted(KnobValue::Vector4(next));
    if let KnobValue::Vector4(accepted) = value {
        next = accepted;
    }
    let own = range.knob.name();
    Pulled {
        values: [(range.knob.id(), value)].into(),
        upright: reading(&format!("{own} brightness"), signed_percent(next[3])),
        sideways: Some(reading(
            &format!("{own} {name}"),
            signed_percent(next[aside]),
        )),
    }
}

fn pulled_node(grid: &Handle<Grid>, index: usize, pull: Pull) -> Pulled {
    let from = grid.start.shifts().get(index).copied().unwrap_or_default();
    let [blue, red] = [
        from[0] + pull.right / POINTS_PER_RADIUS,
        from[1] + pull.up / POINTS_PER_RADIUS,
    ]
    .map(|part| WarperKnob::SHIFTS.clamp(part));
    let moved = grid.start.with_shift(index, [blue, red]);
    let moved = moved.unwrap_or_else(|| grid.start.clone());
    let toward = |amount: f32, plus: &str, minus: &str| {
        let name = if amount < 0.0 { minus } else { plus };
        reading(&format!("To {name}"), percent(amount.abs()))
    };
    Pulled {
        values: [(grid.knob.id(), KnobValue::Grid(moved))].into(),
        upright: toward(red, "red", "cyan"),
        sideways: Some(toward(blue, "blue", "yellow")),
    }
}

impl Spot {
    fn at(curve: Handle<Curve>, place: f32) -> Self {
        let ends = curve.start.ends();
        let points = curve.start.points();
        let nearest = points
            .iter()
            .enumerate()
            .map(|(index, [x, _])| (index, distance(*x, place, ends)))
            .min_by(|(_, left), (_, right)| left.total_cmp(right));
        if let Some((index, gap)) = nearest
            && gap > NEAR
        {
            let mut points = points.to_vec();
            let new = points.partition_point(|[x, _]| *x < place);
            points.insert(new, [place, curve.start.value_at(place)]);
            if let Some(held) = curve.start.with_points(points) {
                return Self {
                    held,
                    curve,
                    index: new,
                };
            }
            // Кривая не приняла ещё одну точку: остаётся ближайшая.
            return Self::on(curve, index);
        }
        Self::on(curve, nearest.map_or(0, |(index, _)| index))
    }

    fn on(curve: Handle<Curve>, index: usize) -> Self {
        Self {
            held: curve.start.clone(),
            curve,
            index,
        }
    }

    const fn id(&self) -> Id {
        self.curve.knob.id()
    }

    fn start(&self) -> KnobValue {
        KnobValue::Curve(self.curve.start.clone())
    }

    fn height(&self, curve: &Curve) -> f32 {
        curve.points().get(self.index).map_or(0.0, |[_, y]| *y)
    }

    /// Кривая, у которой это место поднято на `rise`, и новая высота места. Не поднятая кривая
    /// остаётся без лишней точки.
    fn lifted(&self, rise: f32) -> (KnobValue, f32) {
        if rise == 0.0 {
            return (self.start(), self.height(&self.held));
        }
        let mut points = self.held.points().to_vec();
        if let Some([_, y]) = points.get_mut(self.index) {
            *y += rise;
        }
        let lifted = self.held.with_points(points);
        let lifted = lifted.unwrap_or_else(|| self.held.clone());
        let value = self.curve.accepted(KnobValue::Curve(lifted));
        let height = match &value {
            KnobValue::Curve(curve) => self.height(curve),
            _ => self.height(&self.held),
        };
        (value, height)
    }
}

/// Расстояние вдоль оси кривой. У замкнутой края — одно и то же место.
fn distance(left: f32, right: f32, ends: CurveEnds) -> f32 {
    let gap = (left - right).abs();
    match ends {
        CurveEnds::Open => gap,
        CurveEnds::Joined => gap.min(1.0 - gap),
    }
}

/// Ручки эффекта, среди которых рука ищет свою.
struct Hand<'a> {
    effect: &'a Effect,
    value_of: &'a dyn Fn(Id) -> Option<KnobValue>,
}

impl Hand<'_> {
    fn named(&self, name: &str) -> Option<&Knob> {
        let mut knobs = self.effect.knobs().iter();
        knobs.find(|knob| knob.id().as_str() == name)
    }

    fn curve(&self, knob: &Knob) -> Option<Handle<Curve>> {
        match (self.value_of)(knob.id())? {
            KnobValue::Curve(start) => Some(Handle {
                knob: knob.clone(),
                start,
            }),
            _ => None,
        }
    }

    /// Круг той зоны, в которую попала яркость.
    fn zone(&self, signal: [f32; 3]) -> Option<Held> {
        let light = signal.map(|part| color::decode(f64::from(part)));
        let light = color::BT709.luminance(light).max(DARKEST);
        let stops = (light / MIDDLE_GRAY).log2() as f32;
        let borders = (self.value_of)(self.named("borders")?.id())?;
        let KnobValue::Vector2([shadows, highlights]) = borders else {
            return None;
        };
        let name = if stops < shadows {
            "shadows"
        } else if stops > highlights {
            "highlights"
        } else {
            "midtones"
        };
        let (wheel, saturation) = (self.named(name)?, self.named("saturation")?);
        let KnobValue::Vector3(start) = (self.value_of)(wheel.id())? else {
            return None;
        };
        Some(Held::Zone {
            wheel: Handle {
                knob: wheel.clone(),
                start,
            },
            saturation: Handle {
                knob: saturation.clone(),
                start: (self.value_of)(saturation.id())?.number()?,
            },
        })
    }

    /// Место открытой кривой: до кривой канала цвет проходит общую, до кривой яркости — все.
    fn tone(&self, open: Id, signal: [f32; 3]) -> Option<Held> {
        let bent = |name: &str, level: f32| {
            let curve = self.named(name).and_then(|knob| self.curve(knob));
            curve.map_or(level, |curve| curve.start.value_at(level))
        };
        let shared = signal.map(|level| bent("master", level));
        let place = match open.as_str() {
            "red" => shared[0],
            "green" => shared[1],
            "blue" => shared[2],
            "luma" => luma([
                bent("red", shared[0]),
                bent("green", shared[1]),
                bent("blue", shared[2]),
            ]),
            _ => luma(signal),
        };
        let knob = self.effect.knob(open)?;
        Some(Held::Tone(Spot::at(
            self.curve(knob)?,
            place.clamp(0.0, 1.0),
        )))
    }

    fn hue(&self, signal: [f32; 3]) -> Result<Held, NoGrip> {
        let place = hue_of(signal)?;
        let spot = |name| {
            let curve = self.named(name).and_then(|knob| self.curve(knob));
            curve
                .map(|curve| Spot::at(curve, place))
                .ok_or(NoGrip::MissingKnobs)
        };
        Ok(Held::Hue(Box::new(HueSpots {
            brightness: spot("hue-brightness")?,
            saturation: spot("hue-saturation")?,
            turn: spot("hue-turn")?,
        })))
    }

    /// Диапазон, который меняет этот оттенок сильнее соседнего.
    fn range(&self, signal: [f32; 3]) -> Result<Held, NoGrip> {
        let place = hue_of(signal)?;
        let knobs = self.effect.knobs().iter();
        let ranges = knobs.filter(|knob| matches!(knob.kind(), KnobKind::Range(_)));
        let ranges = ranges.filter_map(|knob| match (self.value_of)(knob.id())? {
            KnobValue::Vector4(start) => Some(Handle {
                knob: knob.clone(),
                start,
            }),
            _ => None,
        });
        // Между серединами правка переходит от одного к другому, и на полпути они равны.
        let nearest = ranges.min_by(|left, right| {
            let gap = |range: &Handle<[f32; 4]>| distance(range.start[0], place, CurveEnds::Joined);
            gap(left).total_cmp(&gap(right))
        });
        nearest.map(Held::Range).ok_or(NoGrip::MissingKnobs)
    }

    /// Ближайший узел сетки цвета.
    fn node(&self, signal: [f32; 3]) -> Result<Held, NoGrip> {
        let place = on_circle(signal);
        if place[0].hypot(place[1]) < COLORLESS {
            return Err(NoGrip::Colorless);
        }
        let mut knobs = self.effect.knobs().iter();
        let knob = knobs.find(|knob| matches!(knob.kind(), KnobKind::Warper(_)));
        let knob = knob.ok_or(NoGrip::MissingKnobs)?;
        let Some(KnobValue::Grid(start)) = (self.value_of)(knob.id()) else {
            return Err(NoGrip::MissingKnobs);
        };
        let size = start.size();
        let gap = |index: &usize| {
            let [blue, red] = WarperKnob::home(size, *index);
            (blue - place[0]).hypot(red - place[1])
        };
        let nodes = 0..start.shifts().len();
        let nearest = nodes.min_by(|left, right| gap(left).total_cmp(&gap(right)));
        let index = nearest.ok_or(NoGrip::MissingKnobs)?;
        Ok(Held::Node {
            grid: Handle {
                knob: knob.clone(),
                start,
            },
            index,
        })
    }
}

/// Место цвета на круге сетки: край на единице.
fn on_circle(signal: [f32; 3]) -> [f32; 2] {
    chroma(signal).map(|part| part / WarperKnob::REACH)
}

fn hue_of(signal: [f32; 3]) -> Result<f32, NoGrip> {
    let [blue, red] = on_circle(signal);
    let place = color::hue_place(signal.map(f64::from));
    place
        .filter(|_| blue.hypot(red) >= COLORLESS)
        .map(|place| place as f32)
        .ok_or(NoGrip::Colorless)
}

fn reading(name: &str, amount: String) -> Reading {
    Reading {
        name: name.to_owned(),
        amount,
    }
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

/// Число со знаком. У нуля знака нет, даже если он округлён из минуса.
fn signed(number: f32, decimals: usize, unit: &str) -> String {
    let scale = 10_f32.powi(decimals as i32);
    if (number * scale).round() == 0.0 {
        return format!("0{unit}");
    }
    format!("{number:+.decimals$}{unit}")
}

fn signed_percent(share: f32) -> String {
    signed(share * 100.0, 0, "%")
}

#[cfg(test)]
#[path = "color_grip_tests.rs"]
mod tests;
