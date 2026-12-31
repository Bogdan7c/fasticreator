//! Что из прежнего расчёта пригодилось новому и почему остальное считают заново.
//!
//! Решают это отпечатки того, что расчёт получает на вход: тел с их силуэтами и записей шагов. Здесь решение только называют словами: для
//! чтения `engine.physics` и для журнала.
use super::{
    actor::moment_of,
    cast::{Cast, CastBody, Strip},
    limp::Owner,
    rig::Layout,
    track::{Course, Reusable},
};
use crate::{
    model::{
        ids::ClipId,
        physics::{Basis, Recount},
        time::Time,
    },
    plan::{World, track::PlaybackClip},
};
use physics::Form;
use std::{
    collections::{BTreeMap, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
    ptr,
};
use trace::{Causes, Label, Level, Subsystem, Value};

static COMPARED: Label = Label::new(Subsystem::Physics, Level::Events, "physics.compared")
    .with_values(&["because", "kept_steps", "steps", "clip"]);
static SAME_WORLD: Label = Label::new(Subsystem::Physics, Level::Events, "physics.same_world");

/// Силуэт каждого клипа, каким его получил расчёт. Препятствия тоже здесь: лента о них ничего не помнит, а толкают они всех.
pub(super) fn silhouettes(cast: &Cast) -> BTreeMap<ClipId, u64> {
    let (bodies, strips) = (cast.bodies.iter(), cast.strips.iter());
    let prints = prints_of(&cast.forms, cast.actors.len(), bodies, strips);
    let actors = cast.actors.iter().zip(prints);
    actors
        .flat_map(|(actor, print)| actor.ids().map(move |clip| (clip, print)))
        .collect()
}

/// Отпечатки предметов по их номерам. Тел бывают тысячи, поэтому каждое смотрят один раз: оно само знает, чьё оно.
pub(super) fn prints_of<'a>(
    forms: &[Form],
    owners: usize,
    bodies: impl Iterator<Item = &'a CastBody>,
    strips: impl Iterator<Item = &'a Strip>,
) -> Vec<u64> {
    let forms: Vec<u64> = forms.iter().map(Form::print).collect();
    let print_of = |form: usize| forms.get(form).copied();
    let mut prints = vec![DefaultHasher::new(); owners];
    for body in bodies {
        let Some(print) = prints.get_mut(body.actor) else {
            continue;
        };
        (body.part, print_of(body.form)).hash(print);
        if let Some(living) = &body.living {
            living.first.hash(print);
            let forms = living.forms.iter();
            forms.for_each(|form| form.and_then(print_of).hash(print));
        }
    }
    for strip in strips {
        // Верёвки, вещество и рябь силуэта не имеют.
        let Owner::Actor(number) = strip.owner else {
            continue;
        };
        if let Some(print) = prints.get_mut(number) {
            let spots = strip.knots.iter().flat_map(|knot| knot.spot);
            spots.for_each(|number| number.to_bits().hash(print));
        }
    }
    prints.iter().map(Hasher::finish).collect()
}

/// Сравнивает мир с прежним, оставляет итог при расчёте и пишет его в журнал. `ready` — то, что взято готовым.
pub(super) fn settle(
    (course, before): (&Course, Option<&Course>),
    layout: &Layout,
    ready: Option<&Reusable>,
    causes: &Causes,
) {
    // Возвращают выброшенный кусок ленты: мир тот же, и почему его посчитали, уже сказано.
    if before.is_some_and(|before| ptr::eq(before, course)) {
        return;
    }
    let basis = before
        .and_then(|before| against((course, before), layout, ready))
        .unwrap_or_else(|| alone(Recount::First, None));
    note(&basis, layout, ready.map_or(0, Reusable::length), causes);
    // Правка до физики не дошла: клип стал прозрачнее, а падает так же. Прежний сбой от неё новым не станет.
    if matches!(basis.reason, Recount::Unfinished | Recount::Nothing)
        && let Some(before) = before
    {
        course.may_repeat(before.progress().break_number());
    }
    course.rests_on(basis);
}

/// Расчёт прочитан из файла целиком: сравнивать нечего.
pub(super) fn settle_read(course: &Course, layout: &Layout, causes: &Causes) {
    let basis = alone(Recount::Kept, Some(moment_of(layout.last)));
    note(&basis, layout, layout.steps(), causes);
    course.rests_on(basis);
}

const fn alone(reason: Recount, kept_until: Option<Time>) -> Basis {
    Basis {
        reason,
        kept_until,
        reshaped: Vec::new(),
        edited: Vec::new(),
    }
}

/// `None` — прежний мир ещё сам собирал тела, и сравнить не с чем.
fn against(
    (course, before): (&Course, &Course),
    layout: &Layout,
    ready: Option<&Reusable>,
) -> Option<Basis> {
    let old = before.progress().layout()?.clone();
    let kept = ready.map_or(0, Reusable::length);
    let reshaped = layout.silhouettes.iter().filter(|(clip, print)| {
        let known = old.silhouettes.get(clip);
        known.is_some_and(|known| known != *print)
    });
    Some(Basis {
        reason: match ready {
            None => Recount::Bodies,
            Some(ready) if ready.has_diverged => Recount::Steps,
            Some(_) if kept == layout.steps() => Recount::Nothing,
            Some(_) => Recount::Unfinished,
        },
        kept_until: (kept > 0).then(|| moment_of(layout.first + kept as i64)),
        reshaped: reshaped.map(|(clip, _)| *clip).collect(),
        edited: course.world.edited_since(&before.world),
    })
}

fn note(basis: &Basis, layout: &Layout, kept: usize, causes: &Causes) {
    // Место под числа в записи одно на всех: остальных называет `engine.physics`.
    let first = basis.reshaped.first().map_or(0, |clip| clip.value());
    trace::event(&COMPARED)
        .caused_by_all(causes)
        .value(Value::code(code_of(basis.reason)))
        .value(Value::count(kept as u64))
        .value(Value::count(layout.steps() as u64))
        .value(Value::count(first))
        .send();
}

/// Мир тот же, что уже посчитан или считается: правка до физики не дошла вовсе.
pub(super) fn note_same_world(causes: &Causes) {
    trace::event(&SAME_WORLD).caused_by_all(causes).send();
}

/// Код причины в журнале. Описан в `docs/core/events.md` и не меняется.
const fn code_of(reason: Recount) -> i64 {
    match reason {
        Recount::First => 0,
        Recount::Kept => 1,
        Recount::Nothing => 2,
        Recount::Steps => 3,
        Recount::Bodies => 4,
        Recount::Unfinished => 5,
    }
}

impl World {
    /// Клипы этого мира, которых в прежнем не было или которые в нём были другими.
    fn edited_since(&self, before: &Self) -> Vec<ClipId> {
        let known: HashMap<ClipId, &PlaybackClip> =
            before.clips().map(|clip| (clip.id(), clip)).collect();
        let edited = self
            .clips()
            .filter(|clip| known.get(&clip.id()).is_none_or(|known| *known != *clip));
        let mut edited: Vec<_> = edited.map(PlaybackClip::id).collect();
        edited.sort_unstable();
        edited.dedup();
        edited
    }

    fn clips(&self) -> impl Iterator<Item = &PlaybackClip> {
        let members = self.members.iter().map(|member| &member.clip);
        let others = [
            &self.forces,
            &self.links,
            &self.joints,
            &self.matters,
            &self.rippled,
        ];
        members.chain(others.into_iter().flatten())
    }
}
