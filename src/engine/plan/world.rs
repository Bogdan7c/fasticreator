//! Мир физики одного монтажа: кто в нём падает, кто мешает и что их толкает.
//!
//! Снимок монтажа только собирает участников. Считает их тот, кому [`WorldMaker`] отдал этот список, а клипы потом
//! спрашивают у него своё место.
use super::{PlaybackPlan, track::PlaybackClip};
use crate::{
    engine::{clip_area::resting_area, solids::Look},
    model::{
        ids::ClipId,
        mask::{MaskStack, MaskVector},
        media::MediaSource,
        physics::{Bodies, BodyBoard, ComesFrom, Physics, PhysicsRole, Pieces},
        project::{Clip, ClipContent, LaidArea, MontageView, Project},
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
    /// Участники, которых не рисуют: силы и шарниры. Без них правка силы осталась бы незамеченной.
    pub(super) fn unseen(&self) -> Vec<PlaybackClip> {
        self.forces.iter().chain(&self.joints).cloned().collect()
    }

    /// Силы монтажа, в котором считать нечего, но летят частицы: ветер дует и на них.
    pub(super) fn forces_on_particles(
        project: &Project,
        montage: &MontageView,
    ) -> Vec<PlaybackClip> {
        let is_cloud = |clip: &Clip| matches!(clip.content(), ClipContent::Simulation(_));
        if !montage.clips().any(is_cloud) {
            return Vec::new();
        }
        let tracks = montage.tracks();
        let shown = tracks.iter().filter(|track| track.visible());
        let clips = shown.flat_map(|track| track.clips().iter().map(move |clip| (track, clip)));
        clips
            .filter(|(_, clip)| {
                clip.enabled() && clip.physics().is_some_and(|own| own.force().is_some())
            })
            .map(|(track, clip)| PlaybackClip::alone(project, track, tracks, clip))
            .collect()
    }

    /// `None` — в этом монтаже никто не падает, ничего не льётся и не рябит: считать нечего.
    pub(super) fn of(project: &Project, montage: &MontageView) -> Option<Self> {
        let mut clips = montage.clips();
        if !clips.any(|clip| clip.enabled() && clip.runs_physics()) {
            return None;
        }
        // Место участников считается без физики: её ответ от него и зависит.
        let project = project.with_bodies(BodyBoard::default());
        let tracks = montage.tracks();
        let mut world = Self {
            frame: project.frame_of(tracks),
            members: Vec::new(),
            forces: Vec::new(),
            links: Vec::new(),
            joints: Vec::new(),
            matters: Vec::new(),
            rippled: Vec::new(),
            purpose: Purpose::Final,
        };
        for track in tracks.iter().filter(|track| track.visible()) {
            for clip in track.clips().iter().filter(|clip| clip.enabled()) {
                if clip.has_ripples() {
                    let own = PlaybackClip::alone(&project, track, tracks, clip);
                    world.rippled.push(own);
                }
                let Some(physics) = clip.physics() else {
                    continue;
                };
                let own = PlaybackClip::alone(&project, track, tracks, clip);
                match physics.role() {
                    PhysicsRole::Force(_) => world.forces.push(own),
                    PhysicsRole::Joint(_) => world.joints.push(own),
                    PhysicsRole::Matter(_) => world.matters.push(own),
                    PhysicsRole::Link(_) if own.tether().is_some() => world.links.push(own),
                    PhysicsRole::Link(_) => {}
                    _ if own.body_pieces().is_some() => {
                        let area = resting_area(&project, clip, clip.start());
                        // Ткань — вся картинка целиком: силуэт ей ни к чему.
                        let has_form = physics.role() != PhysicsRole::Cloth;
                        let bare = area.filter(|_| has_form);
                        let bare = bare.and_then(|area| Bare::of(&project, clip, area));
                        world.members.push(Member {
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
        }
        world.add_forms(&project, montage);
        Some(world)
    }

    /// Предметы, форму которых берёт вещество. Кто участвует в физике одним твёрдым телом, тот здесь уже есть.
    fn add_forms(&mut self, project: &Project, montage: &MontageView) {
        let mut wanted: Vec<(ClipId, ComesFrom)> = Vec::new();
        for physics in self.matters.iter().filter_map(PlaybackClip::physics) {
            let from = physics.comes_from();
            let grip = physics.grips()[0].as_ref().filter(|_| from.needs_object());
            wanted.extend(
                grip.iter()
                    .flat_map(|grip| grip.pieces.iter().map(|own| (*own, from))),
            );
        }
        let tracks = montage.tracks();
        for track in tracks {
            for clip in track.clips() {
                let own = wanted.iter().filter(|(id, _)| *id == clip.id());
                let own: BTreeSet<Part> = own.map(|(_, from)| Part::of(clip, *from)).collect();
                for part in own {
                    if !clip.has_form() || (part == Part::GivesForm && self.has_firm(clip)) {
                        continue;
                    }
                    let area = resting_area(project, clip, clip.start());
                    self.members.push(Member {
                        clip: PlaybackClip::alone(project, track, tracks, clip),
                        area,
                        bare: area.and_then(|area| Bare::of(project, clip, area)),
                        look: None,
                        part,
                    });
                }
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
