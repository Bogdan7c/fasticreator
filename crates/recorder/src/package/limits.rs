//! Какие выводы по пакету сделать нельзя и из-за чего.
use super::PieceKind;
use crate::{
    entry::{Entry, Period},
    forms::named_kinds,
    story::Story,
};
use serde::Serialize;
use std::collections::BTreeSet;
use trace::Level;

named_kinds! {
    pub enum Conclusion {
        /// «Этого не было»: для него нужны все записи до последней.
        SomethingDidNotHappen = "something_did_not_happen",
        /// Назвать причину задержки или ошибки.
        TheCause = "the_cause",
        /// Сравнить время видеокарты и процессора.
        CardAgainstProcessor = "card_against_processor",
        /// Собрать ту же картинку заново.
        SamePicture = "same_picture",
        /// Сравнить картинку с правильной.
        WhatWasOnScreen = "what_was_on_screen",
        WhatWasHeard = "what_was_heard",
        /// Найти место в коде той же сборки.
        PlaceInCode = "place_in_code",
        /// Винить или оправдать драйвер.
        DriverFault = "driver_fault",
        /// Повторить гонку потоков или сбой видеокарты. Записи этого не дают никогда.
        SameRace = "same_race",
    }
}

/// Вывод, который сделать нельзя.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Limit {
    pub conclusion: Conclusion,
    /// Каких кусков не хватает. Пусто — мешает не пропажа куска, а потери или сама природа записи.
    pub lacking: Vec<PieceKind>,
}

/// Что нужно каждому выводу.
const NEEDS: &[(Conclusion, &[PieceKind])] = &[
    (Conclusion::SomethingDidNotHappen, &[PieceKind::Records]),
    (Conclusion::TheCause, &[PieceKind::Records]),
    (Conclusion::CardAgainstProcessor, &[PieceKind::Records]),
    (
        Conclusion::SamePicture,
        &[
            PieceKind::Document,
            PieceKind::Inputs,
            PieceKind::Settings,
            PieceKind::Seeds,
            PieceKind::Build,
            PieceKind::Driver,
        ],
    ),
    (Conclusion::WhatWasOnScreen, &[PieceKind::Frame]),
    (Conclusion::WhatWasHeard, &[PieceKind::Sound]),
    (Conclusion::PlaceInCode, &[PieceKind::Build]),
    (
        Conclusion::DriverFault,
        &[PieceKind::Driver, PieceKind::System, PieceKind::Log],
    ),
];

/// `present` — куски, которые есть и целы; `story` — журнал, если он прочитался.
pub(super) fn limits(present: &BTreeSet<PieceKind>, story: Option<&Story>) -> Vec<Limit> {
    let mut limits = Vec::new();
    for (conclusion, needs) in NEEDS {
        let needs = needs.iter().filter(|kind| !present.contains(kind));
        let lacking: Vec<PieceKind> = needs.copied().collect();
        if !lacking.is_empty() || story.is_some_and(|story| is_in_doubt(*conclusion, story)) {
            limits.push(Limit {
                conclusion: *conclusion,
                lacking,
            });
        }
    }
    limits.push(Limit {
        conclusion: Conclusion::SameRace,
        lacking: Vec::new(),
    });
    limits
}

/// Мешает ли выводу сам журнал, даже целый.
fn is_in_doubt(conclusion: Conclusion, story: &Story) -> bool {
    let during = story.period().unwrap_or(Period::ALWAYS);
    match conclusion {
        Conclusion::SomethingDidNotHappen => {
            !story.losses().is_empty() || !story.blind_below(Level::Events, during).is_empty()
        }
        Conclusion::TheCause => {
            let mut entries = story.entries().iter();
            entries.any(Entry::misses_links)
                || !story.losses().is_empty()
                || !story.blind_below(Level::Telemetry, during).is_empty()
        }
        Conclusion::CardAgainstProcessor => {
            let mut entries = story.entries().iter();
            entries.any(|entry| story.on_processor(entry.at).is_none())
        }
        Conclusion::SamePicture
        | Conclusion::WhatWasOnScreen
        | Conclusion::WhatWasHeard
        | Conclusion::PlaceInCode
        | Conclusion::DriverFault
        | Conclusion::SameRace => false,
    }
}
