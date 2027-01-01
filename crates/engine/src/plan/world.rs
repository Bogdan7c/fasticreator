//! Мир физики одного монтажа: кто в нём падает, кто мешает и что их толкает.
//!
//! Снимок монтажа только собирает участников. Считает их тот, кому [`WorldMaker`] отдал этот список, а клипы потом
//! спрашивают у него своё место.
use super::{PlaybackPlan, track::PlaybackClip};
use crate::{
    model::ruler::resting_area,
    model::{
        creative::EffectInstance,
        ids::ClipId,
        knowledge::Knowledge,
        mask::{MaskStack, MaskVector},
        media::MediaSource,
        physics::{Bodies, ComesFrom, Physics, PhysicsRole, Pieces},
        project::{
            Clip, ClipContent, Joined, LaidArea, Lookout, MontageView, Project, Surrounded, Track,
        },
        settings::FrameSize,
        time::Time,
    },
    solids::Look,
};
use essence::{Essence, Words};
use media_engine::stacks::Absent;
use std::{collections::BTreeSet, ops::Range, sync::Arc};

/// Считает миры. Отвечает сразу: сам расчёт идёт отдельно.
pub trait WorldMaker: Send + Sync {
    fn bodies_of(&self, world: World) -> Arc<dyn Bodies>;
}

/// Участники и кадр. Одинаковые миры дают одинаковые падения.
#[derive(Debug, Clone, PartialEq)]
pub struct World {
    pub(crate) frame: FrameSize,
    /// Тела: по дорожкам, а на дорожке — по времени.
    pub(crate) members: Vec<Member>,
    pub(crate) forces: Vec<PlaybackClip>,
    /// Верёвки и пружины.
    pub(crate) links: Vec<PlaybackClip>,
    /// Шарниры и моторы.
    pub(crate) joints: Vec<PlaybackClip>,
    /// Вода, песок, снег.
    pub(crate) matters: Vec<PlaybackClip>,
    /// Клипы, на которых стоит рябь. Сами они при этом могут ни в чём не участвовать.
    pub(crate) rippled: Vec<PlaybackClip>,
    /// Графики, содержимое которых здесь падает вместе со всеми.
    pub(crate) companies: Vec<Company>,
    pub(crate) purpose: Purpose,
    /// Чего не было, когда собирали тела: силуэт ещё вырезают, путь камеры ещё считают. Пусто — падение такое, каким и останется.
    pub(crate) absent: BTreeSet<Absent>,
}

essence::essence! {
    struct World { frame, members, forces, links, joints, matters, rippled, companies }
    apart {
        purpose: "файл всегда чистовой",
        absent: "в файл пишут, только когда на месте всё",
    }
}

/// Для чего считают мир.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Монтаж правят: веществу, которому это разрешили, хватит черновика.
    Editing,
    /// Экспорт и готовые кадры.
    Final,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Member {
    pub(crate) clip: PlaybackClip,
    /// Рамка картинки от середины клипа: ею сталкивается то, у чего нет собственного края.
    pub(crate) area: Option<LaidArea>,
    /// Клип отдельно от всего: по его картинке узнают форму. `None` — форма известна и без неё.
    pub(crate) bare: Option<Bare>,
    /// Из чего её снимать. Знает это тот, кто считает мир: ему видны файлы и готовые маски.
    pub(crate) look: Option<Look>,
    pub(crate) part: Part,
}

essence::essence! {
    struct Member { clip, bare, part }
    apart {
        area: "она бывает и от шрифтов компьютера; какой вышла, скажут собранные тела",
        look: "силуэт снимают с того же клипа, который назван рядом",
    }
}

/// Графика, детали которой участвуют в мире поодиночке. С кем они встречаются снаружи, решает она.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Company {
    pub(crate) holder: ClipId,
    pub(crate) rule: Physics,
    pub(crate) clips: BTreeSet<ClipId>,
}

essence::essence! {
    struct Company { holder, rule, clips }
}

/// Клип среди своих соседей.
struct Seat<'v, 'a> {
    views: &'v Lookout<'a>,
    track: &'a Track,
    clip: &'a Clip,
}

impl Seat<'_, '_> {
    fn alone(&self) -> PlaybackClip {
        PlaybackClip::alone(self.views, self.track, self.clip)
    }

    /// Рамка клипа, пока он никуда не упал.
    fn resting_area(&self) -> Option<LaidArea> {
        let (project, knowledge) = (self.views.document(), self.views.knowledge());
        resting_area(project, self.clip, self.clip.start(), knowledge)
    }
}

/// Зачем клип в мире.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    /// Он сам участвует в физике.
    Takes,
    /// Он только даёт веществу форму: источник или сосуд. Остальные его не замечают.
    GivesForm,
    /// То же, но нужно пустое место внутри него: фигуру из одной обводки наполняют, как стакан.
    GivesInside,
}

essence::essence! {
    enum Part { Takes, GivesForm, GivesInside }
}

/// Снимок монтажа из одного клипа.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bare {
    pub(crate) plan: Arc<PlaybackPlan>,
    pub(crate) zoom: f32,
    /// Точка клипа, которая там стоит посреди кадра.
    pub(crate) middle: MaskVector,
    /// Меняется ли форма со временем: у того, кто падает, она остаётся такой, какой была.
    pub(crate) is_alive: bool,
}

/// Куда и насколько крупно клип поставили ради съёмки, следует из рамки его картинки, а рамка — из шрифтов компьютера. Здесь говорят только о документе.
impl Essence for Bare {
    fn tell(&self, words: &mut Words<'_>) {
        let Self {
            plan,
            zoom: _,
            middle: _,
            is_alive,
        } = self;
        words.open();
        words.field("plan", &plan.unplaced());
        words.field("is_alive", is_alive);
        words.close();
    }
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
            plan: Arc::new(
                PlaybackPlan::snapshot(&bare.project)
                    .ok()?
                    .with_drawn_files(),
            ),
            zoom: bare.zoom,
            middle: area.center,
            is_alive: is_led && moves,
        })
    }
}

impl World {
    /// Время, в которое хоть кто-то из участников на экране. Когда их отпустят, знает только расчёт, а это — без него.
    pub(crate) fn reach(&self) -> Range<Time> {
        let bodies = self.members.iter().map(|member| &member.clip);
        let all = bodies.chain(&self.matters).chain(&self.rippled);
        let spans = all.map(PlaybackClip::timeline);
        let whole = spans.map(|span| (span.start(), span.end()));
        let whole = whole.reduce(|one, next| (one.0.min(next.0), one.1.max(next.1)));
        whole.map_or(Time::ZERO..Time::ZERO, |(start, end)| start..end)
    }

    /// Имена предметов: по ним проверки узнают свой мир.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(|member| member.clip.clip.name())
    }

    /// Чем предметы падают. Цвет и имя сюда не входят.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn physics_of_members(
        &self,
    ) -> impl Iterator<Item = (ClipId, Option<&crate::model::physics::Physics>)> {
        let members = self.members.iter();
        members.map(|member| (member.clip.id(), member.clip.clip.physics()))
    }

    /// Все, кто в мире участвует.
    pub(crate) fn takers(&self) -> impl Iterator<Item = ClipId> + '_ {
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
        let views = &project.lookout(tracks, knowledge);
        let shown = tracks.iter().filter(|track| track.visible());
        let clips = shown.flat_map(|track| track.clips().iter().map(move |clip| (track, clip)));
        clips
            .filter(|(_, clip)| {
                clip.enabled() && clip.physics().is_some_and(|own| own.force().is_some())
            })
            .map(|(track, clip)| PlaybackClip::alone(views, track, clip))
            .collect()
    }

    /// Все, кто в мире есть. По ним деталь вошедшей графики узнаёт, что вокруг неё что-то поменялось.
    pub(crate) fn everyone(&self) -> Vec<PlaybackClip> {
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
        let views = &project.lookout(tracks, knowledge);
        let seat = |track, clip| Seat { views, track, clip };
        // Детали стоят на том слое, где лежит их графика.
        let shown = montage.tracks().iter().filter(|track| track.visible());
        let seats: Vec<Seat<'_, '_>> = shown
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
            absent: BTreeSet::new(),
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

    fn add(&mut self, seat: &Seat<'_, '_>) {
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
                let area = seat.resting_area();
                // Ткань — вся картинка целиком: силуэт ей ни к чему.
                let has_form = physics.role() != PhysicsRole::Cloth;
                let bare = area.filter(|_| has_form);
                let bare = bare.and_then(|area| Bare::of(seat.views.document(), clip, area));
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
    fn add_forms(&mut self, seats: &[Seat<'_, '_>]) {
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
                let area = seat.resting_area();
                self.members.push(Member {
                    clip: seat.alone(),
                    area,
                    bare: area.and_then(|area| Bare::of(seat.views.document(), clip, area)),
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
    pub(crate) fn of(clip: &Clip, from: ComesFrom) -> Self {
        if from == ComesFrom::Fills && clip.is_hollow() {
            Self::GivesInside
        } else {
            Self::GivesForm
        }
    }
}
