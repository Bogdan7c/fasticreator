//! Физика, сохранённая файлом, и готовые кадры падения глазами окна: что от монтажа уже лежит, что делают и о чём попросил человек.
//!
//! Считают, пишут, удаляют и перевозят службы [`physics`](crate::session::services::ahead::physics), а кадры рисует `cache.prepare`. На диск окно не ходит.
use super::{EditorApp, range_actions::FRAMES_ARE_OFF};
use crate::{
    engine::{
        ahead::frames::Verdict,
        solids::{CountedOn, KeptStanding, KeptTrouble},
        to_media_time,
    },
    model::time::TimeRange,
    session::{
        services::ahead::physics::{
            forget::{FORGET, ForgetInput, ForgetWhat},
            keep::{KEEP, KeepInput},
            known::KnownPhysics,
            travel::{MOVE, MoveInput},
            waiting::{Awaited, Needed},
        },
        works::Ticket,
    },
    state::kept_physics::{KeptPhysicsFiles, KeptPhysicsView, KeptPhysicsWork, PhysicsNeeds},
    workspace::FrameChoice,
};
use kernel::{ProjectTurn, reasons};
use media_engine::time::MediaRange;
use operations::place_name;
use protocol::{JobState, Place, Refusal};

#[derive(Default)]
pub(super) struct PhysicsDesk {
    /// Последняя просьба человека.
    asked: Option<Asked>,
    /// О каком проекте она была.
    project: ProjectTurn,
}

struct Asked {
    what: What,
    /// О каком монтаже просили. Повторяют просьбу о нём же, хотя на экране уже другая ветка.
    about: Place,
    ticket: Ticket,
}

#[derive(Clone, PartialEq)]
enum What {
    /// Нарисовать кадры этого места.
    Frames(TimeRange),
    Keep,
    /// Убрать. Внутри — вопрос, на который человек ответил «всё равно».
    Forget(Option<String>),
    Bring,
}

impl EditorApp {
    /// Показывает в инспекторе, что известно о файлах и кадрах, и берёт готовое в показ, как только оно появилось.
    pub(super) fn follow_kept_physics(&mut self) {
        let known = self.engine_ports.ahead().physics.clone();
        let open = self.controller.project_turn();
        if std::mem::replace(&mut self.physics.project, open) != open {
            // Просьба и беда прежнего проекта к этому не относятся.
            self.physics.asked = None;
            known.forget_problem();
        }
        let project = self.controller.home().path();
        let edition = known.kept.edition();
        self.playback.look_for_kept(project.as_deref(), edition);
        let world = self.playback.shown_world();
        let left_at = known.trips().into_iter().map(|trip| trip.from);
        let shelf = &self.playback.shelves().physics;
        known.kept.seek(world, shelf, left_at.collect());
        self.ask_again_for_physics();
        let standing = known.kept.standing();
        let files = standing.map_or(KeptPhysicsFiles::Checking, |own| files_of(&own));
        let problem = self.trouble_with_physics(&known);
        let waits = known.awaited().map(|own| self.awaited_first(own));
        let writing = waits.or_else(|| known.working().map(|share| (KeptPhysicsWork::File, share)));
        self.state.kept_physics = KeptPhysicsView {
            is_project_saved: project.is_some(),
            working: writing.or_else(|| self.awaited_physics()),
            is_prepared: self.fall().is_some_and(|range| self.is_rendered(range)),
            files,
            is_shared: problem.as_ref().is_some_and(is_about_sharing),
            problem: problem.map(|refusal| self.physics_trouble_text(&refusal)),
        };
    }

    /// Где на монтаже что-то падает. `None` — нигде.
    fn fall(&self) -> Option<TimeRange> {
        let reach = self.playback.shown_world()?.reach()?;
        TimeRange::new(reach.start, reach.end).ok()
    }

    /// Нарисовано ли это место впрок целиком. Пока монтаж разбирают, думают, что нет.
    fn is_rendered(&self, range: TimeRange) -> bool {
        let Some(plan) = self.engine_ports.ahead().frames.settled() else {
            return false;
        };
        let (start, end) = (to_media_time(range.start()), to_media_time(range.end()));
        let mut parts = plan.within(MediaRange::new(start, end)).peekable();
        parts.peek().is_some() && parts.all(|part| part.verdict == Verdict::Ready)
    }

    /// Просит нарисовать впрок всё место, где что-то падает. Физику для этого помощник считает сам, в своей видеопамяти, и на диск она не ложится.
    pub(super) fn prepare_physics(&mut self) {
        if self.workspace.settings().render_cache.frames == FrameChoice::Off {
            return self.state.notify(FRAMES_ARE_OFF);
        }
        if let Some(range) = self.fall()
            && self.state.kept_physics.working.is_none()
        {
            self.ask_about_physics(What::Frames(range), self.shown_place());
        }
    }

    /// Просит посчитать физику монтажа на экране и сохранить рядом с проектом.
    pub(super) fn keep_physics(&mut self) {
        if self.state.kept_physics.working.is_none() {
            self.ask_about_physics(What::Keep, self.shown_place());
        }
    }

    /// Убирает сохранённое рядом с проектом: дальше физику снова считает этот компьютер.
    pub(super) fn forget_kept_physics(&mut self) {
        self.ask_about_physics(What::Forget(None), self.shown_place());
    }

    /// То же, хотя она нужна ещё кому-то. Согласие относится к вопросу, который сейчас на экране: нет его — спросят.
    pub(super) fn forget_shared_physics(&mut self) {
        let known = self.engine_ports.ahead().physics.clone();
        let asked = self.trouble_with_physics(&known).filter(is_about_sharing);
        let question =
            asked.and_then(|refusal| Some(refusal.details.get("question")?.as_str()?.to_owned()));
        self.ask_about_physics(What::Forget(question), self.shown_place());
    }

    /// Привозит физику, которая осталась рядом с прежним файлом проекта.
    pub(super) fn bring_physics(&mut self) {
        self.ask_about_physics(What::Bring, self.shown_place());
    }

    fn shown_place(&self) -> Place {
        place_name(self.controller.place(), self.controller.variant())
    }

    fn ask_about_physics(&mut self, what: What, about: Place) {
        let Place {
            variant,
            sequence,
            look,
            format,
        } = about.clone();
        let ticket = match &what {
            What::Frames(range) => self.orders_frames_of(&about, *range),
            What::Keep => self.controller.order(
                KEEP,
                &KeepInput {
                    variant: Some(variant),
                    sequence,
                    look,
                    format,
                },
            ),
            What::Forget(agreed) => self.controller.order(
                FORGET,
                &ForgetInput {
                    what: ForgetWhat::Montage,
                    agreed: agreed.clone(),
                    variant: Some(variant),
                    sequence,
                    look,
                    format,
                },
            ),
            What::Bring => self.controller.order(MOVE, &MoveInput {}),
        };
        self.physics.asked = Some(Asked {
            what,
            about,
            ticket,
        });
    }

    /// Пока считали, физику поправили: человек ждёт нынешней, и просят о ней — в том же монтаже. Его больше нет — отказ об этом и скажет.
    fn ask_again_for_physics(&mut self) {
        let Some(Asked {
            what,
            about,
            ticket,
        }) = &self.physics.asked
        else {
            return;
        };
        let (what, about) = (what.clone(), about.clone());
        if self.controller.work_state(ticket) == JobState::Outdated {
            self.ask_about_physics(what, about);
        }
    }

    /// Чего ждёт запись, словами окна.
    fn awaited_first(&self, awaited: Awaited) -> (KeptPhysicsWork, f32) {
        let Awaited { what, clip, share } = awaited;
        let needs = match what {
            Needed::ObjectMask => PhysicsNeeds::Outline,
            Needed::Cover => PhysicsNeeds::Cover,
            Needed::SteadyPath => PhysicsNeeds::SteadyPath,
        };
        let mut clips = self.controller.document().clips_everywhere();
        let clip = clips.find(|own| own.id() == clip);
        // Клип могли только что убрать: работа вот-вот об этом узнает.
        let clip = clip.map_or_else(String::new, |own| own.name().to_owned());
        (KeptPhysicsWork::Waits { needs, clip }, share)
    }

    /// О чём попросили и чего ещё ждут.
    fn awaited_physics(&self) -> Option<(KeptPhysicsWork, f32)> {
        let asked = self.physics.asked.as_ref()?;
        let work = match asked.what {
            What::Frames(_) => KeptPhysicsWork::Frames,
            What::Keep => KeptPhysicsWork::File,
            What::Forget(_) | What::Bring => return None,
        };
        let share = match self.controller.work_state(&asked.ticket) {
            JobState::Running { progress } | JobState::Publishing { progress } => progress,
            state if state.is_over() => return None,
            _ => None,
        };
        Some((work, share.unwrap_or(0.0)))
    }

    /// Почему не вышло последнее, о чём просили у монтажа на экране: служба говорит об этом сама, а до дела могло и не дойти.
    fn trouble_with_physics(&self, known: &KnownPhysics) -> Option<Refusal> {
        let shown = self.shown_place();
        known.problem_of(&shown).or_else(|| {
            let asked = self.physics.asked.as_ref();
            let asked = asked.filter(|asked| asked.about == shown)?;
            match self.controller.work_state(&asked.ticket) {
                JobState::Failed { refusal } => Some(refusal),
                _ => None,
            }
        })
    }
}

const fn files_of(standing: &KeptStanding) -> KeptPhysicsFiles {
    match standing {
        KeptStanding {
            kept: Some(_),
            is_for_former_look: true,
            ..
        } => KeptPhysicsFiles::ForFormerLook,
        KeptStanding {
            kept: Some(bytes), ..
        } => KeptPhysicsFiles::Kept(*bytes),
        KeptStanding {
            left_at: Some(_), ..
        } => KeptPhysicsFiles::LeftBehind,
        KeptStanding {
            trouble: Some(trouble),
            ..
        } => match trouble {
            KeptTrouble::Damaged(CountedOn::ThisComputer) => KeptPhysicsFiles::Damaged,
            KeptTrouble::Damaged(CountedOn::AnotherComputer) => {
                KeptPhysicsFiles::DamagedFromElsewhere
            }
            KeptTrouble::Unreadable => KeptPhysicsFiles::Unreadable,
        },
        own if own.outdated.is_empty() => KeptPhysicsFiles::Nothing,
        _ => KeptPhysicsFiles::Outdated,
    }
}

/// Спрашивают ли, убирать ли то, что нужно ещё кому-то.
fn is_about_sharing(refusal: &Refusal) -> bool {
    refusal.reason.as_deref() == Some(reasons::PHYSICS_NEEDED_ELSEWHERE)
}

#[cfg(test)]
#[path = "physics_desk_tests.rs"]
mod tests;
