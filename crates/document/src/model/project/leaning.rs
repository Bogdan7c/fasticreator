//! Что от чего зависит на экране: место клипа в ряду, то, на чём он едет, и его размер.
//!
//! Родитель, ряд и плашка по размеру текста ссылаются на другие клипы. Каждая связь сама по себе кругов не
//! даёт, а вместе могут: клип стоит за соседом, а сосед едет на этом клипе. Поэтому вопрос здесь один на
//! все связи.
use super::{Clip, Project};
use crate::model::ids::ClipId;

/// Что именно спрашивают у клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Aspect {
    /// Где он стоит, пока его никто не несёт.
    Place,
    /// Куда его несёт родитель.
    Ride,
    Size,
}

pub(super) type Node = (Aspect, ClipId);

/// Клипы, которые вот-вот отдадут одному родителю.
#[derive(Debug, Clone, Copy)]
pub(super) struct Adoption<'a> {
    pub children: &'a [ClipId],
    pub parent: ClipId,
}

impl Clip {
    /// Едут ли два клипа одинаково: за одним родителем и одним предметом. Тогда друг относительно друга они
    /// стоят на месте.
    pub(super) fn rides_with(&self, other: &Self) -> bool {
        let parent = |clip: &Self| clip.belonging().map(|own| own.pieces.clone());
        self.follow() == other.follow() && parent(self) == parent(other)
    }
}

impl Project {
    /// Упирается ли ответ на любой из вопросов `asked` в вопрос `goal`. `adoption` — как если бы клипы уже
    /// отдали родителю.
    pub(super) fn leans_on(
        &self,
        asked: &[Node],
        goal: Node,
        adoption: Option<Adoption<'_>>,
    ) -> bool {
        let mut waiting = asked.to_vec();
        let mut seen: Vec<Node> = Vec::new();
        while let Some(node) = waiting.pop() {
            if node == goal {
                return true;
            }
            if !seen.contains(&node) {
                seen.push(node);
                self.ask_next(node, adoption, &mut waiting);
            }
        }
        false
    }

    /// Вопросы, без ответа на которые не ответить на `node`.
    fn ask_next(&self, (aspect, id): Node, adoption: Option<Adoption<'_>>, next: &mut Vec<Node>) {
        let Some(clip) = self.clip(id) else {
            return;
        };
        match aspect {
            Aspect::Place => {
                for neighbour in clip.beside().into_iter().flat_map(|own| &own.pieces) {
                    next.extend(self.asked_of_neighbour(id, *neighbour, adoption));
                }
            }
            Aspect::Ride => {
                for parent in self.carriers(clip, adoption) {
                    next.extend([(Aspect::Place, parent), (Aspect::Ride, parent)]);
                }
            }
            Aspect::Size => {
                let titles = clip.shape().into_iter().flat_map(|shape| shape.wraps());
                for title in titles.flatten() {
                    next.extend([(Aspect::Place, *title), (Aspect::Size, *title)]);
                }
            }
        }
    }

    /// От чего зависит место клипа `clip`, если он стоит за `neighbour`.
    pub(super) fn asked_of_neighbour(
        &self,
        clip: ClipId,
        neighbour: ClipId,
        adoption: Option<Adoption<'_>>,
    ) -> Vec<Node> {
        let mut asked = vec![
            (Aspect::Place, neighbour),
            (Aspect::Size, neighbour),
            (Aspect::Size, clip),
        ];
        let ride = |id| self.clip(id).map(|clip| self.carriers(clip, adoption));
        let follow = |id| self.clip(id).and_then(Clip::follow);
        // Едут одинаково — и езда на просвет не влияет.
        if ride(clip) != ride(neighbour) || follow(clip) != follow(neighbour) {
            asked.extend([(Aspect::Ride, neighbour), (Aspect::Ride, clip)]);
        }
        asked
    }

    /// Куски родителя, на котором едет клип.
    fn carriers(&self, clip: &Clip, adoption: Option<Adoption<'_>>) -> Vec<ClipId> {
        let adopted = adoption.filter(|adoption| adoption.children.contains(&clip.id()));
        match (adopted, clip.belonging()) {
            (Some(adoption), _) => vec![adoption.parent],
            (None, Some(own)) => own.pieces.clone(),
            (None, None) => Vec::new(),
        }
    }
}
