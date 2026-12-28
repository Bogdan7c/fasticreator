//! Отказы ядра словами окна. Причин у ядра десятки, но владельцу у своего окна отвечают лишь немногие: остальные говорят о
//! правах, связи и ключах чужих клиентов.
use super::{command_error_text, variants::variant_reason_text};
use kernel::{Refused, reasons};
use protocol::{Refusal, RefusalCode};

/// Правка опоздала: другой клиент успел изменить то же самое.
const SOMEONE_WAS_FASTER: &str = "Someone else has just changed the same thing. Try again.";

/// Почему правка окна не прошла.
pub fn refused_text(refused: &Refused) -> String {
    match refused {
        Refused::ByDocument(error) => command_error_text(error),
        Refused::Conflict(_) => SOMEONE_WAS_FASTER.to_owned(),
        Refused::ByKernel(refusal) => core_refusal_text(refusal).to_owned(),
    }
}

pub fn core_refusal_text(refusal: &Refusal) -> &'static str {
    let reason = refusal.reason.as_deref();
    if let Some(text) = reason.and_then(variant_reason_text) {
        return text;
    }
    match reason {
        Some(operations::reasons::GESTURE_OPEN) => {
            "Release the pointer and finish the current edit first."
        }
        Some(reasons::DOCUMENT_MOVES_ON) => {
            "Other programs are changing the project too fast. Try again."
        }
        Some(reasons::SESSION_DAMAGED) => {
            "The editor core has failed, so editing is off. Save the project under a new name and open it again."
        }
        Some(reasons::CRASHED) => "This edit has failed inside the editor. The project is intact.",
        Some(reasons::VARIANT_NOT_FOUND) => "This variant is already gone.",
        Some(reasons::VARIANT_NAME) => "A name is 1 to 128 characters long.",
        Some(reasons::TOO_MANY_VARIANTS) => {
            "The project has as many variants as the settings allow. Remove one you no longer need."
        }
        Some(reasons::VARIANT_HAS_CHILDREN) => {
            "Another variant grew from this one. Remove that one first."
        }
        Some(reasons::VARIANT_IN_HAND) => {
            "Something is being dragged in this variant. Finish that first."
        }
        Some(
            reasons::VARIANT_WORK_MOVED_ON
            | reasons::VARIANT_PICK_NOT_CHANGED
            | reasons::REVISION_FORGOTTEN,
        ) => "The variant has changed meanwhile. Look at the list again.",
        Some(reasons::VARIANT_NOTHING_TO_ACCEPT) => "There is nothing left to take.",
        Some(reasons::HISTORY_NO_SUCH_EDIT) => "This change is already undone or too old to undo.",
        _ => match refusal.code {
            RefusalCode::Conflict => SOMEONE_WAS_FASTER,
            RefusalCode::Busy | RefusalCode::NotReady => "The project is busy. Try again.",
            _ => "The editor core has refused this edit.",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_refusal_the_window_can_meet_has_its_own_words() {
        let told = [
            operations::reasons::GESTURE_OPEN,
            reasons::DOCUMENT_MOVES_ON,
            reasons::SESSION_DAMAGED,
            reasons::CRASHED,
            reasons::VARIANT_NOT_FOUND,
            reasons::VARIANT_NAME,
            reasons::TOO_MANY_VARIANTS,
            reasons::VARIANT_HAS_CHILDREN,
            reasons::VARIANT_IN_HAND,
            reasons::VARIANT_WORK_MOVED_ON,
            reasons::VARIANT_NOTHING_TO_ACCEPT,
            reasons::HISTORY_NO_SUCH_EDIT,
        ]
        .map(|reason| core_refusal_text(&Refusal::new(RefusalCode::Failed).because(reason)));
        let unknown = core_refusal_text(&Refusal::new(RefusalCode::Failed));
        for (place, text) in told.iter().enumerate() {
            assert_ne!(*text, unknown);
            assert!(!told[..place].contains(text), "{text}");
        }
    }
}
