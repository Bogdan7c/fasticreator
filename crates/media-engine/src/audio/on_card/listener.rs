//! Кто ждёт звук, сколько времени ради графов на это ещё есть и чем их блоки едут к видеокарте.
use super::{allowance::Allowance, convoy::Convoy};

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
#[derive(Clone, Default)]
pub(in crate::audio) struct Listener {
    pub(in crate::audio) urgency: Urgency,
    pub(in crate::audio) allowance: Allowance,
    pub(in crate::audio) convoy: Convoy,
}
