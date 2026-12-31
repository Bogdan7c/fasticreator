//! Кто ждёт звук, сколько времени ради графов на это ещё есть и чем их блоки едут к видеокарте.
use super::{allowance::Allowance, convoy::Convoy};
use crate::journal::CurrentWork;
use std::ops::Range;

/// Кто ждёт звук.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Urgency {
    /// Файл: важен каждый отсчёт, а срока нет.
    #[default]
    File,
    /// Человек: звук нужен к сроку.
    Live,
}

/// Получатель звука. Один на всё сведение: копии достаются дорожкам, клипам и вложенным монтажам, а запас времени и
/// отправка у них общие.
#[derive(Clone)]
pub(in crate::audio) struct Listener {
    pub(in crate::audio) urgency: Urgency,
    pub(in crate::audio) allowance: Allowance,
    /// Внутри какой работы сводят прямо сейчас: по ней журнал связывает клипы и ожидания видеокарты с куском звука.
    pub(in crate::audio) work: CurrentWork,
    pub(in crate::audio) convoy: Convoy,
    /// Какие отсчёты меряют. Дорожки читают и дальше: лимитеру и слоям эффектов звук нужен вперёд.
    pub(in crate::audio) metered: Range<i64>,
}

impl Default for Listener {
    fn default() -> Self {
        let work = CurrentWork::default();
        Self {
            urgency: Urgency::default(),
            allowance: Allowance::default(),
            convoy: Convoy::for_work(work.clone()),
            metered: i64::MIN..i64::MAX,
            work,
        }
    }
}
