//! Каким документ видит правка: каким он хранится, каким показан или без отличий вида и формата.
use super::{CompoundEdit, EditorCommand};
use crate::model::project::Delivery;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ground {
    /// Каким он хранится: списки видов и форматов.
    Stored,
    /// Первый вид в основном кадре: таблица одна на все виды и форматы, и диаграммы обновляются в основе.
    Base,
    /// Открытый вид в основном кадре: в нём живёт содержимое составных клипов, поэтому собирают и разбирают их тоже в нём.
    MainFrame,
    /// Каким он на экране: в открытом виде и формате.
    Shown,
    /// Части группы видят документ по-разному, и каждая раскладывает его для себя.
    OfEachPart,
}

impl Ground {
    pub(super) fn of(command: &EditorCommand) -> Self {
        match command {
            EditorCommand::Group(parts) => Self::of_parts(parts),
            EditorCommand::Frames(_)
            | EditorCommand::Compound(
                CompoundEdit::Look { .. }
                | CompoundEdit::MarkTemplate { .. }
                // Новое издание шаблона приносит свои виды сразу все.
                | CompoundEdit::AcceptTemplate {
                    delivery: Delivery::Renew | Delivery::Swap { .. },
                    ..
                },
            )
            // Инструменты, ноты и темп одни на все монтажи, виды и форматы.
            | EditorCommand::EditInstrument { .. }
            | EditorCommand::EditPattern { .. }
            | EditorCommand::EditMusic(_) => Self::Stored,
            EditorCommand::EditTable(_)
            | EditorCommand::Compound(
                CompoundEdit::AddChart { .. } | CompoundEdit::EditChart { .. },
            ) => Self::Base,
            EditorCommand::Compound(
                CompoundEdit::Fold { .. } | CompoundEdit::BreakApart { .. },
            ) => Self::MainFrame,
            _ => Self::Shown,
        }
    }

    /// Одинаковым частям документ раскладывают один раз на всех.
    fn of_parts(parts: &[EditorCommand]) -> Self {
        let mut grounds = parts.iter().map(Self::of);
        let first = grounds.next().unwrap_or(Self::Shown);
        if grounds.all(|ground| ground == first) {
            first
        } else {
            Self::OfEachPart
        }
    }
}
