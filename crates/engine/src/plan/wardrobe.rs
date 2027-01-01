//! Содержимое графики, у которой одна копия поменяла что-то своё.
//!
//! Копия без изменений показывает общее содержимое. Копия с изменениями получает собственный монтаж, где
//! эти значения уже стоят. Если они ещё и движутся, у каждого клипа внутри есть **гардероб**: по часам
//! монтажа, где лежит копия, он отдаёт тот же клип, каким тот выглядит в этот момент.
use super::{MontagePlan, WorldMaker, track::PlaybackClip};
use crate::{
    model::{
        ids::ClipId,
        knowledge::Knowledge,
        outside::OutsideChoices,
        physics::Bodies,
        project::{ClipContent, Dressing, Project, Stage},
        time::Time,
    },
    timeline::to_project_time,
};
use media_engine::timeline::Moment;
use std::{
    collections::{HashSet, VecDeque},
    ops::Deref,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

/// Сколько переодеваний помнит гардероб. Смаз спрашивает каждую деталь о нескольких десятках моментов
/// одного кадра, и без памяти каждая деталь переодевала бы графику заново. Предел бережёт только память.
const REMEMBERED: usize = 96;

/// Собственное содержимое одной копии.
#[derive(Debug, Clone, PartialEq)]
pub struct Dressed {
    /// Каким оно стоит в начале клипа.
    pub(crate) montage: MontagePlan,
    /// `None` — значения стоят на месте.
    wardrobe: Option<Arc<Wardrobe>>,
}

essence::essence! {
    struct Dressed { montage, wardrobe }
}

/// Откуда у клипа внутри графики значения, которые движутся снаружи.
pub(super) struct Wardrobe {
    /// Копия графики, внутри которой лежит клип.
    holder: PlaybackClip,
    stage: Stage,
    knowledge: Knowledge,
    /// Тела графики. Считаются они по тому, что стоит в начале клипа, и известны, когда собрано её содержимое.
    bodies: OnceLock<Arc<dyn Bodies>>,
    worn: Mutex<VecDeque<Outfit>>,
}

/// Часы всех монтажей снаружи и клипы, какими они в этот момент видны.
type Outfit = (Vec<Time>, Arc<[PlaybackClip]>);

/// Готовые наряды — лишь память о спрошенном: описание от неё не меняется.
impl std::fmt::Debug for Wardrobe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut words = formatter.debug_tuple("Wardrobe");
        words.field(&self.holder).finish()
    }
}

impl essence::Essence for Wardrobe {
    fn tell(&self, words: &mut essence::Words<'_>) {
        let Self {
            holder,
            // Всё остальное — чем копию переодевают и что уже спрошено: следует оно из неё самой.
            stage: _,
            knowledge: _,
            bodies: _,
            worn: _,
        } = self;
        holder.tell(words);
    }
}

/// Одинаковы гардеробы, которые в любой момент отдадут одно и то же. Само содержимое графики сравнивают
/// отдельно.
impl PartialEq for Wardrobe {
    fn eq(&self, other: &Self) -> bool {
        self.holder.timeline() == other.holder.timeline()
            && self.holder.wears_same_as(&other.holder)
    }
}

/// Что для клипов монтажа значит копия, внутри которой они лежат.
#[derive(Clone, Default)]
pub(super) struct Surroundings {
    pub(super) wardrobe: Option<Arc<Wardrobe>>,
    /// Кто считает физику. `None` — никто.
    pub(super) worlds: Option<Arc<dyn WorldMaker>>,
    /// Что посчитано о клипах этого монтажа.
    pub(super) knowledge: Knowledge,
    /// Клипы, чьи ручки двигают прямо снаружи.
    driven: HashSet<ClipId>,
}

impl Surroundings {
    /// Монтаж, который лежит сам по себе.
    pub(super) fn of(knowledge: &Knowledge, worlds: Option<Arc<dyn WorldMaker>>) -> Self {
        Self {
            worlds,
            knowledge: knowledge.without_bodies(),
            ..Self::default()
        }
    }

    /// То же, но место клипы спрашивают у этих тел: они посчитаны для монтажа `project`.
    pub(super) fn with_bodies(&self, project: &Project, bodies: Option<Arc<dyn Bodies>>) -> Self {
        Self {
            knowledge: self.knowledge.with_bodies(project, bodies),
            ..self.clone()
        }
    }

    /// Окружение деталей графики, вошедших в мир этого монтажа: тела у них те же, а снаружи их ничто не ведёт.
    pub(super) fn of_company(&self) -> Self {
        Self {
            worlds: self.worlds.clone(),
            knowledge: self.knowledge.clone(),
            ..Self::default()
        }
    }

    /// Двигают ли снаружи ручки самого этого клипа.
    pub(super) fn drives(&self, clip: ClipId) -> bool {
        self.driven.contains(&clip)
    }
}

impl Dressed {
    /// Содержимое, которое снаружи никто не меняет.
    pub(super) const fn still(montage: MontagePlan) -> Self {
        Self {
            montage,
            wardrobe: None,
        }
    }

    /// `None` — копия показывает графику как есть.
    pub(super) fn of(
        project: &Project,
        holder: &PlaybackClip,
        around: &Surroundings,
    ) -> Option<Arc<Self>> {
        let ClipContent::Compound(compound) = holder.content() else {
            return None;
        };
        let outside = holder.outside()?;
        let is_driven = around.drives(holder.id());
        let moves = is_driven || holder.clip.dressing() == Some(Dressing::Moving);
        if holder.clip.dressing().is_none() && !moves {
            return None;
        }
        let stage = project.stage_of(*compound)?;
        let content = stage.dressed(
            &outside.changes_at(Time::ZERO),
            holder.clip.content_length(),
        );
        // Чужие тела — в чужом монтаже.
        let knowledge = around.knowledge.without_bodies();
        let wardrobe = moves.then(|| {
            Arc::new(Wardrobe {
                holder: holder.clone(),
                stage,
                knowledge: knowledge.clone(),
                bodies: OnceLock::new(),
                worn: Mutex::default(),
            })
        });
        let inside = Surroundings {
            driven: if moves {
                driven_inside(project, holder, outside, is_driven)
            } else {
                HashSet::new()
            },
            wardrobe: wardrobe.clone(),
            worlds: around.worlds.clone(),
            knowledge,
        };
        let view = content.montage(content.open_sequence())?;
        let (montage, bodies) = MontagePlan::snapshot(&content, &view, &inside);
        if let (Some(wardrobe), Some(bodies)) = (&wardrobe, bodies) {
            // Записать мог только этот вызов: гардероб создан здесь же.
            wardrobe.bodies.get_or_init(|| bodies);
        }
        Some(Arc::new(Self { montage, wardrobe }))
    }
}

/// Клипы, ручки которых копия двигает. Если двигают саму копию, под подозрением все её ручки.
fn driven_inside(
    project: &Project,
    holder: &PlaybackClip,
    outside: &OutsideChoices,
    is_driven: bool,
) -> HashSet<ClipId> {
    let ClipContent::Compound(compound) = holder.content() else {
        return HashSet::new();
    };
    let list = project.compound(*compound).into_iter();
    let list = list.flat_map(|known| known.outside());
    let moving =
        list.filter(|knob| is_driven || outside.keyframes().moving().any(|id| id == knob.id));
    let sockets = moving.flat_map(|knob| &knob.sockets);
    sockets.map(|socket| socket.clip).collect()
}

impl Wardrobe {
    /// Клипы графики, какими их видно в момент `outer` по часам монтажа, где лежит копия.
    fn clips_at(&self, outer: Moment<'_>) -> Arc<[PlaybackClip]> {
        let clocks: Vec<Time> = std::iter::successors(Some(outer), |moment| moment.outside())
            .map(|moment| to_project_time(moment.at))
            .collect();
        // Паника соседа память не портит: в ней только готовые ответы.
        let mut worn = self.worn.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, ready)) = worn.iter().find(|(known, _)| *known == clocks) {
            return ready.clone();
        }
        let holder = self.holder.worn_at(outer);
        let local = holder.local_time(to_project_time(outer.at));
        let changes = holder.outside().map(|outside| outside.changes_at(local));
        let content = self
            .stage
            .dressed(&changes.unwrap_or_default(), holder.clip.content_length());
        let bodies = self.bodies.get().cloned();
        let knowledge = self.knowledge.with_bodies(&content, bodies);
        let clips: Arc<[PlaybackClip]> = PlaybackClip::alone_in(&content, &knowledge).into();
        if worn.len() == REMEMBERED {
            worn.pop_front();
        }
        worn.push_back((clocks, clips.clone()));
        clips
    }
}

/// Клип, каким его видно в спрошенный момент.
pub enum Worn<'a> {
    Own(&'a PlaybackClip),
    Dressed {
        clips: Arc<[PlaybackClip]>,
        place: usize,
    },
}

impl Deref for Worn<'_> {
    type Target = PlaybackClip;

    fn deref(&self) -> &PlaybackClip {
        match self {
            Self::Own(clip) => clip,
            Self::Dressed { clips, place } => &clips[*place],
        }
    }
}

impl PlaybackClip {
    /// Меняет ли клип то, что стоит снаружи графики, по ходу показа.
    pub fn changes_from_outside(&self) -> bool {
        self.wardrobe.is_some()
    }

    /// Этот же клип в момент `at` вместе со значениями, которые движутся снаружи.
    pub fn worn_at(&self, at: Moment<'_>) -> Worn<'_> {
        let dressed = self.wardrobe.as_ref().zip(at.outside());
        let dressed = dressed.and_then(|(wardrobe, outer)| {
            let clips = wardrobe.clips_at(outer);
            let place = clips.iter().position(|clip| clip.id() == self.id())?;
            Some(Worn::Dressed { clips, place })
        });
        dressed.unwrap_or(Worn::Own(self))
    }

    /// Собственное содержимое этой копии графики. `None` — оно такое же, как у всех.
    pub fn dressed(&self) -> Option<&MontagePlan> {
        self.inside.as_deref().map(|inside| &inside.montage)
    }

    /// Можно ли взять содержимое, собранное для прежнего вида этой же копии.
    pub(crate) fn is_dressed_like(&self, other: &Self) -> bool {
        self.inside.is_some() && self.wears_same_as(other)
    }

    /// Поставили ли обе копии у себя одно и то же.
    pub(super) fn wears_same_as(&self, other: &Self) -> bool {
        let same_inside = match (&self.inside, &other.inside) {
            (Some(own), Some(others)) => {
                own.wardrobe == others.wardrobe && own.montage.has_same_playback_as(&others.montage)
            }
            (None, None) => true,
            _ => false,
        };
        self.outside() == other.outside()
            && self.clip.content_length() == other.clip.content_length()
            && self.clip.is_led_like(&other.clip)
            && self.wardrobe == other.wardrobe
            && same_inside
    }

    pub fn outside(&self) -> Option<&OutsideChoices> {
        self.clip.outside()
    }
}

#[cfg(test)]
#[path = "wardrobe_tests.rs"]
mod tests;
