//! Физика, сохранённая файлом, глазами окна: что от монтажа уже лежит, что пишут и о чём попросил человек.
//!
//! Считают, пишут, удаляют и перевозят службы [`physics`](crate::session::services::ahead::physics). На диск окно не ходит.
use super::EditorApp;
use crate::{
    engine::solids::KeepPlace,
    session::{
        services::ahead::physics::{
            forget::{FORGET, ForgetInput},
            keep::{KEEP, KeepInput, KeptIn},
        },
        works::Ticket,
    },
    state::kept_physics::{KeptPhysicsPlace, KeptPhysicsView},
};
use kernel::ProjectTurn;
use operations::place_name;
use protocol::{JobState, Refusal};

#[derive(Default)]
pub(super) struct PhysicsDesk {
    /// Последняя просьба человека.
    asked: Option<Asked>,
    /// О каком проекте она была.
    project: ProjectTurn,
}

struct Asked {
    what: What,
    ticket: Ticket,
}

#[derive(Clone, Copy)]
enum What {
    Keep(KeptIn),
    Forget,
}

impl From<KeepPlace> for KeptPhysicsPlace {
    fn from(place: KeepPlace) -> Self {
        match place {
            KeepPlace::Cache => Self::Cache,
            KeepPlace::Project => Self::Project,
        }
    }
}

impl EditorApp {
    /// Показывает в инспекторе, что известно о файлах, и берёт готовое в показ, как только оно появилось.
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
        known.kept.seek(world, &self.playback.shelves().physics);
        self.ask_again_for_physics();
        let standing = known.kept.standing();
        let problem = known.problem().or_else(|| self.why_not_begun());
        self.state.kept_physics = KeptPhysicsView {
            is_project_saved: project.is_some(),
            working: known
                .working()
                .map(|(place, share)| (place.into(), share))
                .or_else(|| self.waits_to_be_kept()),
            is_prepared: standing.is_prepared,
            kept: standing.kept,
            is_outdated: !standing.outdated.is_empty(),
            problem: problem.map(|refusal| self.controller.refusal_text(&refusal)),
        };
    }

    /// Просит посчитать физику монтажа на экране и сохранить.
    pub(super) fn keep_physics(&mut self, place: KeptIn) {
        if self.state.kept_physics.working.is_none() {
            self.ask_about_physics(What::Keep(place));
        }
    }

    /// Убирает сохранённое рядом с проектом: дальше физику снова считает этот компьютер.
    pub(super) fn forget_kept_physics(&mut self) {
        self.ask_about_physics(What::Forget);
    }

    fn ask_about_physics(&mut self, what: What) {
        let place = place_name(self.controller.place(), self.controller.variant());
        let ticket = match what {
            What::Keep(kept_in) => self.controller.order(
                KEEP,
                &KeepInput {
                    place: kept_in,
                    variant: Some(place.variant),
                    sequence: place.sequence,
                    look: place.look,
                    format: place.format,
                },
            ),
            What::Forget => self.controller.order(
                FORGET,
                &ForgetInput {
                    variant: Some(place.variant),
                    sequence: place.sequence,
                    look: place.look,
                    format: place.format,
                },
            ),
        };
        self.physics.asked = Some(Asked { what, ticket });
    }

    /// Пока считали, физику поправили: человек ждёт нынешней, и просят о ней.
    fn ask_again_for_physics(&mut self) {
        let Some(Asked { what, ticket }) = &self.physics.asked else {
            return;
        };
        let what = *what;
        if self.controller.work_state(ticket) == JobState::Outdated {
            self.ask_about_physics(what);
        }
    }

    /// О записи попросили, а очередь до неё ещё не дошла.
    fn waits_to_be_kept(&self) -> Option<(KeptPhysicsPlace, f32)> {
        let asked = self.physics.asked.as_ref()?;
        let What::Keep(place) = asked.what else {
            return None;
        };
        let is_waiting = !self.controller.work_state(&asked.ticket).is_over();
        is_waiting.then_some((KeepPlace::from(place).into(), 0.0))
    }

    /// До самого дела не дошло: просьбу не взяли.
    fn why_not_begun(&self) -> Option<Refusal> {
        let asked = self.physics.asked.as_ref()?;
        match self.controller.work_state(&asked.ticket) {
            JobState::Failed { refusal } => Some(refusal),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "physics_desk_tests.rs"]
mod tests;
