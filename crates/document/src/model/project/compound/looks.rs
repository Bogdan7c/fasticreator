//! Виды графики: тёмная и светлая плашка одним содержимым.
//!
//! Первый вид — само содержимое. Остальные помнят только те клипы, которые в них другие. Состав, порядок и
//! время клипов у всех видов общие.
//!
//! Какой вид правят, говорит место (`place.rs`), как и открытый монтаж: в файл он не идёт.
mod merged;

use super::{Clip, Compound, Project, SequenceId, Track};
use crate::model::weight::{PartsApart, weighs};
use crate::model::{
    difference::compares,
    ids::{ClipId, CompoundId, IdAllocator},
    inherit::Way,
    knowledge::Knowledge,
    outside::{FaceKnob, OutsideValue},
    project::{ClipOpError, EditOutcome},
    time::Time,
};
pub(super) use merged::BaseClips;
use property::{Choice, ChoiceOption, Id, Knob, KnobValue};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Имя ручки, которой копия выбирает вид. Имена остальных ручек начинаются с того, что они меняют, поэтому
/// с ним не совпадут.
const LOOK_KNOB: &str = "look";

/// Начало имени вида.
const LOOK: &str = "look";

/// Один вид графики.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    id: Id,
    name: String,
    /// Клипы, какими их видно в этом виде. У первого вида список всегда пуст.
    clips: BTreeMap<ClipId, Clip>,
}

compares!(Look { name; id, clips });

impl Look {
    pub(in crate::model) const fn restored(
        id: Id,
        name: String,
        clips: BTreeMap<ClipId, Clip>,
    ) -> Self {
        Self { id, name, clips }
    }

    pub const fn id(&self) -> Id {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Клипы, которые в этом виде другие.
    pub fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.clips.values()
    }

    pub(super) fn clips_mut(&mut self) -> impl Iterator<Item = &mut Clip> {
        self.clips.values_mut()
    }

    pub(in crate::model::project) fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips.get(&id)
    }

    /// Этот же вид у независимой копии графики.
    pub(super) fn for_copy(self, copies: &[(Clip, Clip)], ids: &mut IdAllocator) -> Self {
        let clips = self.clips.values();
        let clips = clips.filter_map(|clip| clip.numbered_as(copies, ids));
        Self {
            clips: clips.map(|clip| (clip.id, clip)).collect(),
            ..self
        }
    }

    /// Клипы, не тронутые со времени `was`, становятся такими, какими лежат в `wanted`.
    pub(super) fn take_untouched(&mut self, (was, wanted): (&Self, &Self)) {
        for (id, own) in &mut self.clips {
            let is_untouched = was.clip(*id).is_some_and(|was| was.is_same(own));
            if let Some(wanted) = wanted.clip(*id).filter(|_| is_untouched) {
                *own = wanted.clone();
            }
        }
    }

    fn drops_unknown(&mut self, base: &HashMap<ClipId, &Clip>) {
        self.clips.retain(|id, own| {
            base.get(id).is_some_and(|now| {
                own.stand_like(now);
                own != *now
            })
        });
    }
}

/// Правка списка видов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookEdit {
    /// Новый вид, пока такой же, как `like`.
    Add { like: Option<Id> },
    /// Пустое имя не принимается.
    Rename { look: Id, name: String },
    /// Клипы в этом виде снова такие же, как в первом.
    Forget { look: Id, clips: Vec<ClipId> },
    /// Копии, которые его показывали, возвращаются к первому.
    Remove(Id),
}

impl Compound {
    /// Виды по порядку показа. Пусто — вид один.
    pub fn looks(&self) -> &[Look] {
        &self.looks
    }

    /// Вид, который хранит отличия. Первый вид — само содержимое, и отдельно его нет.
    pub(in crate::model::project) fn own_look(&self, id: Id) -> Option<&Look> {
        self.looks.iter().skip(1).find(|look| look.id == id)
    }

    fn look_mut(&mut self, id: Id) -> Option<&mut Look> {
        self.looks.iter_mut().find(|look| look.id == id)
    }

    /// Ручка, которой копия выбирает вид. `None` — выбирать не из чего.
    pub(in crate::model::project) fn look_knob(&self) -> Option<FaceKnob> {
        let first = self.looks.first().filter(|_| self.looks.len() > 1)?;
        let options = self.looks.iter().map(|look| ChoiceOption {
            id: look.id,
            name: look.name.clone(),
        });
        let id = look_knob_id()?;
        let choice = Choice::new(options.collect(), first.id)?;
        Some(FaceKnob {
            id,
            name: "Look".to_owned(),
            home: OutsideValue::Knob(KnobValue::Choice(first.id)),
            knob: Some(Knob::choice(id, "Look", choice)),
        })
    }

    /// Название нового вида, какого ещё нет.
    fn fresh_look_name(&self) -> Option<String> {
        let next = self.looks.len().max(1) + 1;
        let mut names = (next..).map(|number| format!("Look {number}"));
        names.find(|name| self.looks.iter().all(|look| look.name != *name))
    }
}

pub(in crate::model::project) fn look_knob_id() -> Option<Id> {
    Id::new(LOOK_KNOB)
}

/// Вид, который выбрала копия.
pub(in crate::model::project) fn chosen_look(changes: &[(Id, OutsideValue)]) -> Option<Id> {
    let knob = look_knob_id()?;
    changes.iter().find_map(|(id, value)| match value {
        OutsideValue::Knob(KnobValue::Choice(look)) if *id == knob => Some(*look),
        _ => None,
    })
}

impl Clip {
    /// Вид графики, который копия показывает, пока на нём нет ключей.
    pub fn look(&self) -> Option<Id> {
        match self.outside()?.constant(look_knob_id()?)? {
            KnobValue::Choice(look) => Some(look),
            _ => None,
        }
    }

    /// Вид, который копия показывает в момент `at`.
    pub fn look_at(&self, at: Time) -> Option<Id> {
        let outside = self.outside()?;
        match outside.value_at(look_knob_id()?, self.local_time(at))? {
            KnobValue::Choice(look) => Some(look),
            _ => None,
        }
    }
}

impl Project {
    fn open_compound(&self) -> Option<&Compound> {
        match self.open_sequence() {
            SequenceId::Compound(compound) => self.compound(compound),
            SequenceId::Root => None,
        }
    }

    pub(super) fn open_compound_mut(&mut self) -> Option<&mut Compound> {
        match self.open_sequence() {
            SequenceId::Compound(compound) => self.compounds.find_mut(compound),
            SequenceId::Root => None,
        }
    }

    /// Вид, который сейчас правят, если он не первый.
    pub fn worn_look(&self) -> Option<&Look> {
        self.open_compound()?.own_look(self.standing.place.look?)
    }

    /// Виды графики, которая открыта в `sequence`. Пусто — вид один.
    pub(in crate::model::project) fn looks_of(&self, sequence: SequenceId) -> &[Look] {
        let compound = match sequence {
            SequenceId::Compound(compound) => self.compound(compound),
            SequenceId::Root => None,
        };
        compound.map_or(&[], Compound::looks)
    }

    /// Открывает вид открытой графики. Вид, которого нет, — первый.
    pub(in crate::model::project) fn wear_look(&mut self, look: Option<Id>) {
        self.standing.place.look = look;
        self.standing.place.look = self.worn_look().map(Look::id);
    }

    /// Документ, каким его видно и правят в открытом виде и формате. `None` — открыты первый вид и основной
    /// кадр, и документ таким уже и показан.
    #[must_use]
    pub(in crate::model) fn seen(&self, knowledge: &Knowledge) -> Option<Self> {
        if let Some(shown) = self.seen_in_format(knowledge) {
            return Some(shown);
        }
        let look = self.worn_look()?.id;
        let mut seen = self.dressed_in(look);
        seen.standing.beneath = Some(self.montage.clone());
        // Правка этой копии виды не трогает: так примеряют эффект под указателем.
        seen.standing.is_one_look = true;
        seen.standing.place.look = Some(look);
        seen.tie_together(knowledge);
        Some(seen)
    }

    /// Открытое содержимое в виде `look`.
    pub(super) fn dressed_in(&self, look: Id) -> Self {
        let mut dressed = self.clone();
        dressed.put_on(look);
        dressed
    }

    /// Надевает вид на открытое содержимое.
    pub(super) fn put_on(&mut self, look: Id) {
        let own = self
            .open_compound()
            .and_then(|compound| compound.own_look(look));
        let Some(own) = own.map(|look| look.clips.clone()) else {
            return;
        };
        for clip in self.clips_where(|clip| own.contains_key(&clip.id)) {
            if let Some(own) = own.get(&clip.id) {
                *clip = own.clone();
            }
        }
        self.standing.place.look = None;
    }

    /// Этот же клип в первом виде. `None` — открыт первый вид, или такого клипа в нём нет.
    pub fn clip_beneath(&self, clip: ClipId) -> Option<&Clip> {
        let beneath = self.standing.beneath.as_ref()?;
        beneath.tracks.iter().find_map(|track| track.clip(clip))
    }

    /// Запоминает, чем вид `look` отличается: `seen` — документ, каким он в этом виде стал.
    pub(super) fn keep_look(&mut self, look: Id, seen: &Self) {
        let tracks = self.tracks().iter().zip(seen.tracks());
        let own = tracks.flat_map(|(base, seen)| base.clips.iter().zip(&seen.clips));
        let own: BTreeMap<ClipId, Clip> = own
            .filter(|(base, seen)| !seen.looks_like(base))
            .map(|(base, seen)| {
                let mut own = seen.clone();
                own.stand_like(base);
                (base.id, own)
            })
            .collect();
        let entry = self.open_compound_mut();
        if let Some(look) = entry.and_then(|compound| compound.look_mut(look)) {
            look.clips = own;
        }
    }

    /// Доводит правку содержимого до остальных видов: что вид не менял, то он берёт из новой основы.
    pub(super) fn pass_to_looks(&mut self, before: &Self) {
        let with_looks: Vec<CompoundId> = self
            .compounds()
            .iter()
            .filter(|compound| compound.looks.len() > 1)
            .map(Compound::id)
            .collect();
        let is_same_list = self.compounds.list.is_same(&before.compounds.list);
        for compound in with_looks {
            let sequence = SequenceId::Compound(compound);
            let montages = self.montage(sequence).zip(before.montage(sequence));
            // Ни содержимое, ни сами виды правка не тронула: доводить нечего.
            if is_same_list && montages.is_some_and(|(now, then)| now.is_same(&then)) {
                continue;
            }
            let clips_of = |project: &Self| -> HashMap<ClipId, Clip> {
                let montage = project.montage(sequence).into_iter();
                let clips = montage.flat_map(|montage| montage.clips());
                clips.map(|clip| (clip.id(), clip.clone())).collect()
            };
            let (then, now) = (clips_of(before), clips_of(self));
            let Some(entry) = self.compounds.find_mut(compound) else {
                continue;
            };
            let base: HashMap<ClipId, &Clip> = now.iter().map(|(id, clip)| (*id, clip)).collect();
            for look in entry.looks.iter_mut().skip(1) {
                for (id, own) in &mut look.clips {
                    if let (Some(then), Some(now)) = (then.get(id), now.get(id))
                        && then != now
                    {
                        *own = own.inherited(then, now, Way::Look);
                    }
                }
                look.drops_unknown(&base);
            }
        }
    }

    /// Клипы видов, у которых есть что менять, во всех графиках сразу. Остальные даже не отделяются от соседних снимков.
    pub(in crate::model::project) fn look_clips_where(
        &mut self,
        has_work: impl Fn(&Clip) -> bool + Copy,
    ) -> impl Iterator<Item = &mut Clip> {
        let has_any = |entry: &Compound| entry.looks.iter().flat_map(Look::clips).any(has_work);
        let entries = if self.compounds().iter().any(has_any) {
            self.compounds.list.as_mut_slice()
        } else {
            &mut []
        };
        let looks = entries.iter_mut().flat_map(|entry| &mut entry.looks);
        looks
            .flat_map(|look| look.clips.values_mut())
            .filter(move |clip| has_work(clip))
    }

    pub(in crate::model::project) fn look_clip_mut(
        &mut self,
        sequence: SequenceId,
        look: Id,
        clip: ClipId,
    ) -> Option<&mut Clip> {
        let SequenceId::Compound(compound) = sequence else {
            return None;
        };
        let look = self.compounds.find_mut(compound)?.look_mut(look)?;
        look.clips.get_mut(&clip)
    }

    /// Приводит виды графики в согласие с основой: их клипы стоят там же, где её клипы, а ничем от неё не отличающийся
    /// клип виду не нужен. Основа меняется и сама, без правки вида: ушла вынесенная ручка, запеклась связь.
    pub(in crate::model::project) fn settle_looks(&mut self, compound: CompoundId) {
        let looks = self.looks_of(SequenceId::Compound(compound));
        let mut others = looks.iter().skip(1).peekable();
        if others.peek().is_none() {
            return;
        }
        let wanted: BTreeSet<ClipId> = others.flat_map(|look| look.clips.keys().copied()).collect();
        let montage = self.montage(SequenceId::Compound(compound)).into_iter();
        let clips = montage.flat_map(|montage| montage.clips());
        let clips = clips.filter(|clip| wanted.contains(&clip.id));
        let base: HashMap<ClipId, Clip> = clips.map(|clip| (clip.id, clip.clone())).collect();
        let is_settled = |(id, own): (&ClipId, &Clip)| {
            base.get(id)
                .is_some_and(|now| own.is_placed_like(now) && own != now)
        };
        if looks[1..]
            .iter()
            .all(|look| look.clips.iter().all(is_settled))
        {
            return;
        }
        let base: HashMap<ClipId, &Clip> = base.iter().map(|(id, clip)| (*id, clip)).collect();
        if let Some(entry) = self.compounds.find_mut(compound) {
            for look in entry.looks.iter_mut().skip(1) {
                look.drops_unknown(&base);
            }
        }
    }

    /// Виды из файла. Один вид — это само содержимое, и список ему не нужен.
    pub(in crate::model::project) fn set_looks(&mut self, compound: CompoundId, looks: Vec<Look>) {
        if looks.len() < 2 {
            return;
        }
        let montage = self.montage(SequenceId::Compound(compound)).into_iter();
        let clips = montage.flat_map(|montage| montage.clips());
        let base: HashMap<ClipId, Clip> = clips.map(|clip| (clip.id(), clip.clone())).collect();
        let base: HashMap<ClipId, &Clip> = base.iter().map(|(id, clip)| (*id, clip)).collect();
        if let Some(entry) = self.compounds.find_mut(compound) {
            entry.looks = looks;
            for (place, look) in entry.looks.iter_mut().enumerate() {
                if place == 0 {
                    look.clips.clear();
                }
                look.drops_unknown(&base);
            }
        }
    }

    pub(crate) fn edit_looks(
        &mut self,
        compound: CompoundId,
        edit: LookEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let entry = self
            .compounds
            .find_mut(compound)
            .ok_or(ClipOpError::CompoundNotFound)?;
        match edit {
            LookEdit::Add { like } => {
                if entry.looks.is_empty() {
                    let first = self.ids.name(LOOK).ok_or(ClipOpError::LookNotFound)?;
                    let first = Look::restored(first, "Look 1".to_owned(), BTreeMap::new());
                    entry.looks.push(first);
                }
                let id = self.ids.name(LOOK).ok_or(ClipOpError::LookNotFound)?;
                let name = entry.fresh_look_name().ok_or(ClipOpError::LookNotFound)?;
                let clips = like.and_then(|like| entry.own_look(like));
                let clips = clips.map(|look| look.clips.clone()).unwrap_or_default();
                entry.looks.push(Look::restored(id, name, clips));
                Ok(EditOutcome::Changed)
            }
            LookEdit::Rename { look, name } => {
                let name = name.trim();
                let known = entry.look_mut(look).ok_or(ClipOpError::LookNotFound)?;
                if name.is_empty() || known.name == name {
                    return Ok(EditOutcome::Unchanged);
                }
                name.clone_into(&mut known.name);
                Ok(EditOutcome::Changed)
            }
            LookEdit::Forget { look, clips } => {
                let known = entry.look_mut(look).ok_or(ClipOpError::LookNotFound)?;
                let before = known.clips.len();
                known.clips.retain(|id, _| !clips.contains(id));
                Ok(EditOutcome::of(known.clips.len() != before))
            }
            LookEdit::Remove(look) => self.remove_look(compound, look),
        }
    }

    fn remove_look(&mut self, compound: CompoundId, look: Id) -> Result<EditOutcome, ClipOpError> {
        let entry = self.compound(compound);
        let entry = entry.ok_or(ClipOpError::CompoundNotFound)?;
        let place = entry.looks.iter().position(|known| known.id == look);
        let place = place.ok_or(ClipOpError::LookNotFound)?;
        // Ушёл первый — содержимым становится следующий, а остальные считают отличия уже от него.
        if place == 0 {
            self.stand_on_next_look(compound)?;
        }
        if let Some(entry) = self.compounds.find_mut(compound) {
            entry.looks.retain(|known| known.id != look);
            if entry.looks.len() < 2 {
                entry.looks.clear();
            }
        }
        self.wear_look(self.standing.place.look);
        self.forget_look(compound, look)?;
        Ok(EditOutcome::Changed)
    }

    fn stand_on_next_look(&mut self, compound: CompoundId) -> Result<(), ClipOpError> {
        let sequence = SequenceId::Compound(compound);
        let stood = self.in_sequence(sequence, |project| {
            let looks = project.open_compound().map(|entry| entry.looks.clone());
            let looks: Vec<Id> = looks.iter().flatten().skip(1).map(Look::id).collect();
            let Some(next) = looks.first().copied() else {
                return;
            };
            let seen = looks.iter().skip(1);
            let seen: Vec<_> = seen
                .map(|look| (*look, project.dressed_in(*look)))
                .collect();
            project.put_on(next);
            if let Some(next) = project
                .open_compound_mut()
                .and_then(|entry| entry.look_mut(next))
            {
                next.clips.clear();
            }
            for (look, seen) in seen {
                project.keep_look(look, &seen);
            }
        });
        stood.map_err(|_| ClipOpError::CompoundNotFound)
    }

    /// Копии, которые показывали убранный вид, показывают первый.
    fn forget_look(&mut self, compound: CompoundId, look: Id) -> Result<(), ClipOpError> {
        let Some(knob) = look_knob_id() else {
            return Ok(());
        };
        let gone = KnobValue::Choice(look);
        let sequences: Vec<_> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            let done = self.in_sequence(sequence, |project| {
                for clip in project.clips_where(|clip| clip.compound() == Some(compound)) {
                    let is_shown = |outside: &crate::model::outside::OutsideChoices| {
                        let keys = outside.keyframes().track(knob);
                        let mut keys = keys.into_iter().flat_map(|track| track.keys());
                        outside.values().get(&knob) == Some(&gone)
                            || keys.any(|key| key.value == gone)
                    };
                    if let Some(outside) = clip.outside_mut().filter(|own| is_shown(own)) {
                        // Отказать может только ручка, которой нет.
                        let _ = outside.reset(knob);
                    }
                }
            });
            done.map_err(|_| ClipOpError::CompoundNotFound)?;
        }
        Ok(())
    }

    /// Виды, в которых хоть один из клипов другой: их значений другая графика не унаследует.
    pub(super) fn looks_with_own(&self, clips: &[ClipId]) -> bool {
        let looks = self.open_compound().into_iter().flat_map(Compound::looks);
        looks
            .flat_map(|look| look.clips.keys())
            .any(|clip| clips.contains(clip))
    }

    /// Порядок и время клипов: у всех видов они одни.
    pub(super) fn is_built_like(&self, other: &Self) -> bool {
        let same_track = |(own, others): (&Track, &Track)| {
            let clips = own.clips.iter().zip(&others.clips);
            own.is_set_like(others)
                && own.clips.len() == others.clips.len()
                && clips
                    .into_iter()
                    .all(|(own, others)| own.stands_like(others))
        };
        self.tracks().len() == other.tracks().len()
            && self.tracks().iter().zip(other.tracks()).all(same_track)
            && self.montage.markers == other.montage.markers
            && self.montage.transitions == other.montage.transitions
    }
}

weighs!(Look {
    heap: [name],
    lists: [],
    plain: [id],
    // Клипы вида у снимков чаще всего общие, поэтому считает их [`clips_apart`].
    shared: [clips],
});

/// Байты клипов, которые виды графики держат сами: у `other` этих клипов нет.
pub(super) fn clips_apart(
    own: &Compound,
    other: Option<&Compound>,
    parts: &mut PartsApart,
) -> usize {
    let own = own.looks.iter().flat_map(|look| {
        let known = other.and_then(|other| other.own_look(look.id));
        look.clips.values().map(move |clip| {
            let known = known.and_then(|known| known.clip(clip.id));
            (clip, known)
        })
    });
    let own =
        own.map(|(clip, known)| size_of::<(ClipId, Clip)>() + clip.weight_against(known, parts));
    own.sum()
}
