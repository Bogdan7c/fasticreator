//! Что программа добавляет в отчёт сверх записей журнала: сборку, машину и рассказ словами. Ни документа, ни путей,
//! ни имён здесь нет.

use recorder::{Cancel, Evidence, Fact, Missing, Offer, Period, PieceKind, Sensitivity, Size};
use std::{
    collections::BTreeSet,
    io::{self, Write},
};

/// Ключ, под которым пакет просит рассказ.
const STORY: &str = "story";

/// Сведения о сборке и машине на момент сохранения отчёта.
#[derive(Debug, Clone, Default)]
pub(super) struct ProgramFacts {
    /// Видеокарта и драйвер. `None` — окно ещё не открыло видеокарту.
    pub card: Option<String>,
}

/// Всё, что программа прикладывает к одному отчёту.
#[derive(Debug, Clone)]
pub(super) struct Report {
    pub facts: ProgramFacts,
    /// Что случилось, когда и почему — фразами страницы. Фразы составляет окно.
    pub story: String,
}

impl Report {
    /// Обычный текст, который человек прочтёт без инструмента.
    fn text(&self) -> String {
        let card = self.facts.card.as_deref().unwrap_or("not known");
        format!(
            "{}\n\nEditor version: {}\nVideo card: {card}\nSystem: {} {}\n\n\
             The other files here are the machine records of the same moments. This text holds nothing from your \
             project.\n",
            self.story,
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
    }
}

impl Evidence for Report {
    fn facts(&self) -> Vec<Fact> {
        let fact = |kind, name: &str, value: &str| Fact {
            kind,
            name: name.to_owned(),
            value: value.to_owned(),
        };
        let mut facts = vec![
            fact(PieceKind::Build, "version", env!("CARGO_PKG_VERSION")),
            fact(PieceKind::System, "os", std::env::consts::OS),
            fact(PieceKind::System, "processor", std::env::consts::ARCH),
        ];
        if let Some(card) = &self.facts.card {
            facts.push(fact(PieceKind::Driver, "video card", card));
        }
        facts
    }

    fn offers(&self, _: Period) -> Vec<Offer> {
        vec![Offer {
            key: STORY.to_owned(),
            kind: PieceKind::Log,
            title: "What happened".to_owned(),
            format: "plain text".to_owned(),
            extension: "txt".to_owned(),
            sensitivity: BTreeSet::from([Sensitivity::Technical, Sensitivity::SystemDetails]),
            size: Size::Exactly(self.text().len() as u64),
        }]
    }

    fn missing(&self) -> Vec<Missing> {
        Vec::new()
    }

    fn write(&self, key: &str, to: &mut dyn Write, _: &Cancel) -> io::Result<()> {
        if key != STORY {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("куска `{key}` у программы нет"),
            ));
        }
        to.write_all(self.text().as_bytes())
    }
}
