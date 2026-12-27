//! Мир физики одного монтажа: кто в нём падает, кто мешает и что их толкает.
//!
//! Снимок монтажа только собирает участников. Считает их тот, кому [`WorldMaker`] отдал этот список, а клипы потом
//! спрашивают у него своё место.
use super::{PlaybackPlan, track::PlaybackClip};
use crate::{
    engine::{resting_area, solids::Look},
    model::{
        creative::EffectInstance,
        ids::ClipId,
        knowledge::Knowledge,
        mask::{MaskStack, MaskVector},
        media::MediaSource,
        physics::{Bodies, ComesFrom, Physics, PhysicsRole, Pieces},
        project::{Clip, ClipContent, Joined, LaidArea, MontageView, Project, Surrounded, Track},
        settings::FrameSize,
    },
};
use std::{collections::BTreeSet, sync::Arc};

/// Считает миры. Отвечает сразу: сам расчёт идёт отдельно.
pub trait WorldMaker: Send + Sync {
    fn bodies_of(&self, world: World) -> Arc<dyn Bodies>;
}

/// Участники и кадр. Одинаковые миры дают одинаковые падения.
#[derive(Debug, Clone, PartialEq)]
pub struct World {
    pub(in crate::engine) frame: FrameSize,
    /// Тела: по дорожкам, а на дорожке — по времени.
    pub(in crate::engine) members: Vec<Member>,
    pub(in crate::engine) forces: Vec<PlaybackClip>,
    /// Верёвки и пружины.
    pub(in crate::engine) links: Vec<PlaybackClip>,
    /// Шарниры и моторы.
    pub(in crate::engine) joints: Vec<PlaybackClip>,
    /// Вода, песок, снег.
    pub(in crate::engine) matters: Vec<PlaybackClip>,
    /// Клипы, на которых стоит рябь. Сами они при этом могут ни в чём не участвовать.
    pub(in crate::engine) rippled: Vec<PlaybackClip>,
    /// Графики, содержимое которых здесь падает вместе со всеми.
    pub(in crate::engine) companies: Vec<Company>,
    pub(in crate::engine) purpose: Purpose,
}

/// Для чего считают мир.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Монтаж правят: веществу, которому это разрешили, хватит черновика.
    Editing,
    /// Экспорт и готовые кадры.
    Final,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::engine) struct Member {
    pub(in crate::engine) clip: PlaybackClip,
    /// Рамка картинки от середины клипа: ею сталкивается то, у чего нет собственного края.
    pub(in crate::engine) area: Option<LaidArea>,
    /// Клип отдельно от всего: по его картинке узнают форму. `None` — форма известна и без неё.
    pub(in crate::engine) bare: Option<Bare>,
    /// Из чего её снимать. Знает это тот, кто считает мир: ему видны файлы и готовые маски.
    pub(in crate::engine) look: Option<Look>,
    pub(in crate::engine) part: Part,
}

/// Графика, детали которой участвуют в мире поодиночке. С кем они встречаются снаружи, решает она.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::engine) struct Company {
    pub(in crate::engine) holder: ClipId,
    pub(in crate::engine) rule: Physics,
    pub(in crate::engine) clips: BTreeSet<ClipId>,
}

/// Клип среди своих соседей.
struct Seat<'a> {
    project: &'a Project,
    tracks: &'a [Track],
    track: &'a Track,
    clip: &'a Clip,
    knowledge: &'a Knowledge,
}

impl Seat<'_> {
    fn alone(&self) -> PlaybackClip {
        PlaybackClip::alone(
            self.project,
            self.track,
            self.tracks,
            self.clip,
            self.knowledge,
        )
    }
}

/// Зачем клип в мире.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::engine) enum Part {
    /// Он сам участвует в физике.
    Takes,
    /// Он только даёт веществу форму: источник или сосуд. Остальные его не замечают.
    GivesForm,
    /// То же, но нужно пустое место внутри него: фигуру из одной обводки наполняют, как стакан.
    GivesInside,
}

/// Снимок монтажа из одного клипа.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::engine) struct Bare {
    pub(in crate::engine) plan: Arc<PlaybackPlan>,
    pub(in crate::engine) zoom: f32,
    /// Точка клипа, которая там стоит посреди кадра.
    pub(in crate::engine) middle: MaskVector,
    /// Меняется ли форма со временем: у того, кто падает, она остаётся такой, какой была.
    pub(in crate::engine) is_alive: bool,
}

impl Bare {
    fn of(project: &Project, clip: &Clip, area: LaidArea) -> Option<Self> {
        let is_used = |stack: &MaskStack| stack.masks().iter().any(|mask| mask.settings().enabled);
        let is_cut = is_used(clip.body_masks());
        let has_own_form = match clip.content() {
            ClipContent::Media(media) => project
                .media_source(*media)
                .is_some_and(MediaSource::is_still),
            ClipContent::Compound(compound) => project.is_graphic(*compound),
            ClipContent::Text { .. } if clip.falls_apart() => return None,
            _ => false,
        };
        if !is_cut && !has_own_form {
            return None;
        }
        let bare = project.bare(clip, area)?;
        let is_led = clip.physics().map(Physics::role) == Some(PhysicsRole::Obstacle);
        let moves = is_cut || matches!(clip.content(), ClipContent::Compound(_));
        Some(Self {
            // Голый клип не падает, поэтому и мира у него нет.
            plan: Arc::new(PlaybackPlan::snapshot(&bare.project).ok()?),
            zoom: bare.zoom,
            middle: area.center,
            is_alive: is_led && moves,
        })
    }
}

impl World {
    /// Всё, от чего зависит падение, и ничего, что зависит от компьютера: по этим словам узнают закреплённый расчёт.
    pub(in crate::engine) fn essence(&self) -> impl std::fmt::Debug + '_ {
        let members = self.members.iter().map(|member| {
            let bare = member.bare.as_ref();
            let bare =
                bare.map(|bare| (bare.plan.essence(), bare.zoom, bare.middle, bare.is_alive));
            (&member.clip, member.area, member.part, bare)
        });
        let others = [
            &self.forces,
            &self.links,
            &self.joints,
            &self.matters,
            &self.rippled,
        ];
        (
            self.frame,
            members.collect::<Vec<_>>(),
            others,
            &self.companies,
        )
    }

    /// Все, кто в мире участвует.
    pub(in crate::engine) fn takers(&self) -> impl Iterator<Item = ClipId> + '_ {
        let members = self.members.iter().map(|member| member.clip.id());
        let others = self.links.iter().chain(&self.matters).chain(&self.rippled);
        members.chain(others.map(PlaybackClip::id))
    }

    /// Участники, которых не рисуют: силы и шарниры. Без них правка силы осталась бы незамеченной.
    pub(super) fn unseen(&self) -> Vec<PlaybackClip> {
        self.forces.iter().chain(&self.joints).cloned().collect()
    }

    /// Силы монтажа, в котором считать нечего, но летят частицы или работает инструмент со своим расчётом: ветер дует и на
    /// них.
    pub(super) fn forces_on_the_rest(
        project: &Project,
        montage: &MontageView,
        knowledge: &Knowledge,
    ) -> Vec<PlaybackClip> {
        let feels = |clip: &Clip| {
            matches!(clip.content(), ClipContent::Simulation(_))
                || clip
                    .effects()
                    .instances()
                    .iter()
                    .any(EffectInstance::remembers)
        };
        if !montage.clips().any(feels) {
            return Vec::new();
        }
        let tracks = montage.tracks();
        let shown = tracks.iter().filter(|track| track.visible());
        let clips = shown.flat_map(|track| track.clips().iter().map(move |clip| (track, clip)));
        clips
            .filter(|(_, clip)| {
                clip.enabled() && clip.physics().is_some_and(|own| own.force().is_some())
            })
            .map(|(track, clip)| PlaybackClip::alone(project, track, tracks, clip, knowledge))
            .collect()
    }

    /// Все, кто в мире есть. По ним деталь вошедшей графики узнаёт, что вокруг неё что-то поменялось.
    pub(super) fn everyone(&self) -> Vec<PlaybackClip> {
        let members = self.members.iter().map(|member| &member.clip);
        let lists = [
            &self.forces,
            &self.links,
            &self.joints,
            &self.matters,
            &self.rippled,
        ];
        members
            .chain(lists.into_iter().flatten())
            .cloned()
            .collect()
    }

    /// `None` — в этом монтаже никто не падает, ничего не льётся и не рябит: считать нечего. `around` — монтаж вместе с
    /// деталями график `joined`, которые в него вошли.
    pub(super) fn of(
        montage: &MontageView,
        joined: &[Joined],
        around: &Surrounded,
        knowledge: &Knowledge,
    ) -> Option<Self> {
        // Место участников считается без физики: её ответ от него и зависит.
        let knowledge = &knowledge.without_bodies();
        let (project, tracks) = (around.project(), around.tracks());
        let seat = |track, clip| Seat {
            project,
            tracks,
            track,
            clip,
            knowledge,
        };
        // Детали стоят на том слое, где лежит их графика.
        let shown = montage.tracks().iter().filter(|track| track.visible());
        let seats: Vec<Seat<'_>> = shown
            .flat_map(|track| track.clips().iter().map(move |clip| (track, clip)))
            .filter(|(_, clip)| clip.enabled())
            .flat_map(|(track, clip)| {
                let own = joined.iter().find(|own| own.holder.id() == clip.id());
                let Some(own) = own else {
                    return vec![seat(track, clip)];
                };
                let inside = own.tracks.iter().filter(|track| track.visible());
                let inside = inside
                    .flat_map(|track| track.clips().iter().map(move |clip| seat(track, clip)));
                inside.filter(|seat| seat.clip.enabled()).collect()
            })
            .collect();
        if !seats.iter().any(|seat| seat.clip.runs_physics()) {
            return None;
        }
        let mut world = Self {
            frame: project.frame_of(tracks),
            members: Vec::new(),
            forces: Vec::new(),
            links: Vec::new(),
            joints: Vec::new(),
            matters: Vec::new(),
            rippled: Vec::new(),
            companies: joined.iter().filter_map(Company::of).collect(),
            purpose: Purpose::Final,
        };
        for seat in &seats {
            world.add(seat);
        }
        let all = tracks
            .iter()
            .flat_map(|track| track.clips().iter().map(move |clip| seat(track, clip)));
        world.add_forms(&all.collect::<Vec<_>>());
        Some(world)
    }

    fn add(&mut self, seat: &Seat<'_>) {
        let clip = seat.clip;
        if clip.has_ripples() {
            self.rippled.push(seat.alone());
        }
        let Some(physics) = clip.physics() else {
            return;
        };
        let own = seat.alone();
        match physics.role() {
            PhysicsRole::Force(_) => self.forces.push(own),
            PhysicsRole::Joint(_) => self.joints.push(own),
            PhysicsRole::Matter(_) => self.matters.push(own),
            PhysicsRole::Link(_) if own.tether().is_some() => self.links.push(own),
            PhysicsRole::Link(_) => {}
            _ if own.body_pieces().is_some() => {
                let area = resting_area(seat.project, clip, clip.start(), seat.knowledge);
                // Ткань — вся картинка целиком: силуэт ей ни к чему.
                let has_form = physics.role() != PhysicsRole::Cloth;
                let bare = area.filter(|_| has_form);
                let bare = bare.and_then(|area| Bare::of(seat.project, clip, area));
                self.members.push(Member {
                    clip: own,
                    area,
                    bare,
                    look: None,
                    part: Part::Takes,
                });
            }
            _ => {}
        }
    }

    /// Предметы, форму которых берёт вещество. Кто участвует в физике одним твёрдым телом, тот здесь уже есть.
    fn add_forms(&mut self, seats: &[Seat<'_>]) {
        let mut wanted: Vec<(ClipId, ComesFrom)> = Vec::new();
        for physics in self.matters.iter().filter_map(PlaybackClip::physics) {
            let from = physics.comes_from();
            let grip = physics.grips()[0].as_ref().filter(|_| from.needs_object());
            wanted.extend(
                grip.iter()
                    .flat_map(|grip| grip.pieces.iter().map(|own| (*own, from))),
            );
        }
        for seat in seats {
            let clip = seat.clip;
            let own = wanted.iter().filter(|(id, _)| *id == clip.id());
            let own: BTreeSet<Part> = own.map(|(_, from)| Part::of(clip, *from)).collect();
            for part in own {
                if !clip.has_form() || (part == Part::GivesForm && self.has_firm(clip)) {
                    continue;
                }
                let area = resting_area(seat.project, clip, clip.start(), seat.knowledge);
                self.members.push(Member {
                    clip: seat.alone(),
                    area,
                    bare: area.and_then(|area| Bare::of(seat.project, clip, area)),
                    look: None,
                    part,
                });
            }
        }
    }

    /// Стоит ли уже в мире этот клип одним твёрдым телом.
    fn has_firm(&self, clip: &Clip) -> bool {
        let role = clip.physics().map(Physics::role);
        let is_firm = matches!(role, Some(PhysicsRole::Solid | PhysicsRole::Obstacle));
        is_firm
            && clip.body_pieces() == Some(Pieces::Whole)
            && self.members.iter().any(|own| own.clip.id() == clip.id())
    }
}

impl Company {
    fn of(joined: &Joined) -> Option<Self> {
        Some(Self {
            holder: joined.holder.id(),
            rule: joined.holder.physics()?.clone(),
            clips: joined
                .tracks
                .iter()
                .flat_map(Track::clips)
                .map(Clip::id)
                .collect(),
        })
    }
}

impl Part {
    /// Что веществу нужно от предмета.
    pub(in crate::engine) fn of(clip: &Clip, from: ComesFrom) -> Self {
        if from == ComesFrom::Fills && clip.is_hollow() {
            Self::GivesInside
        } else {
            Self::GivesForm
        }
    }
}
