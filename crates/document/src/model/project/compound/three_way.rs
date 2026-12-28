//! Слияние составных клипов: сам список, их содержимое и виды.
use super::{Compound, Compounds, Look, Montage, SequenceId, looks::BaseClips};
use crate::model::{
    ids::CompoundId,
    inherit::{merge_listed, pick},
    project::{Place, merge_montage},
    shared::Shared,
};
use property::Id;
use std::collections::{BTreeMap, BTreeSet};

/// Содержимое одной графики у каждой из сторон: `[наше, было, их]`.
type Contents<'a> = [Option<&'a Shared<Montage>>; 3];
const OURS: usize = 0;
const THEIRS: usize = 2;

impl Compounds {
    /// Составные клипы двух правок. Длина, потоки и показанное снаружи здесь ещё прежние: их посчитают по содержимому.
    pub(in crate::model::project) fn merged(&self, then: &Self, now: &Self) -> Self {
        if self.is_same(then) {
            return now.clone();
        }
        if now.is_same(then) {
            return self.clone();
        }
        let shelf = [self, then, now].map(|side| &*side.shelf);
        let sequences: BTreeSet<SequenceId> =
            shelf[0].keys().chain(shelf[2].keys()).copied().collect();
        let montages: BTreeMap<SequenceId, Shared<Montage>> = sequences
            .into_iter()
            .filter_map(|sequence| {
                let sides = shelf.map(|shelf| shelf.get(&sequence).cloned());
                let montage = match sides {
                    [Some(own), Some(was), Some(now)] => merge_montage([own, was, now]),
                    [own, was, now] => pick(&own, &was, &now)?,
                };
                Some((sequence, montage))
            })
            .collect();
        let lists = [self, then, now].map(|side| side.list.as_slice());
        let list = merge_listed(
            lists,
            |one| one.id,
            |own, was, now| {
                let sequence = SequenceId::Compound(own.id);
                let contents = shelf.map(|shelf| shelf.get(&sequence));
                merge_compound([own, was, now], contents, montages.get(&sequence))
            },
        );
        Self {
            list: list.into(),
            shelf: montages.into(),
            faces: self.faces.clone(),
        }
    }
}

fn merge_compound(
    [own, was, now]: [&Compound; 3],
    contents: Contents<'_>,
    merged: Option<&Shared<Montage>>,
) -> Compound {
    // Вид помнит клипы целиком, поэтому каждый сперва ставят на общую новую основу и только потом сводят.
    let bases = contents.map(clips_of);
    let base = clips_of(merged);
    let lists = [own, was, now].map(|one| one.looks.as_slice());
    let mut looks = merge_listed(lists, Look::id, |own, was, now| {
        Look::merged([own, was, now], &bases, &base)
    });
    // Вид, который завёл один, стоит на основе, которую тем временем мог поменять другой.
    for look in &mut looks {
        let has = |side: &Compound| side.looks().iter().any(|known| known.id() == look.id());
        let at = if has(own) { OURS } else { THEIRS };
        if !has(was) {
            look.rebase([&bases[at], &base]);
        }
    }
    // Перечислены все поля: забытое новое поле не соберётся.
    Compound {
        id: now.id,
        name: pick(&own.name, &was.name, &now.name),
        length: pick(&own.length, &was.length, &now.length),
        streams: pick(&own.streams, &was.streams, &now.streams),
        file: pick(&own.file, &was.file, &now.file),
        outside: pick(&own.outside, &was.outside, &now.outside),
        ends: pick(&own.ends, &was.ends, &now.ends),
        looks,
        chart: pick(&own.chart, &was.chart, &now.chart),
        frame: pick(&own.frame, &was.frame, &now.frame),
        template: pick(&own.template, &was.template, &now.template),
    }
}

/// Клипы монтажа по номерам.
pub(super) fn clips_of(montage: Option<&Shared<Montage>>) -> BaseClips<'_> {
    let tracks = montage.into_iter().flat_map(|montage| &montage.tracks);
    let clips = tracks.flat_map(super::Track::clips);
    clips.map(|clip| (clip.id(), clip)).collect()
}

/// Место вида `look` графики `compound`.
pub(super) fn look_at(compound: CompoundId, look: Id) -> Place {
    Place {
        look: Some(look),
        ..Place::of(SequenceId::Compound(compound))
    }
}
