//! Силы монтажа глазами частиц: ветер, который качает флаг, несёт и снег рядом с ним.
//!
//! Вес у частиц свой: клип Gravity решает, где низ и насколько он силён, а не заставляет падать то, что ничего не весит.
use super::simulations::montage_time;
use crate::{
    engine::{
        plan::{MontagePlan, track::PlaybackClip},
        solids::{GRAVITY, Units, Weather},
    },
    model::{
        simulation::{ParticleKnob as Knob, Simulation},
        time::Time,
    },
};
use media_engine::timeline::{DustForce, DustPush, DustStep};

/// Как быстро ветер подхватывает частицу: доля за секунду на каждую единицу его скорости. Вчетверо охотнее, чем букву:
/// частицы легче. Не настройка: у клипа для этого есть «Feels forces», а у самого ветра — сила.
const PICKED_UP: f64 = 0.25;

#[derive(Debug, Default)]
pub(in crate::engine) struct Air {
    /// `None` — сил в монтаже нет.
    units: Option<Units>,
    clips: Vec<PlaybackClip>,
}

impl Air {
    pub(in crate::engine) fn of(montage: &MontagePlan) -> Self {
        let forces = montage.forces().iter();
        let is_force =
            |clip: &&PlaybackClip| clip.physics().is_some_and(|own| own.force().is_some());
        let clips: Vec<_> = forces.filter(is_force).cloned().collect();
        Self {
            units: montage.view().filter(|_| !clips.is_empty()).map(Units::of),
            clips,
        }
    }

    pub(in crate::engine) const fn is_still(&self) -> bool {
        self.units.is_none()
    }

    pub(super) fn changes_from_outside(&self) -> bool {
        self.clips.iter().any(PlaybackClip::changes_from_outside)
    }

    /// Скорость ветра и ускорение тяжести в высотах кадра: так их понимают инструменты из папки, которые о монтаже не
    /// знают ничего. `begins` — начало самого эффекта.
    pub(in crate::engine) fn felt_in_frames(&self, at: Time, begins: Time) -> ([f32; 2], [f32; 2]) {
        let in_frames = |way: [f32; 2]| way.map(|side| side / Units::FRAME_HEIGHT);
        let Some(units) = self.units else {
            return ([0.0; 2], in_frames([0.0, GRAVITY]));
        };
        let weather = Weather::of(&self.clips, units, |force| self.seen_at(force, at, begins));
        (in_frames(weather.wind), in_frames(weather.gravity))
    }

    /// Тот же шаг частиц `cloud` вместе с силами. `laid` — куда в кадре попадает точка облака: силы стоят в кадре, а расчёт
    /// идёт в точках клипа. `local` — время шага от начала клипа.
    pub(super) fn blown(
        &self,
        step: DustStep,
        cloud: &PlaybackClip,
        local: Time,
        laid: [f64; 6],
    ) -> DustStep {
        let feels = cloud.simulation().map_or(0.0, |own| {
            f64::from(own.number_at(Knob::Feels, local)) / 100.0
        });
        let into = IntoCloud::of(laid);
        let (Some(units), Some(into)) = (self.units.filter(|_| feels > 0.0), into) else {
            return step;
        };
        // Начало облака, а не клипа: у второй половины разрезанного снега оно то же, что у первой.
        let begins = cloud.local_time_of_source(Simulation::ORIGIN);
        let (at, begins) = (montage_time(cloud, local), montage_time(cloud, begins));
        let weather = Weather::of(&self.clips, units, |force| self.seen_at(force, at, begins));
        let pixels = f64::from(units.pixels);
        let in_pixels = |[x, y]: [f32; 2]| [x, y].map(|side| f64::from(side) * pixels);

        // Два ветра тянут каждый в свою сторону, и сильнее тот, что хватает крепче.
        let speed = f64::from(weather.wind[0].hypot(weather.wind[1]));
        let outer = speed * PICKED_UP * feels;
        let wind = into.way(in_pixels(weather.wind));
        let drag = step.drag + outer;
        let mixed = |axis: usize| (step.wind[axis] * step.drag + wind[axis] * outer) / drag;

        // Обычная тяжесть частицы — вниз по её собственному клипу. Поставленная руками смотрит в кадр.
        let usual = [0.0, 1.0];
        let down = weather.gravity.map(|pull| f64::from(pull / GRAVITY));
        let weight = step.gravity[0].hypot(step.gravity[1]) * step.gravity[1].signum();
        let gravity = if down == usual {
            step.gravity
        } else {
            let turned = into.turned(down);
            [0, 1].map(|axis| {
                let own = step.gravity[axis];
                own + (turned[axis] * weight - own) * feels.min(1.0)
            })
        };

        let forces = weather.forces.iter().map(|force| DustForce {
            push: match force.push {
                physics::Push::Vortex => DustPush::Vortex,
                physics::Push::Attract => DustPush::Attract,
                physics::Push::Blow => DustPush::Blow,
            },
            place: into.place(in_pixels(force.place)),
            radius: f64::from(force.radius) * pixels * into.growth,
            strength: f64::from(force.strength) * pixels * into.growth * feels,
            direction_degrees: f64::from(force.turn).to_degrees(),
        });
        DustStep {
            wind: if drag > 0.0 {
                [mixed(0), mixed(1)]
            } else {
                step.wind
            },
            drag,
            gravity,
            outer: forces.collect(),
            ..step
        }
    }

    /// Облако рассчитывают и до начала клипа. Сила, которая встретит его уже первым кадром, дует и там: иначе снег влетал бы
    /// в кадр прямо и только потом сворачивал. Продолжение разрезанной силы так не делает — перед ним стоит её начало.
    fn seen_at(&self, force: &PlaybackClip, at: Time, begins: Time) -> Option<Time> {
        let own = force.timeline();
        if own.contains(at) {
            return Some(at);
        }
        let goes_on = || {
            let kind = |clip: &PlaybackClip| clip.physics().and_then(|own| own.force());
            let mut others = self.clips.iter();
            others.any(|other| kind(other) == kind(force) && other.timeline().end() == own.start())
        };
        let meets = at < own.start() && own.contains(begins) && !goes_on();
        meets.then_some(own.start())
    }
}

/// Перевод из точек кадра в точки облака.
struct IntoCloud {
    rows: [[f64; 2]; 2],
    shift: [f64; 2],
    /// Во сколько раз точка кадра крупнее в облаке.
    growth: f64,
}

impl IntoCloud {
    /// `None` — клип сжат в точку.
    fn of([a, b, c, d, x, y]: [f64; 6]) -> Option<Self> {
        let area = a * d - b * c;
        if area.abs() < 1e-9 {
            return None;
        }
        Some(Self {
            rows: [[d / area, -b / area], [-c / area, a / area]],
            shift: [x, y],
            growth: area.abs().sqrt().recip(),
        })
    }

    fn way(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        self.rows.map(|[along, down]| along * x + down * y)
    }

    /// Только поворот: длина остаётся прежней.
    fn turned(&self, way: [f64; 2]) -> [f64; 2] {
        self.way(way).map(|side| side / self.growth)
    }

    fn place(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        self.way([x - self.shift[0], y - self.shift[1]])
    }
}
