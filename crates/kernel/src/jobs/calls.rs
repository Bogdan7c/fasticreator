//! Кого из исполнителей звать.
//!
//! Звонок у каждого свой: за разбором файла приходят те, кто разбирает файлы, а качающие модель и не просыпаются. Скачивание рассказывает о себе по
//! десять раз в секунду, и общий звонок гонял бы к замку ядра всех.
use crate::bell::{Bell, Ear};
use std::collections::BTreeSet;

/// Звонки исполнителей по видам работ, за которые они берутся.
#[derive(Debug, Default)]
pub(crate) struct Calls(Vec<(BTreeSet<String>, Bell)>);

impl Calls {
    /// Слышит только о работах этих видов. Тем, кто делает одно и то же, хватает одного звонка на всех.
    pub fn ear(&mut self, kinds: &[&str]) -> Ear {
        let kinds: BTreeSet<String> = kinds.iter().map(|kind| (*kind).to_owned()).collect();
        if let Some((_, bell)) = self.0.iter().find(|(own, _)| *own == kinds) {
            return bell.ear();
        }
        let bell = Bell::default();
        let ear = bell.ear();
        self.0.push((kinds, bell));
        ear
    }

    /// Зовёт всех, кто взялся бы за такую работу.
    pub fn ring(&self, kind: &str) {
        let own = self.0.iter().filter(|(kinds, _)| kinds.contains(kind));
        own.for_each(|(_, bell)| bell.ring());
    }
}
