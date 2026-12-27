//! Что программа добавляет в отчёт сверх записей журнала. Ни документа, ни путей, ни имён здесь нет.

use recorder::{Cancel, Evidence, Fact, Missing, Offer, Period, PieceKind};
use std::io::{self, Write};

/// Сведения о сборке и машине на момент сохранения отчёта.
#[derive(Debug, Clone, Default)]
pub(super) struct ProgramFacts {
    /// Видеокарта и драйвер. `None` — окно ещё не открыло видеокарту.
    pub card: Option<String>,
}

impl Evidence for ProgramFacts {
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
        if let Some(card) = &self.card {
            facts.push(fact(PieceKind::Driver, "video card", card));
        }
        facts
    }

    fn offers(&self, _: Period) -> Vec<Offer> {
        Vec::new()
    }

    fn missing(&self) -> Vec<Missing> {
        Vec::new()
    }

    fn write(&self, key: &str, _: &mut dyn Write, _: &Cancel) -> io::Result<()> {
        // Кусков на заказ программа не предлагает: просить нечего.
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("куска `{key}` у программы нет"),
        ))
    }
}
