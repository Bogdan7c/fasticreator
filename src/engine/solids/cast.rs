//! Все тела мира: чья это часть, какой формы и где у неё центр тяжести.
use super::{Units, actor::Actor};
use crate::{
    engine::plan::World,
    model::physics::{MeetingRule, PhysicsRole},
};
use physics::{Body, Form, Outline};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(super) struct Cast {
    pub(super) units: Units,
    /// Препятствия — первыми: сосед у тела бывает не один десяток, и пол среди них важнее прочих.
    pub(super) actors: Vec<Actor>,
    pub(super) forms: Vec<Form>,
    pub(super) bodies: Vec<CastBody>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CastBody {
    pub(super) actor: usize,
    /// Номер буквы или слова.
    pub(super) part: usize,
    pub(super) form: usize,
    /// Центр тяжести в точках самого предмета.
    pub(super) middle: [f32; 2],
}

impl Cast {
    pub(super) fn of(world: &World) -> Self {
        let units = Units::of(world.frame);
        let mut cast = Self {
            units,
            actors: Actor::gather(&world.members, world.frame),
            forms: Vec::new(),
            bodies: Vec::new(),
        };
        cast.actors
            .sort_by_key(|actor| actor.role != PhysicsRole::Obstacle);
        for (number, actor) in cast.actors.iter().enumerate() {
            for (part, rings) in actor.outlines().into_iter().enumerate() {
                let scaled = rings.map(|rings| in_units(&rings, units));
                let Some(form) = scaled.and_then(|rings| Form::new(&Outline::Rings(rings))) else {
                    continue;
                };
                let middle = units.on_frame(form.middle());
                // Одинаковые буквы делят одну форму: поле расстояний у них общее.
                let known = cast.forms.iter().position(|known| known.is_like(&form));
                let form = known.unwrap_or_else(|| {
                    cast.forms.push(form);
                    cast.forms.len() - 1
                });
                cast.bodies.push(CastBody {
                    actor: number,
                    part,
                    form,
                    middle: [middle.x, middle.y],
                });
            }
        }
        cast
    }

    pub(super) fn for_solver(&self) -> Vec<Body> {
        let bodies = self.bodies.iter();
        bodies
            .map(|body| Body {
                form: body.form,
                clip: body.actor,
            })
            .collect()
    }

    /// Кто сквозь кого проходит. Связь обоюдная: хватает слова одного из двоих.
    pub(super) fn strangers(&self) -> Vec<(usize, usize)> {
        let mut pairs = Vec::new();
        for (one, actor) in self.actors.iter().enumerate() {
            for (other, met) in self.actors.iter().enumerate().skip(one + 1) {
                if !actor.agrees_to_meet(met) || !met.agrees_to_meet(actor) {
                    pairs.push((one, other));
                }
            }
        }
        pairs
    }

    /// Отпечаток самих тел. Миры с разными отпечатками считают порознь с первого шага.
    pub(super) fn print(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for body in &self.bodies {
            (body.actor, body.part, body.form).hash(&mut hasher);
        }
        for form in &self.forms {
            form.print().hash(&mut hasher);
        }
        self.strangers().hash(&mut hasher);
        self.units.pixels.to_bits().hash(&mut hasher);
        hasher.finish()
    }
}

impl Actor {
    fn agrees_to_meet(&self, other: &Self) -> bool {
        let Some(physics) = self.pieces[0].clip.physics() else {
            return true;
        };
        let names = other.ids().any(|id| physics.named().contains(&id));
        match physics.meeting_rule() {
            MeetingRule::Everything => true,
            MeetingRule::Only => names,
            MeetingRule::Except => !names,
        }
    }
}

fn in_units(rings: &[Vec<[f32; 2]>], units: Units) -> Vec<Vec<[f32; 2]>> {
    let rings = rings.iter();
    rings
        .map(|ring| {
            let points = ring.iter();
            points
                .map(|point| point.map(|side| units.length(side)))
                .collect()
        })
        .collect()
}
