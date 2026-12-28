//! Каждый шаг того, что гнётся: где его держат, насколько упруги связи и куда уехали точки картинки, за которые они
//! держатся.
use super::{
    actor::moment_of,
    cast::Strip,
    fasten::AnchorSource,
    limp::{BondSource, BundleKind, Link, Owner},
    script::{Script, moment},
};
use crate::model::{
    physics::{HoldingEdges, Physics, PhysicsKnob as Knob},
    time::Time,
};
use physics::{Bond, Hold, Holds, Moment, Motion, Release, Turns};
use std::f32::consts::TAU;

/// Сколько тянет вывеска в треть кадра шириной: столько выдерживает связь, которая рвётся «на сто».
const SIGN_PULL: f32 = 200.0;
/// Ткань держит много ниток сразу: на одну приходится такая доля.
const THREAD_SHARE: f32 = 0.05;
/// Мотор силой в сто процентов поднимает ту же вывеску на плече в половину её ширины.
const FULL_TORQUE: f32 = 600.0;
/// Полотнище парусит сильнее твёрдого предмета того же веса.
const SAIL: f32 = 25.0;
/// Какую долю скорости в секунду отбирает неподвижный воздух: полотнище обвисает за секунды, верёвка качается дольше.
/// Обе доли растут вместе с ручкой «Catches wind».
const CLOTH_CALMS: f32 = 3.0;
const ROPE_CALMS: f32 = 0.7;

/// Предмет такой величины упруг ровно настолько, насколько сказано: пятая часть высоты кадра.
const USUAL_SIZE: f32 = 2.2;
/// Сильнее мягкое не сжать и не растянуть: иначе от удара оно вывернулось бы наизнанку.
const JELLY_ROOM: [f32; 2] = [0.45, 1.9];

/// Растёт от `least` при нуле до `most` при единице, на каждом шагу во столько же раз.
fn between(least: f32, most: f32, share: f32) -> f32 {
    least * (most / least).powf(share)
}

impl Script<'_> {
    /// Запись куска из узелков: она одна на все его узелки.
    pub(super) fn strip_moment(&self, strip: &Strip, number: i64) -> Moment {
        let cast = self.cast;
        let mass = cast.mass_of(strip);
        match strip.owner {
            Owner::Actor(actor) => {
                let actor = &cast.actors[actor];
                let hold = |number| Some(actor.limp_hold(number, cast.units));
                let own = moment(actor, number, [hold(number), hold(number + 1)], cast);
                let is_cloth = matches!(strip.kind, BundleKind::Cloth);
                let (sail, calms) = if is_cloth {
                    (SAIL, CLOTH_CALMS)
                } else {
                    (1.0, 0.0)
                };
                let air = own.windage * mass;
                let frame = if is_cloth {
                    [number, number + 1].map(|number| actor.frame_hold(number, cast.units).0)
                } else {
                    [Hold::default(); 2]
                };
                Moment {
                    windage: air * sail,
                    thickness: air * calms,
                    frame,
                    ..own
                }
            }
            // Узелков у вещества не бывает.
            Owner::Matter(_) | Owner::Gas(_) | Owner::Waves => Moment::ABSENT,
            Owner::Rope(rope) => rope_moment(&cast.links[rope], number, mass),
        }
    }

    pub(super) fn bonds(&self, number: i64) -> Vec<Bond> {
        let sources = self.cast.bond_sources().iter();
        sources.map(|source| self.bond(*source, number)).collect()
    }

    fn bond(&self, source: BondSource, number: i64) -> Bond {
        let (physics, local, holds) = match source {
            BondSource::Rope(link) | BondSource::RopeBend(link) | BondSource::Spring(link) => {
                held_by(&self.cast.links[link], number)
            }
            BondSource::Joint(joint) => held_by(&self.cast.joints[joint], number),
            BondSource::Cloth(actor)
            | BondSource::ClothBend(actor)
            | BondSource::Jelly(actor)
            | BondSource::JellySkin(actor) => {
                let actor = &self.cast.actors[actor];
                let clip = actor.shown_at(moment_of(number));
                let local = clip.map_or(Time::ZERO, |clip| clip.local_time(moment_of(number)));
                let physics = clip.map_or_else(|| actor.physics(), |clip| clip.physics());
                (physics, local, Holds::Yes)
            }
        };
        let Some(physics) = physics else {
            return Bond {
                holds: Holds::No,
                ..Bond::RIGID
            };
        };
        let value = |knob| physics.number_at(knob, local);
        let share = |knob| value(knob) / 100.0;
        let strength = if physics.flag(Knob::Breaks) {
            SIGN_PULL * share(Knob::BreaksAt)
        } else {
            f32::INFINITY
        };
        let calm = 1.0 - share(Knob::Wobble).clamp(0.0, 1.0);
        let own = Bond {
            holds,
            strength,
            ..Bond::RIGID
        };
        match source {
            BondSource::Rope(_) => own,
            BondSource::Cloth(_) => Bond {
                strength: strength * THREAD_SHARE,
                ..own
            },
            BondSource::RopeBend(_) | BondSource::ClothBend(_) => {
                let stiffness = share(Knob::Stiffness);
                Bond {
                    holds: if stiffness > 0.0 { holds } else { Holds::No },
                    // У полотнища узелки частые и лёгкие: той же жёсткости, что у верёвки, оно бы не заметило.
                    hertz: if matches!(source, BondSource::ClothBend(_)) {
                        between(25.0, 300.0, stiffness)
                    } else {
                        between(0.4, 20.0, stiffness)
                    },
                    damping: 0.5,
                    strength: f32::INFINITY,
                    ..own
                }
            }
            BondSource::Spring(_) => Bond {
                hertz: value(Knob::Pace),
                damping: calm,
                ..own
            },
            BondSource::Joint(_) => Bond {
                speed: value(Knob::Speed) * TAU,
                torque: FULL_TORQUE * share(Knob::Power),
                ..own
            },
            BondSource::Jelly(actor) | BondSource::JellySkin(actor) => {
                let puff = share(Knob::Puff);
                let grown = self.cast.growths.get(&actor).copied();
                let (growth, size) = grown.unwrap_or((1.0, USUAL_SIZE));
                // Маленькое при той же скорости удара сминалось бы сильнее большого.
                let tight = (USUAL_SIZE / size.max(0.01)).clamp(0.5, 6.0);
                Bond {
                    hertz: tight * between(1.5, 20.0, share(Knob::Firmness)),
                    damping: calm.max(0.02),
                    stretch: (1.0 + puff * (growth - 1.0)).max(0.05),
                    puff,
                    room: JELLY_ROOM,
                    ..own
                }
            }
        }
    }

    /// Точки картинки, за которые держатся связи: в начале и в конце шага.
    pub(super) fn anchors(&self, number: i64) -> Vec<[[f32; 2]; 2]> {
        let place = |source: AnchorSource, number: i64| {
            let at = moment_of(number);
            let place = match source {
                AnchorSource::LinkEnd { link, end, aside } => {
                    self.cast.links[link].end_at(end, at, aside)
                }
                AnchorSource::Joint(joint) => self.cast.joints[joint].middle_at(at),
            };
            self.cast.units.point(place)
        };
        let anchors = self.cast.anchors.iter();
        anchors
            .map(|source| [place(*source, number), place(*source, number + 1)])
            .collect()
    }
}

/// Физика связи на этом шаге и держит ли она.
fn held_by(link: &Link, number: i64) -> (Option<&Physics>, Time, Holds) {
    let at = moment_of(number);
    let shown = link.shown_at(at);
    let clip = shown.unwrap_or(link.first());
    let holds = if link.steps().contains(&number) && shown.is_some() {
        Holds::Yes
    } else {
        Holds::No
    };
    (clip.physics(), clip.local_time(at), holds)
}

fn rope_moment(rope: &Link, number: i64, mass: f32) -> Moment {
    let steps = rope.steps();
    let motion = if !steps.contains(&number) {
        Motion::Absent
    } else if number == steps.start {
        // Узелки уже стоят по местам кадра: сдвигать их некуда.
        Motion::Released {
            from: Hold::default(),
            how: Release::AtRest,
            launch: [0.0; 3],
        }
    } else {
        Motion::Free
    };
    let (physics, local, _) = held_by(rope, number);
    let value = |knob| physics.map_or(0.0, |own| own.number_at(knob, local));
    let air = value(Knob::Air) / 100.0 * mass;
    Moment {
        motion,
        edges: match physics.map_or(HoldingEdges::None, Physics::edges) {
            HoldingEdges::Bottom => [true, false, false, false],
            HoldingEdges::All => [true; 4],
            HoldingEdges::None => [false; 4],
        },
        sizes: [1.0; 2],
        turns: Turns::Never,
        friction: value(Knob::Grip) / 100.0,
        bounce: 0.0,
        weight: value(Knob::Weight),
        windage: air,
        thickness: air * ROPE_CALMS,
        frame: [Hold::default(); 2],
        living: None,
        fragile: None,
    }
}
