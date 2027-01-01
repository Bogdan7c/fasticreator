//! Сравнение взглядов.
//!
//! Ветки взгляда сходятся, и длинная цепочка, пройденная по каждой дороге, росла бы лавиной, а вызовом в вызове кончила бы стек. Поэтому пару клипов сверяют
//! один раз, а итог помнят и после: план монтажа сверяют с прежним клип за клипом, и в одну цепочку упираются они все.
use super::{ClipSights, ObjectView, PiecesView, Stage};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, Weak},
};

/// Пара клипов, стоящих во взглядах на одном месте.
type Met<'a> = (&'a Arc<Stage>, &'a Arc<Stage>);

/// С кем клип сверяли в последний раз и что вышло. Оба неизменны, и итог вечный; слабая ссылка не даёт месту в памяти достаться другому клипу.
#[derive(Default)]
pub(super) struct Twin(Mutex<Option<(Weak<Stage>, bool)>>);

impl Twin {
    fn verdict(&self, other: &Arc<Stage>) -> Option<bool> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (twin, is_alike) = known.as_ref()?;
        (Weak::as_ptr(twin) == Arc::as_ptr(other)).then_some(*is_alike)
    }

    fn keep(&self, other: &Arc<Stage>, is_alike: bool) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *known = Some((Arc::downgrade(other), is_alike));
    }
}

impl PartialEq for ClipSights {
    fn eq(&self, other: &Self) -> bool {
        let mut met = Vec::new();
        self.is_alike(other, &mut met) && are_alike(&met)
    }
}

/// Одинаковы ли все пары вместе с теми, от кого они зависят. Сверяют всех, даже когда разница уже нашлась: следующему клипу итог пригодится.
fn are_alike(pairs: &[Met<'_>]) -> bool {
    enum Step<'a> {
        Open(Met<'a>),
        /// Сами клипы одинаковы, дело за теми, от кого они зависят.
        Close(Met<'a>, Vec<Met<'a>>),
    }
    let mut verdicts: HashMap<(*const Stage, *const Stage), bool> = HashMap::new();
    let key = |(one, other): Met<'_>| (Arc::as_ptr(one), Arc::as_ptr(other));
    let mut steps: Vec<Step<'_>> = pairs.iter().copied().map(Step::Open).collect();
    while let Some(step) = steps.pop() {
        let (pair, verdict) = match step {
            Step::Open(pair) if verdicts.contains_key(&key(pair)) => continue,
            Step::Open(pair) => {
                let (one, other) = pair;
                let known = if Arc::ptr_eq(one, other) {
                    Some(true)
                } else {
                    one.twin.verdict(other)
                };
                let mut deeper = Vec::new();
                let verdict = known.or_else(|| {
                    #[cfg(test)]
                    COMPARED.set(COMPARED.get() + 1);
                    let is_alike =
                        one.clip == other.clip && one.sights.is_alike(&other.sights, &mut deeper);
                    (!is_alike || deeper.is_empty()).then_some(is_alike)
                });
                let Some(verdict) = verdict else {
                    steps.push(Step::Close(pair, deeper.clone()));
                    steps.extend(deeper.into_iter().map(Step::Open));
                    continue;
                };
                (pair, verdict)
            }
            Step::Close(pair, deeper) => {
                let mut deeper = deeper.into_iter();
                (
                    pair,
                    deeper.all(|pair| verdicts.get(&key(pair)) == Some(&true)),
                )
            }
        };
        let (one, other) = pair;
        one.twin.keep(other, verdict);
        verdicts.insert(key(pair), verdict);
    }
    pairs
        .iter()
        .all(|pair| verdicts.get(&key(*pair)) == Some(&true))
}

impl ClipSights {
    /// Одинаковы ли взгляды сами по себе. Клипы, которые в них стоят, сравнят по списку `met`.
    fn is_alike<'a>(&'a self, other: &'a Self, met: &mut Vec<Met<'a>>) -> bool {
        let Self {
            carrier,
            masks,
            parent,
            neighbour,
            wrapped,
            guide,
            source,
            ends,
            grips,
            steady,
            frame,
            bodies,
            carried_up_to,
            // Следует из тех, кто во взгляде стоит.
            leaning: _,
        } = self;
        let objects = carrier.iter().chain(&other.carrier).count() != 1
            && masks.len() == other.masks.len()
            && ends
                .iter()
                .zip(&other.ends)
                .all(|(one, other)| one.is_some() == other.is_some());
        let pieces = [parent, neighbour, guide, source].into_iter().chain(grips);
        let others = [&other.parent, &other.neighbour, &other.guide, &other.source];
        let others = others.into_iter().chain(&other.grips);
        let mut pairs = pieces.zip(others);
        let is_plain_alike = steady == &other.steady
            && frame == &other.frame
            && bodies == &other.bodies
            && carried_up_to == &other.carried_up_to
            && wrapped.len() == other.wrapped.len()
            && objects;
        if !is_plain_alike {
            return false;
        }
        let views = carrier.iter().chain(masks).chain(ends.iter().flatten());
        let other_views = other.carrier.iter().chain(&other.masks);
        let other_views = other_views.chain(other.ends.iter().flatten());
        views
            .zip(other_views)
            .all(|(one, other)| one.is_alike(other, met))
            && wrapped
                .iter()
                .zip(&other.wrapped)
                .all(|(one, other)| one.is_alike(other, met))
            && pairs.all(|pair| match pair {
                (Some(one), Some(other)) => one.is_alike(other, met),
                (one, other) => one.is_none() && other.is_none(),
            })
    }
}

fn note<'a>(one: &'a [Arc<Stage>], other: &'a [Arc<Stage>], met: &mut Vec<Met<'a>>) -> bool {
    met.extend(one.iter().zip(other));
    one.len() == other.len()
}

impl PiecesView {
    fn is_alike<'a>(&'a self, other: &'a Self, met: &mut Vec<Met<'a>>) -> bool {
        note(&self.pieces, &other.pieces, met)
    }
}

impl ObjectView {
    fn is_alike<'a>(&'a self, other: &'a Self, met: &mut Vec<Met<'a>>) -> bool {
        let Self {
            object,
            picture_width,
            stages,
            is_own,
        } = self;
        object == &other.object
            && picture_width == &other.picture_width
            && is_own == &other.is_own
            && note(stages, &other.stages, met)
    }
}

#[cfg(test)]
thread_local! {
    static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Сколько раз с прошлого вопроса сверили чужие клипы.
#[cfg(test)]
pub(crate) fn compared() -> usize {
    COMPARED.take()
}
