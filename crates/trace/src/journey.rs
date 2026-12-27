//! Номера, которые едут вместе с работой: из какого плана кадр, ради чего отправка, чем всё вызвано.
//!
//! Размер у каждого постоянный, копия ничего не выделяет, поэтому их кладут прямо в задание потоку. Чего не
//! знают, то так и названо: `None` значит «неизвестно», а не «ничего не было».
use crate::{
    ids::{FrameId, Id, JobId, PlanId, Reference, SubmissionId},
    record::LINKS,
};

/// Почему появилась работа. Причин бывает несколько: план собирают после двух правок подряд, кадр ждёт и
/// декодера, и физики. Пусто — причина неизвестна.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Causes {
    known: [Option<Id>; LINKS],
    is_cut: bool,
}

impl Causes {
    pub const UNKNOWN: Self = Self {
        known: [None; LINKS],
        is_cut: false,
    };

    /// Добавляет причину. Неизвестная и уже названная ничего не меняют. Больше, чем помещается в одну запись, не
    /// едет: лишнее пропадает, но [`is_cut`](Self::is_cut) об этом помнит.
    #[must_use]
    pub fn with(mut self, cause: impl Reference) -> Self {
        let Some(cause) = cause.id() else {
            return self;
        };
        if self.iter().any(|known| known == cause) {
            return self;
        }
        match self.known.iter_mut().find(|place| place.is_none()) {
            Some(place) => *place = Some(cause),
            None => self.is_cut = true,
        }
        self
    }

    pub fn iter(&self) -> impl Iterator<Item = Id> {
        self.known.into_iter().flatten()
    }

    pub fn is_unknown(&self) -> bool {
        self.known.iter().all(Option::is_none)
    }

    /// Причин было больше, чем поместилось.
    pub const fn is_cut(&self) -> bool {
        self.is_cut
    }
}

/// План воспроизведения и то, из-за чего его собрали: операция человека, версия документа, готовая фоновая
/// работа. Приходит снаружи вместе с самим планом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanTrace {
    pub plan: PlanId,
    pub causes: Causes,
}

impl PlanTrace {
    /// Новый план с неизвестными причинами.
    pub fn fresh() -> Self {
        Self {
            plan: PlanId::fresh(),
            causes: Causes::UNKNOWN,
        }
    }

    #[must_use]
    pub fn caused_by(mut self, cause: impl Reference) -> Self {
        self.causes = self.causes.with(cause);
        self
    }
}

/// Номера одного кадра. Едут с ним от заказа до показа через все потоки и очереди.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTrace {
    pub plan: Option<PlanId>,
    /// `None` — работа не для кадра: звук, фоновый расчёт, проверка.
    pub frame: Option<FrameId>,
    /// Работа, внутри которой сейчас находятся. Её частям сослаться друг на друга нельзя: место под причины в
    /// записи кончилось бы на пятом клипе. Поэтому части пишут о ней, а целое называет причиной её одну.
    pub work: Option<JobId>,
    /// Отправка, после которой кадр дорисован.
    pub submission: Option<SubmissionId>,
}

impl FrameTrace {
    pub const UNKNOWN: Self = Self {
        plan: None,
        frame: None,
        work: None,
        submission: None,
    };

    /// Новый кадр плана.
    pub fn ordered(plan: Option<PlanId>) -> Self {
        Self {
            plan,
            frame: Some(FrameId::fresh()),
            work: Some(JobId::fresh()),
            submission: None,
        }
    }

    /// Работа не для кадра.
    pub const fn of_work(work: Option<JobId>) -> Self {
        Self {
            work,
            ..Self::UNKNOWN
        }
    }

    /// Тот же кадр внутри части `work` его работы.
    #[must_use]
    pub const fn inside(self, work: JobId) -> Self {
        Self {
            work: Some(work),
            ..self
        }
    }

    /// Ради чего работают: кадр, а если это не для кадра — сама работа.
    pub fn purpose(self) -> Option<Id> {
        self.frame.id().or(self.work.id())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ids::{OperationId, RevisionId};

    #[test]
    fn unknown_and_repeated_causes_take_no_place() {
        let causes = Causes::UNKNOWN
            .with(None::<OperationId>)
            .with(OperationId::new(1))
            .with(RevisionId::new(1))
            .with(OperationId::new(1));
        let known: Vec<Id> = causes.iter().collect();
        assert_eq!(
            known,
            [OperationId::new(1).into(), RevisionId::new(1).into()]
        );
        assert!(!causes.is_unknown() && !causes.is_cut());
        assert!(Causes::UNKNOWN.with(None::<Id>).is_unknown());
    }

    #[test]
    fn too_many_causes_are_cut_and_say_so() {
        let all = (0..LINKS as u64).fold(Causes::UNKNOWN, |causes, number| {
            causes.with(OperationId::new(number))
        });
        assert!(!all.is_cut());
        let more = all.with(RevisionId::new(1));
        assert!(more.is_cut());
        assert_eq!(more.iter().count(), LINKS);
    }

    #[test]
    fn numbers_given_here_never_repeat_and_never_meet_the_registry() {
        let frames = [(); 3].map(|()| FrameTrace::ordered(None));
        assert_ne!(frames[0].frame, frames[1].frame);
        assert_ne!(frames[1].work, frames[2].work);
        // Реестр работ ядра считает с единицы.
        assert!(frames[0].work.unwrap().number() > u64::from(u32::MAX));
        assert_ne!(PlanTrace::fresh().plan, PlanTrace::fresh().plan);
    }

    #[test]
    fn the_purpose_is_the_frame_and_without_it_the_work() {
        let frame = FrameTrace::ordered(None);
        assert_eq!(frame.purpose(), frame.frame.id());
        let work = JobId::new(7);
        assert_eq!(FrameTrace::of_work(Some(work)).purpose(), Some(work.into()));
        assert_eq!(FrameTrace::UNKNOWN.purpose(), None);
        assert_eq!(frame.inside(work).purpose(), frame.frame.id());
    }
}
