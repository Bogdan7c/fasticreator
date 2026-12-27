//! Один документ в двух видах: каким он хранится и под звуком.
//!
//! Под звуком клипы держат услышанное: ответ на вопрос «где клип» дают они сами. Документ этого не хранит, иначе ответ
//! службы переписывал бы снимок. Оба вида делят клипы, до которых звуку нет дела, а остальные берут готовыми из уже
//! известной пары: раздавать звук тысяче клипов после каждой правки незачем.
use super::{Clip, Project, Shared, Track, compound::Montage};
use crate::model::{ids::ClipId, knowledge::Knowledge};
use std::collections::HashMap;

/// Клипы, которые в двух видах одного документа лежат порознь: каким он был и каким станет.
type Twins<'a> = HashMap<ClipId, (&'a Clip, &'a Clip)>;

impl Project {
    /// Этот документ под звуком. `known` — уже разобранный документ, хранимый и под звуком: общее берут у него.
    pub(in crate::model) fn put_under_sound(
        &self,
        known: Option<(&Self, &Self)>,
        knowledge: &Knowledge,
    ) -> Self {
        let mut heard = self.clone();
        if let Some(known) = known {
            heard.take_untouched(known);
        }
        heard.tie_together(knowledge);
        heard
    }

    /// Этот документ без услышанного. `known` — документ до правки, под звуком и хранимый.
    pub(in crate::model) fn without_sound(&self, known: (&Self, &Self)) -> Self {
        let mut stored = self.clone();
        stored.take_untouched(known);
        stored.forget_heard_in_looks();
        stored.tie_together(&Knowledge::default());
        stored
    }

    /// Тот же документ, который нумерует новое так же, как `other`.
    #[must_use]
    pub(in crate::model) fn with_numbers_of(self, other: &Self) -> Self {
        Self {
            ids: other.ids.clone(),
            ..self
        }
    }

    /// Клипы, которые с `was` не изменились, становятся такими, какими они лежат в `wanted`. Это один документ в двух видах,
    /// и клипы в них стоят на тех же местах.
    fn take_untouched(&mut self, (was, wanted): (&Self, &Self)) {
        if self.open_sequence() == was.open_sequence() {
            take_montage(&mut self.montage, (&was.montage, &wanted.montage));
        }
        self.compounds
            .take_untouched((&was.compounds, &wanted.compounds));
    }
}

pub(super) fn take_montage(
    own: &mut Shared<Montage>,
    (was, wanted): (&Shared<Montage>, &Shared<Montage>),
) {
    if was.is_same(wanted) {
        return;
    }
    if own.is_same(was) {
        *own = wanted.clone();
        return;
    }
    let twins = twins_of(&was.tracks, &wanted.tracks);
    let is_untouched = |clip: &Clip| {
        let known = twins.get(&clip.id);
        known.is_some_and(|(was, _)| was.is_same(clip))
    };
    let has_any = |track: &Track| track.clips.iter().any(is_untouched);
    if !own.tracks.iter().any(has_any) {
        return;
    }
    let tracks = own.tracks.iter_mut();
    for clip in tracks
        .filter(|track| has_any(track))
        .flat_map(|track| &mut track.clips)
    {
        if is_untouched(clip) {
            *clip = twins[&clip.id].1.clone();
        }
    }
    let same_rows = own.tracks.iter_mut().zip(&wanted.tracks);
    for (track, wanted) in same_rows.filter(|(track, wanted)| track.id == wanted.id) {
        track.0.rejoin(&wanted.0);
    }
}

fn twins_of<'a>(was: &'a [Track], wanted: &'a [Track]) -> Twins<'a> {
    let rows = was.iter().zip(wanted);
    let apart = rows.filter(|(was, wanted)| !was.is_same(wanted));
    let clips = apart.flat_map(|(was, wanted)| was.clips.iter().zip(&wanted.clips));
    let clips = clips.filter(|(was, wanted)| !was.is_same(wanted));
    clips.map(|(was, wanted)| (was.id, (was, wanted))).collect()
}

#[cfg(test)]
#[path = "under_sound_tests.rs"]
mod tests;
