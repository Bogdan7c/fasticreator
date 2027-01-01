//! Что от чего зависит на экране: место клипа в ряду, то, на чём он едет, и его размер.
//!
//! Родитель, ряд и плашка по размеру текста ссылаются на другие клипы. Каждая связь сама по себе кругов не
//! даёт, а вместе могут: клип стоит за соседом, а сосед едет на этом клипе. Поэтому вопрос здесь один на
//! все связи.
use super::{Clip, Project, knots::Knots};
use crate::model::ids::ClipId;
use std::collections::{HashMap, HashSet};

/// Что именно спрашивают у клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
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
    /// Все вопросы, без ответа на которые не ответить на `asked`, вместе с ними самими. `adoption` — как если бы клипы уже отдали родителю.
    pub(super) fn needed_for(
        &self,
        asked: &[Node],
        adoption: Option<Adoption<'_>>,
    ) -> HashSet<Node> {
        let ties = Ties::of(self, adoption);
        let mut waiting = asked.to_vec();
        let mut needed = HashSet::new();
        while let Some(node) = waiting.pop() {
            if needed.insert(node) {
                waiting.extend(ties.next(node));
            }
        }
        needed
    }

    /// Все вопросы, которые не решить без ответа на `goal`, вместе с ним самим.
    pub(super) fn waiting_for(&self, goal: Node, adoption: Option<Adoption<'_>>) -> HashSet<Node> {
        let ties = Ties::of(self, adoption);
        let mut askers: HashMap<Node, Vec<Node>> = HashMap::new();
        for asker in ties.nodes() {
            for needed in ties.next(asker) {
                askers.entry(needed).or_default().push(asker);
            }
        }
        let mut left = vec![goal];
        let mut waiting = HashSet::new();
        while let Some(node) = left.pop() {
            if waiting.insert(node) {
                left.extend(askers.get(&node).into_iter().flatten());
            }
        }
        waiting
    }

    /// Кому клип `child` отдать нельзя: место такого родителя само зависит от того, куда `child` везут. Спрашивают сразу обо всех: проверять по одному
    /// вышло бы квадратом от числа клипов.
    pub(super) fn cannot_carry(&self, child: ClipId) -> impl Fn(ClipId) -> bool + use<'_> {
        let members: HashSet<ClipId> = self.members_of(child).into_iter().collect();
        // Родитель, которого ни у кого нет: с соседями по ряду клип тогда едет по-разному.
        let adoption = Adoption {
            children: &[child],
            parent: ClipId::from_value(u64::MAX),
        };
        let waiting = self.waiting_for((Aspect::Ride, child), Some(adoption));
        // А с этими родителями он поедет вместе с кем-то из соседей по ряду, и вопросов станет меньше.
        let shared = self.parents_in_row_with(child);
        move |parent| {
            if shared.contains(&parent) {
                return !self.can_belong(child, parent);
            }
            let asked = [(Aspect::Place, parent), (Aspect::Ride, parent)];
            members.contains(&parent) || asked.iter().any(|node| waiting.contains(node))
        }
    }

    /// Родители тех, кто стоит в одном ряду с клипом: за ним или перед ним.
    fn parents_in_row_with(&self, clip: ClipId) -> HashSet<ClipId> {
        let pieces = |clip: &Clip| clip.beside().map(|own| own.pieces.clone());
        let before = self.clip(clip).and_then(pieces).unwrap_or_default();
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        let mates = clips.filter(|other| {
            let is_after = pieces(other).is_some_and(|pieces| pieces.contains(&clip));
            is_after || before.contains(&other.id())
        });
        let parents = mates.filter_map(Clip::belonging);
        parents.flat_map(|own| own.pieces.clone()).collect()
    }

    /// Вопросы открытого монтажа, которые ждут сами себя.
    pub(super) fn waiting_for_themselves(&self) -> Knots<Node> {
        let ties = Ties::of(self, None);
        Knots::from(ties.nodes(), |node| ties.next(node))
    }

    /// От чего зависит место клипа `clip`, если он стоит за `neighbour`.
    pub(super) fn asked_of_neighbour(&self, clip: ClipId, neighbour: ClipId) -> Vec<Node> {
        Ties::of(self, None).asked_of_neighbour(clip, neighbour)
    }
}

/// Связи клипов открытого монтажа, по которым ищут круги.
struct Ties<'a> {
    clips: HashMap<ClipId, &'a Clip>,
    adoption: Option<Adoption<'a>>,
}

impl<'a> Ties<'a> {
    fn of(project: &'a Project, adoption: Option<Adoption<'a>>) -> Self {
        let clips = project.tracks().iter().flat_map(|track| track.clips());
        Self {
            clips: clips.map(|clip| (clip.id(), clip)).collect(),
            adoption,
        }
    }

    /// Все вопросы о клипах, которые за кого-нибудь держатся: остальные никого не ждут.
    fn nodes(&self) -> impl Iterator<Item = Node> + '_ {
        let leaning = self.clips.values().filter(|clip| clip.leans_on_others());
        let aspects = [Aspect::Place, Aspect::Ride, Aspect::Size];
        leaning.flat_map(move |clip| aspects.map(|aspect| (aspect, clip.id())))
    }

    /// Вопросы, без ответа на которые не ответить на `node`.
    fn next(&self, (aspect, id): Node) -> Vec<Node> {
        let Some(clip) = self.clips.get(&id) else {
            return Vec::new();
        };
        let mut next = Vec::new();
        match aspect {
            Aspect::Place => {
                for neighbour in clip.beside().into_iter().flat_map(|own| &own.pieces) {
                    next.extend(self.asked_of_neighbour(id, *neighbour));
                }
            }
            Aspect::Ride => {
                for parent in self.carriers(clip) {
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
        next
    }

    fn asked_of_neighbour(&self, clip: ClipId, neighbour: ClipId) -> Vec<Node> {
        let mut asked = vec![
            (Aspect::Place, neighbour),
            (Aspect::Size, neighbour),
            (Aspect::Size, clip),
        ];
        let ride = |id| self.clips.get(&id).map(|clip| self.carriers(clip));
        let follow = |id| self.clips.get(&id).and_then(|clip| clip.follow());
        // Едут одинаково — и езда на просвет не влияет.
        if ride(clip) != ride(neighbour) || follow(clip) != follow(neighbour) {
            asked.extend([(Aspect::Ride, neighbour), (Aspect::Ride, clip)]);
        }
        asked
    }

    /// Куски родителя, на котором едет клип.
    fn carriers(&self, clip: &Clip) -> Vec<ClipId> {
        let adopted = self
            .adoption
            .filter(|adoption| adoption.children.contains(&clip.id()));
        match (adopted, clip.belonging()) {
            (Some(adoption), _) => vec![adoption.parent],
            (None, Some(own)) => own.pieces.clone(),
            (None, None) => Vec::new(),
        }
    }
}
