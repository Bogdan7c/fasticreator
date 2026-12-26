//! Запись каждого шага: где стоят те, кого ведёт анимация, кого отпустили и какая погода.
//!
//! Запись любого шага зависит только от своего номера: пересчёт с середины берёт те же числа.
use super::{
    actor::{Actor, Stand, moment_of},
    cast::Cast,
};
use crate::{
    engine::plan::{World, track::PlaybackClip},
    model::physics::{ForceKind, HoldingEdges, Physics, PhysicsKnob as Knob, PhysicsRole},
    model::time::Time,
};
use physics::{
    Bond, Edges, Force, Fragile, Hold, Living, MOST_FORCES, Moment, Motion, Push, Release, Step,
    Turns,
};
use std::{
    borrow::Cow,
    f32::consts::{PI, TAU},
};

/// Что значат сто процентов, в единицах расчёта: кадр в них высотой 10,8.
pub(super) mod full {
    /// Тяжесть: за полторы секунды буква пролетает весь кадр.
    pub(in crate::engine::solids) const GRAVITY: f32 = 10.0;
    /// Скорость ветра.
    pub(super) const WIND: f32 = 8.0;
    /// Скорость на вихре.
    pub(super) const VORTEX: f32 = 6.0;
    /// Втрое сильнее тяжести: иначе притяжение не удержало бы падающее.
    pub(super) const PULL: f32 = 30.0;
    /// Такой удар разбивает обычное стекло: так падают с десятой части кадра.
    pub(super) const BREAK: f32 = 5.0;
    /// С такой скоростью осколки разлетаются.
    pub(super) const BURST: f32 = 8.0;
}

/// Насколько тормозит неподвижный воздух и насколько сильнее — каждая единица скорости ветра.
const STILL_AIR: f32 = 0.03;
const MOVING_AIR: f32 = 0.06;

pub(super) struct Script<'a> {
    world: &'a World,
    pub(super) cast: &'a Cast,
    /// Первый шаг мира и шаг, на котором он кончается.
    pub(super) first: i64,
    pub(super) last: i64,
}

/// Погода шага.
#[derive(Debug, Clone, PartialEq)]
struct Weather {
    gravity: [f32; 2],
    wind: [f32; 2],
    forces: Vec<Force>,
}

impl<'a> Script<'a> {
    pub(super) const fn of(world: &'a World, cast: &'a Cast, (first, last): (i64, i64)) -> Self {
        Self {
            world,
            cast,
            first,
            last,
        }
    }

    pub(super) fn step(&self, number: i64) -> Step {
        let weather = self.weather(number);
        let speed = weather.wind[0].hypot(weather.wind[1]);
        let half = [self.world.frame.width(), self.world.frame.height()]
            .map(|side| self.cast.units.length(side as f32 / 2.0));
        let moments = self.moments(number);
        let bonds = self.bonds(number);
        Step {
            gravity: weather.gravity,
            wind: weather.wind,
            drag: STILL_AIR + MOVING_AIR * speed,
            edges: Edges {
                bottom: half[1],
                top: -half[1],
                left: -half[0],
                right: half[0],
            },
            swirl: swirl_at(moment_of(number)),
            is_stirred: self.is_stirred(number, &weather, &moments, &bonds),
            forces: weather.forces,
            moments,
            bonds,
            anchors: self.anchors(number),
            stuffs: self.cast.stuffs(number, self.first),
            gases: self.cast.gases(number),
            age: (number - self.first) as f32,
            ripples: self.cast.ripples(number),
        }
    }

    /// Тела на шаге. Пока дым только разгоняется, они стоят там, где их застанет начало: иначе он прошёл бы сквозь полку,
    /// которой в кадре ещё нет.
    fn moments(&self, number: i64) -> Vec<Moment> {
        let Some(opens) = self.cast.opens_after(number) else {
            return self.moments_shown(number);
        };
        let waiting = self.moments_shown(opens).into_iter().map(at_rest);
        if number + 1 < opens {
            return waiting.collect();
        }
        // На последнем шаге видно, с какой скоростью тело вели до отпускания.
        let own = self.moments_shown(number).into_iter().zip(waiting);
        own.map(|(own, waiting)| match own.motion {
            Motion::Absent => waiting,
            _ => own,
        })
        .collect()
    }

    /// Тела такими, какими их показывает монтаж.
    fn moments_shown(&self, number: i64) -> Vec<Moment> {
        let (now, next) = (self.stands(number), self.stands(number + 1));
        let bodies = self.cast.bodies.iter().map(|body| {
            let actor = &self.cast.actors[body.actor];
            let holds = [&now, &next].map(|stands| {
                let stand = stands[body.actor].get(body.part);
                stand.map(|stand| stand.hold(body.middle, self.cast.units))
            });
            let moment = moment(actor, number, holds, self.cast);
            match &body.living {
                None => moment,
                Some(living) => as_silhouette(moment, living.at(number)),
            }
        });
        let strips = self.cast.strips.iter();
        bodies
            .chain(strips.map(|strip| self.strip_moment(strip, number)))
            .collect()
    }

    fn stands(&self, number: i64) -> Vec<Cow<'_, [Stand]>> {
        let actors = self.cast.actors.iter();
        actors.map(|actor| actor.stands_before(number)).collect()
    }

    /// Изменилось ли вокруг спящих то, чего они сами не заметят: опору убрали, ветер подул, полка поехала.
    fn is_stirred(
        &self,
        number: i64,
        weather: &Weather,
        moments: &[Moment],
        bonds: &[Bond],
    ) -> bool {
        let moves = |moment: &Moment| match moment.motion {
            Motion::Held { from, to } => from != to || moment.sizes[0] != moment.sizes[1],
            _ => false,
        };
        let is_there = |actor: &Actor, number| actor.shown_at(moment_of(number)).is_some();
        let mut actors = self.cast.actors.iter();
        moments.iter().any(moves)
            || actors.any(|actor| is_there(actor, number) != is_there(actor, number - 1))
            || self.cast.bodies.iter().any(|body| {
                let living = body.living.as_ref();
                living.is_some_and(|own| own.at(number).is_some() != own.at(number - 1).is_some())
            })
            || *bonds != self.bonds(number - 1)
            || *weather != self.weather(number - 1)
    }

    fn weather(&self, number: i64) -> Weather {
        let at = moment_of(self.cast.opens_after(number).unwrap_or(number));
        let mut weather = Weather {
            gravity: [0.0; 2],
            wind: [0.0; 2],
            forces: Vec::new(),
        };
        let mut is_usual = true;
        for clip in &self.world.forces {
            let Some((physics, kind)) = clip.physics().and_then(|own| Some((own, own.force()?)))
            else {
                continue;
            };
            // Тяжесть, которую поставили руками, заменяет обычную и там, где её клип уже кончился.
            is_usual &= kind != ForceKind::Gravity;
            if clip.timeline().contains(at) {
                self.blow(&mut weather, (clip, physics, kind), at);
            }
        }
        if is_usual {
            weather.gravity = [0.0, full::GRAVITY];
        }
        weather.forces.truncate(MOST_FORCES);
        weather
    }

    fn blow(
        &self,
        weather: &mut Weather,
        (clip, physics, kind): (&PlaybackClip, &Physics, ForceKind),
        at: Time,
    ) {
        let local = clip.local_time(at);
        let number = |knob| physics.number_at(knob, local);
        let strength = number(Knob::Strength) / 100.0;
        let look = clip.posed_look_at(at);
        let turn = (number(Knob::Direction) + look.style.rotation).to_radians();
        let toward = |speed: f32| [turn.cos() * speed, turn.sin() * speed];
        let add = |all: &mut [f32; 2], own: [f32; 2]| {
            all[0] += own[0];
            all[1] += own[1];
        };
        let push = match kind {
            ForceKind::Gravity => {
                add(&mut weather.gravity, toward(full::GRAVITY * strength));
                return;
            }
            ForceKind::Wind => {
                let gust = 1.0 + number(Knob::Gusts) / 100.0 * gust_at(local);
                add(&mut weather.wind, toward(full::WIND * strength * gust));
                return;
            }
            ForceKind::Vortex => (Push::Vortex, full::VORTEX * strength),
            ForceKind::Pull => (Push::Attract, full::PULL * strength),
            ForceKind::Push => (Push::Attract, -full::PULL * strength),
        };
        let (push, strength) = push;
        weather.forces.push(Force {
            push,
            strength,
            place: self.cast.units.point(look.middle),
            radius: self.cast.units.length(number(Knob::Reach) * look.scale[1]),
            turn: 0.0,
        });
    }
}

/// Завихрения воздуха: три волны, которые бегут сквозь кадр и начинают складки ткани.
fn swirl_at(at: Time) -> [f32; 3] {
    /// Радианов в секунду. Не кратны друг другу, поэтому узор не повторяется.
    const RATES: [f64; 3] = [8.0, 13.1, 5.3];
    RATES.map(|rate| (at.as_secs_f64() * rate).rem_euclid(std::f64::consts::TAU) as f32)
}

/// Порывы ветра от минус единицы до единицы. Волны не кратны друг другу, поэтому узор не повторяется на глаз, а
/// в один и тот же момент ответ всегда один.
fn gust_at(local: Time) -> f32 {
    let seconds = local.as_secs_f64();
    let wave = |rate: f64, start: f64| (seconds * rate + start).sin();
    let sum = 0.5 * wave(1.3, 0.0) + 0.3 * wave(3.1, 1.7) + 0.2 * wave(7.3, 4.2);
    sum as f32
}

pub(super) fn moment(
    actor: &Actor,
    number: i64,
    holds: [Option<(Hold, f32)>; 2],
    cast: &Cast,
) -> Moment {
    let clip = actor.shown_at(moment_of(number));
    let (Some(clip), [Some((stands, size)), next]) = (clip, holds) else {
        return Moment::ABSENT;
    };
    let (mut then, next_size) = next.unwrap_or((stands, size));
    then.turn = unwound(stands.turn, then.turn);
    let physics = clip.physics().cloned().unwrap_or_default();
    let local = clip.local_time(moment_of(number));
    let share = |knob| physics.number_at(knob, local) / 100.0;
    let is_brittle = physics.role() == PhysicsRole::Brittle;
    // Окно в раме не отпускают никогда, а бить его можно с того же мига, что и всё остальное.
    let released = actor.released();
    let is_framed = is_brittle && physics.flag(Knob::Stays);
    let is_brittle = is_brittle && released.is_some_and(|released| number >= released);
    let motion = match released.filter(|_| !is_framed) {
        Some(released) if number > released => Motion::Free,
        Some(released) if number == released => {
            let throw = physics.vector_at(Knob::Throw, Time::ZERO);
            let [x, y] = cast.units.point(throw);
            let spin = physics.number_at(Knob::Spin, Time::ZERO).to_radians();
            Motion::Released {
                from: stands,
                how: if actor.waits_for_touch() {
                    Release::WaitsForTouch
                } else if physics.flag(Knob::KeepsPush) {
                    Release::KeepsPush
                } else {
                    Release::AtRest
                },
                launch: [x, y, spin],
            }
        }
        _ => Motion::Held {
            from: stands,
            to: then,
        },
    };
    let is_led = matches!(motion, Motion::Held { .. });
    Moment {
        motion,
        edges: match physics.edges() {
            HoldingEdges::Bottom => [true, false, false, false],
            HoldingEdges::All => [true; 4],
            HoldingEdges::None => [false; 4],
        },
        sizes: [size, if is_led { next_size } else { size }],
        turns: if physics.flag(Knob::Turns) {
            Turns::Freely
        } else {
            Turns::Never
        },
        friction: share(Knob::Grip),
        bounce: share(Knob::Bounce),
        weight: physics.number_at(Knob::Weight, local),
        windage: share(Knob::Air),
        thickness: 0.0,
        frame: [Hold::default(); 2],
        living: None,
        fragile: is_brittle.then(|| Fragile {
            strength: share(Knob::Toughness) * full::BREAK,
            breaks_off: share(Knob::BreaksOff),
            burst: share(Knob::Burst) * full::BURST,
        }),
    }
}

/// Тело ждёт начала: стоит там, где его потом отпустят или поведут.
fn at_rest(moment: Moment) -> Moment {
    let motion = match moment.motion {
        Motion::Held { from, .. } | Motion::Released { from, .. } => {
            Motion::Held { from, to: from }
        }
        other => other,
    };
    Moment {
        motion,
        sizes: [moment.sizes[0]; 2],
        frame: [moment.frame[0]; 2],
        fragile: None,
        ..moment
    }
}

/// Пока силуэта не видно, тела нет.
fn as_silhouette(moment: Moment, living: Option<Living>) -> Moment {
    Moment {
        motion: if living.is_some() {
            moment.motion
        } else {
            Motion::Absent
        },
        living,
        ..moment
    }
}

/// Тот же поворот, но ближайший к прежнему: за шаг тело не проворачивается на полный круг.
fn unwound(before: f32, now: f32) -> f32 {
    before + (now - before + PI).rem_euclid(TAU) - PI
}
