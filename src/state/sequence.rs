//! Где пользователь находится в проекте: путь от главного монтажа вглубь составных клипов
//! и то, как он оставил каждый из монтажей.
//!
//! Какой монтаж открыт, говорит место, откуда окно смотрит: отмена умеет перейти в другой. Путь следует за ним.

use super::timeline::TimelinePlace;
use crate::model::ids::{ClipId, CompoundId};
use crate::model::project::{Clip, Project, SequenceId};
use crate::model::time::{Time, TimeRange};
use std::collections::{HashMap, HashSet, VecDeque};

/// Шаг вглубь.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crumb {
    pub compound: CompoundId,
    /// Клип, через который вошли; из библиотеки входят без него.
    through: Option<ClipId>,
}

impl Crumb {
    const fn sequence(self) -> SequenceId {
        SequenceId::Compound(self.compound)
    }
}

/// Как выглядел монтаж, когда из него ушли.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SequencePlace {
    pub timeline: TimelinePlace,
    pub playhead: Time,
}

#[derive(Debug, Clone, Default)]
pub struct SequenceTrail {
    crumbs: Vec<Crumb>,
    places: HashMap<SequenceId, SequencePlace>,
}

impl SequenceTrail {
    pub fn crumbs(&self) -> &[Crumb] {
        &self.crumbs
    }

    pub fn current(&self) -> SequenceId {
        self.crumbs
            .last()
            .map_or(SequenceId::Root, |crumb| crumb.sequence())
    }

    /// Монтаж уровнем выше; в главном монтаже выше ничего нет.
    pub fn parent(&self) -> Option<SequenceId> {
        let above = self.crumbs.len().checked_sub(1)?;
        Some(self.sequence_at(above))
    }

    fn sequence_at(&self, depth: usize) -> SequenceId {
        match depth.checked_sub(1).and_then(|last| self.crumbs.get(last)) {
            Some(crumb) => crumb.sequence(),
            None => SequenceId::Root,
        }
    }

    pub fn remember(&mut self, sequence: SequenceId, place: SequencePlace) {
        self.places.insert(sequence, place);
    }

    pub fn place(&self, sequence: SequenceId) -> Option<SequencePlace> {
        self.places.get(&sequence).copied()
    }

    /// Вошли в составной клип через клип открытого монтажа.
    pub fn enter_through(&mut self, clip: ClipId, compound: CompoundId) {
        self.crumbs.push(Crumb {
            compound,
            through: Some(clip),
        });
    }

    /// Приводит путь к монтажу, на котором стоит чтение `document`. Уже верный путь не меняется.
    pub fn follow(&mut self, document: &Project) {
        let open = document.open_sequence();
        let alive = |crumb: &Crumb| document.has_sequence(crumb.sequence());
        if self.current() == open && self.crumbs.iter().all(alive) {
            return;
        }
        let known = self
            .crumbs
            .iter()
            .position(|crumb| crumb.sequence() == open);
        self.crumbs = match (open, known) {
            (SequenceId::Root, _) => Vec::new(),
            (_, Some(last)) if self.crumbs[..=last].iter().all(alive) => {
                self.crumbs[..=last].to_vec()
            }
            (SequenceId::Compound(target), _) => {
                shortest_way(document, target).unwrap_or_else(|| {
                    // Клип лежит только в библиотеке: над ним сразу проект.
                    vec![Crumb {
                        compound: target,
                        through: None,
                    }]
                })
            }
        };
    }

    /// Кусок открытого монтажа, который виден снаружи через клип, которым вошли.
    /// `None` — виден весь или вошли не через клип.
    pub fn window(&self, document: &Project) -> Option<TimeRange> {
        let crumb = self.crumbs.last()?;
        let outside = document.montage(self.parent()?)?;
        let through = crumb.through?;
        let clip = outside
            .clips()
            .find(|clip| clip.id() == through && clip.compound() == Some(crumb.compound))?;
        let shown = shown_piece(clip)?;
        // У растянутой копии своя длина: внутри отмечают те же картинки, а не те же секунды.
        let ends = [clip.start(), clip.end()].map(|at| document.shared_moment(clip, at));
        let shown = match clip.content_length() {
            Some(_) => TimeRange::new(ends[0], ends[1]).ok()?,
            None => shown,
        };
        let whole = document.content_duration();
        (shown.start() > Time::ZERO || shown.end() < whole).then_some(shown)
    }
}

/// Какой кусок материала показывает клип, независимо от скорости и направления.
fn shown_piece(clip: &Clip) -> Option<TimeRange> {
    let range = clip.timeline();
    let edges = [range.start(), range.end()].map(|at| clip.source_time_at(at));
    let (first, last) = (edges[0].min(edges[1]), edges[0].max(edges[1]));
    // У стоп-кадра виден один момент: отрезка нет.
    TimeRange::new(first.max(Time::ZERO), last).ok()
}

/// Ближайшая дорога из главного монтажа к составному клипу.
fn shortest_way(document: &Project, target: CompoundId) -> Option<Vec<Crumb>> {
    let mut pending = VecDeque::from([(SequenceId::Root, Vec::new())]);
    let mut seen = HashSet::new();
    while let Some((sequence, way)) = pending.pop_front() {
        for clip in document.montage(sequence)?.clips() {
            let Some(compound) = clip.compound() else {
                continue;
            };
            let mut next = way.clone();
            next.push(Crumb {
                compound,
                through: Some(clip.id()),
            });
            if compound == target {
                return Some(next);
            }
            if seen.insert(compound) {
                pending.push_back((SequenceId::Compound(compound), next));
            }
        }
    }
    None
}
