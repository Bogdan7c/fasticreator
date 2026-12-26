//! Все тела мира: чья это часть, какой формы и где у неё центр тяжести.
use super::{
    Units,
    actor::{Actor, step_at},
    films::{Film, Rings, STEPS_PER_FRAME, Shooting},
};
use crate::{
    engine::plan::World,
    model::{
        ids::ClipId,
        physics::{MeetingRule, PhysicsRole},
    },
};
use physics::{Body, Form, Living, Outline};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

pub(super) struct Cast {
    pub(super) units: Units,
    /// Препятствия — первыми: сосед у тела бывает не один десяток, и пол среди них важнее прочих.
    pub(super) actors: Vec<Actor>,
    pub(super) forms: Vec<Form>,
    pub(super) bodies: Vec<CastBody>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CastBody {
    pub(super) actor: usize,
    /// Номер буквы или слова.
    pub(super) part: usize,
    pub(super) form: usize,
    /// Центр тяжести в точках самого предмета.
    pub(super) middle: [f32; 2],
    /// Форма у него на каждом кадре своя.
    pub(super) living: Option<LivingForms>,
}

/// Снятые силуэты по клипам.
pub(super) type Films = HashMap<ClipId, Arc<Film>>;

/// Формы предмета, который меняется на глазах: по одной на кадр силуэта.
#[derive(Debug, Clone, PartialEq, Hash)]
pub(super) struct LivingForms {
    /// Номер первого кадра.
    first: i64,
    /// `None` — на этом кадре предмета не видно.
    forms: Vec<Option<usize>>,
}

impl LivingForms {
    /// Между какими формами силуэт на этом шаге. `None` — его не видно.
    pub(super) fn at(&self, step: i64) -> Option<Living> {
        let frame = step.div_euclid(STEPS_PER_FRAME);
        let form = |frame: i64| {
            let place = usize::try_from(frame - self.first).ok()?;
            *self.forms.get(place)?
        };
        let (now, next) = (form(frame), form(frame + 1));
        // Предмет вошёл в кадр или вышел из него: перетекать форме не во что.
        let one = now.or(next)?;
        let part = |step: i64| (step - frame * STEPS_PER_FRAME) as f32 / STEPS_PER_FRAME as f32;
        Some(Living {
            between: [now.unwrap_or(one), next.unwrap_or(one)],
            parts: [part(step), part(step + 1)],
        })
    }
}

/// Кто участвует в мире и когда он идёт. Форм ещё нет: часть из них надо сначала снять.
pub(super) struct Troupe {
    units: Units,
    actors: Vec<Actor>,
    /// Первый и последний шаг.
    pub(super) span: (i64, i64),
}

impl Troupe {
    /// `None` — падать некому.
    pub(super) fn of(world: &World) -> Option<Self> {
        let mut actors = Actor::gather(&world.members, world.frame);
        actors.sort_by_key(|actor| actor.role != PhysicsRole::Obstacle);
        let falling = || {
            let actors = actors.iter();
            actors.filter_map(|actor| Some((actor.released()?, actor.end()?)))
        };
        // Лишний шаг перед первым отпусканием: по нему видно, с какой скоростью тело вели.
        let first = falling().map(|(released, _)| released).min()? - 1;
        let last = falling().map(|(_, end)| step_at(end).0).max()? + 1;
        Some(Self {
            units: Units::of(world.frame),
            span: (first, last.max(first + 1)),
            actors,
        })
    }

    pub(super) fn shootings(&self) -> Vec<(ClipId, Shooting)> {
        let actors = self.actors.iter();
        actors
            .flat_map(|actor| actor.shootings(self.span))
            .collect()
    }

    /// Собирает тела, когда все силуэты сняты.
    pub(super) fn into_cast(self, films: &Films) -> Cast {
        let (first, last) = self.span;
        let mut cast = Cast {
            units: self.units,
            actors: self.actors,
            forms: Vec::new(),
            bodies: Vec::new(),
        };
        let frames = first.div_euclid(STEPS_PER_FRAME)..last.div_euclid(STEPS_PER_FRAME) + 2;
        let mut forms = Vec::new();
        for (number, actor) in cast.actors.iter().enumerate() {
            if let Some(rings) = actor.living(films, frames.clone()) {
                let living = LivingForms {
                    first: frames.start,
                    forms: living_forms(&mut forms, rings, self.units),
                };
                let Some(form) = living.forms.iter().flatten().next() else {
                    continue;
                };
                cast.bodies.push(CastBody {
                    actor: number,
                    part: 0,
                    form: *form,
                    middle: [0.0; 2],
                    living: Some(living),
                });
                continue;
            }
            for (part, rings) in actor.outlines(films).into_iter().enumerate() {
                let scaled = rings.map(|rings| in_units(&rings, self.units));
                let Some(form) = scaled.and_then(|rings| Form::new(&Outline::Rings(rings))) else {
                    continue;
                };
                let middle = self.units.on_frame(form.middle());
                // Одинаковые буквы делят одну форму: поле расстояний у них общее.
                let known = forms.iter().position(|known: &Form| known.is_like(&form));
                let form = known.unwrap_or_else(|| {
                    forms.push(form);
                    forms.len() - 1
                });
                cast.bodies.push(CastBody {
                    actor: number,
                    part,
                    form,
                    middle: [middle.x, middle.y],
                    living: None,
                });
            }
        }
        cast.forms = forms;
        cast
    }
}

/// Формы силуэта. Предмет, который замер, на всех кадрах делит одну.
fn living_forms(
    forms: &mut Vec<Form>,
    frames: Vec<Option<Rings>>,
    units: Units,
) -> Vec<Option<usize>> {
    let mut last: Option<usize> = None;
    let frames = frames.into_iter().map(|rings| {
        let form = Form::of_silhouette(&in_units(&rings?, units))?;
        if let Some(last) = last.filter(|last| forms[*last].is_like(&form)) {
            return Some(last);
        }
        forms.push(form);
        last = Some(forms.len() - 1);
        last
    });
    frames.collect()
}

impl Cast {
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
            (body.actor, body.part, body.form, &body.living).hash(&mut hasher);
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
