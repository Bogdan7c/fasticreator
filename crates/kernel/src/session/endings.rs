//! Концы работ, которые документа не правят: рассказать итог, выучить ответы, поставить готовый файл на место.
//!
//! Порядок у всех один. Вне замка снимают документ и считают по нему входы. Под замком смотрят, тот ли это ещё документ, и решают сразу:
//! сверка и конец работы — одно мгновение, и поправить между ними нечего. Документ ушёл вперёд — считают входы заново.
//!
//! Файл ставят на место дольше мгновения, поэтому под замком работе лишь разрешают начать. С этого мига её не отменить, а тот, кого больше
//! не ждут, такого разрешения уже не получит.
use super::{
    Session,
    host::{Learned, ProjectTurn},
    lock::shielded,
    package::moves_on,
    reads::Frozen,
    state::Inside,
};
use crate::{
    jobs::{Inputs, JobRun, NotPublished, Outcome, PROJECT_INPUT, Settled},
    time::Now,
};
use document::model::{knowledge::Knowledge, project::Project};
use protocol::{InputVersions, Refusal, Value, VariantId};

/// Считает нынешние версии всего, что служба назвала входами. Зовут не один раз и вне замка.
pub type InputsNow<'a> = dyn Fn(&Project, &Knowledge) -> InputVersions + 'a;

/// Готовый итог работы, которая документа не правит.
pub struct JobEnd<'a> {
    pub told: Option<Value>,
    pub inputs: &'a InputsNow<'a>,
    /// Ответы, которые теперь известны всем службам. Узнаёт их документ, только если итог принят, и под тем же замком.
    pub learned: Option<&'a Learned>,
}

/// Входы работы, какими их застали.
enum Checked {
    /// До документа работе дела нет.
    Beside,
    /// Проекта или ветки, для которых считали, больше нет.
    Gone,
    Seen {
        frozen: Box<Frozen>,
        versions: InputVersions,
    },
}

impl Checked {
    const fn inputs<'a>(&'a self, nothing: &'a InputVersions) -> Inputs<'a> {
        match self {
            Self::Beside => Inputs::Now(nothing),
            Self::Gone => Inputs::Gone,
            Self::Seen { versions, .. } => Inputs::Now(versions),
        }
    }

    /// Прежние ответы служб вместе с новыми. `None` — новые о проекте, которого уже нет.
    fn joined(&self, learned: &Learned) -> Option<Knowledge> {
        match self {
            Self::Seen { frozen, .. } if frozen.project == learned.about => {
                Some(frozen.knowledge.joined_by(&learned.seen, &learned.told))
            }
            _ => None,
        }
    }
}

impl Inside {
    /// Не изменилось ли с тех пор ничего, по чему считали входы.
    fn is_as_seen(&self, checked: &Checked) -> bool {
        let Checked::Seen { frozen, .. } = checked else {
            return true;
        };
        let branch = self.branch(frozen.variant);
        self.check_world(frozen.project.0).is_ok()
            && branch.is_ok_and(|branch| {
                let known = branch.editor.knowledge().revision();
                branch.revision() == frozen.revision && known == frozen.knowledge.revision()
            })
    }
}

impl Session {
    /// Входы этой работы сейчас. `about` — проект, для которого она считала.
    fn look_at_inputs(
        &self,
        run: &JobRun,
        about: Option<ProjectTurn>,
        inputs: &InputsNow<'_>,
    ) -> Result<Checked, Refusal> {
        let Some(about) = about else {
            return Ok(Checked::Beside);
        };
        let variant = run.input().map_or(VariantId::MAIN, |input| input.variant);
        let frozen = self.within(|inside, _| {
            inside.check_world(about.0)?;
            inside.frozen(variant)
        });
        let Ok(frozen) = frozen else {
            return Ok(Checked::Gone);
        };
        let mut versions = shielded(|| inputs(&frozen.document, &frozen.knowledge))?;
        versions.insert(PROJECT_INPUT.to_owned(), about.0);
        Ok(Checked::Seen {
            frozen: Box::new(frozen),
            versions,
        })
    }

    pub(super) fn finish_with(&self, run: JobRun, end: &JobEnd<'_>) -> Settled {
        let about = project_of(&run).or(end.learned.map(|learned| learned.about));
        let nothing = InputVersions::new();
        let mut finishing = Some(run);
        let mut left = self.within(|inside, _| inside.limits.attempts.get());
        let refusal = loop {
            let Some(run) = &finishing else {
                return Settled::Stopped;
            };
            if left == 0 {
                break moves_on(self.within(|inside, _| inside.limits.attempts.get()));
            }
            left -= 1;
            let checked = match self.look_at_inputs(run, about, end.inputs) {
                Ok(checked) => checked,
                Err(refusal) => break refusal,
            };
            let joined = end.learned.map(|learned| checked.joined(learned));
            let done = Outcome::Done(end.told.clone());
            let settled = self.within(|inside, now| {
                if !inside.is_as_seen(&checked) {
                    inside.spent.leave(joined);
                    return None;
                }
                let run = finishing.take()?;
                let settled = if matches!(joined, Some(None)) {
                    inside.hub.finish_job_for_nothing(run, done, now)
                } else {
                    inside
                        .hub
                        .settle_job(run, done, checked.inputs(&nothing), now)
                };
                match joined.flatten() {
                    Some(joined) if settled == Settled::Accepted => inside.learn(joined),
                    late => inside.spent.leave(late),
                }
                Some(settled)
            });
            if let Some(settled) = settled {
                if settled == Settled::Accepted && end.learned.is_some() {
                    self.tell_who_waited();
                }
                return settled;
            }
        };
        match finishing {
            Some(run) => self.within(|inside, now| {
                let ordered = run.versions().clone();
                let failed = Outcome::Failed(refusal);
                inside.hub.finish_job(run, failed, &ordered, now)
            }),
            None => Settled::Stopped,
        }
    }

    pub(super) fn begin_publishing(
        &self,
        run: &JobRun,
        inputs: &InputsNow<'_>,
    ) -> Result<(), NotPublished> {
        let nothing = InputVersions::new();
        let attempts = self.within(|inside, _| inside.limits.attempts.get());
        for _ in 0..attempts {
            let checked = self.look_at_inputs(run, project_of(run), inputs);
            let checked = checked.map_err(NotPublished::Refused)?;
            let begun = self.within(|inside, now: Now| {
                let is_same = inside.is_as_seen(&checked);
                is_same.then(|| {
                    inside
                        .hub
                        .begin_publishing(run, checked.inputs(&nothing), now)
                })
            });
            if let Some(begun) = begun {
                return begun;
            }
        }
        Err(NotPublished::Refused(moves_on(attempts)))
    }
}

/// Проект, для которого работа считает. `None` — ни для какого.
fn project_of(run: &JobRun) -> Option<ProjectTurn> {
    run.versions().get(PROJECT_INPUT).copied().map(ProjectTurn)
}
