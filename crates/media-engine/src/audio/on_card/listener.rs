//! Кто ждёт звук и сколько времени ради графов на это ещё есть.
use super::allowance::Allowance;
use crate::journal::CurrentWork;

/// Кто ждёт звук.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Urgency {
    /// Файл: важен каждый отсчёт, а срока нет.
    #[default]
    File,
    /// Человек: звук нужен к сроку.
    Live,
}

/// Получатель звука. Один на всё сведение: копии достаются дорожкам, клипам и вложенным монтажам, а запас времени у
/// них общий.
#[derive(Clone, Default)]
pub(in crate::audio) struct Listener {
    pub(in crate::audio) urgency: Urgency,
    pub(in crate::audio) allowance: Allowance,
    /// Внутри какой работы сводят прямо сейчас: по ней журнал связывает клипы и ожидания видеокарты с куском звука.
    pub(in crate::audio) work: CurrentWork,
}
