//! Один и тот же перенос, сделанный дважды: документы обязаны совпасть во всём, кроме номеров нового. Номер выдаётся один
//! раз, поэтому дорожка, которая появилась во второй раз, законно зовётся иначе.
use super::{Window, seconds};
use crate::{
    editor::EditorCommand,
    model::{
        project::{ClipSpec, Project},
        time::TimeRange,
    },
    project_file::{Renumbering, decode, decode_renumbered, encode},
};

/// Документ после правки и номер, с которого она называла новое.
pub(super) struct Numbered {
    document: Project,
    first_new: u64,
}

impl Numbered {
    /// Выполняет `edit` и запоминает, что получилось. Счётчик у снимков общий, поэтому спрашивают его до правки.
    pub(super) fn result_of(window: &mut Window, edit: impl FnOnce(&mut Window)) -> Self {
        let first_new = window.app().document().free_number();
        edit(window);
        let document = window.app().controller.confirmed_document().clone();
        Self {
            document,
            first_new,
        }
    }

    pub(super) const fn document(&self) -> &Project {
        &self.document
    }

    /// То же ли получилось в другой раз.
    pub(super) fn is_like(&self, other: &Self) -> bool {
        if self.document == other.document {
            return true;
        }
        let Some(shift) = other.first_new.checked_sub(self.first_new) else {
            return other.is_like(self);
        };
        if shift == 0 {
            return false;
        }
        // Всё, что было до правки, зовётся по-прежнему, а новое — со сдвигом.
        let numbers = Renumbering {
            shift,
            known: (1..self.first_new).map(|number| (number, number)).collect(),
        };
        let own = encode(&self.document).expect("документ записывается");
        let own = decode_renumbered(&own, numbers).expect("документ читается");
        // Второй идёт той же дорогой: в файле нет того, чего не видно.
        let other = encode(&other.document).expect("документ записывается");
        own == decode(&other).expect("документ читается")
    }
}

/// Сверка видит настоящую разницу и не видит номеров.
#[test]
fn only_numbers_of_new_things_are_forgiven() {
    let mut window = Window::new();
    let title = |text: &str| EditorCommand::ConnectClip {
        spec: ClipSpec::text(
            "Title",
            text,
            TimeRange::new(seconds(0.0), seconds(2.0)).unwrap(),
        ),
    };
    let mut tried = |text| {
        let result = Numbered::result_of(&mut window, |window| {
            window.app().apply_command(title(text));
        });
        window.app().controller.undo().unwrap();
        result
    };
    let [first, again, other] = ["Anna", "Anna", "Boris"].map(&mut tried);
    assert!(first.document != again.document, "номера разные");
    assert!(first.is_like(&again) && again.is_like(&first));
    assert!(!first.is_like(&other) && !other.is_like(&again));
}
