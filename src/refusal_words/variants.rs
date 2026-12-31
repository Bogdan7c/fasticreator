//! Отказы о рабочих ветках словами окна. В окне ветка зовётся вариантом: так подписано на макете.
use super::core_refusal_text;
use kernel::reasons;
use protocol::{Refusal, RefusalCode};

/// Слова к причине, если она о ветках или о прошлом. `None` — причина другая.
pub(super) fn variant_reason_text(reason: &str) -> Option<&'static str> {
    Some(match reason {
        reasons::VARIANT_NOT_FOUND => "This variant is not in the project any more.",
        reasons::VARIANT_NAME => "Give the variant a name of 1 to 128 characters.",
        reasons::VARIANT_IS_MAIN => "The main version cannot be renamed or removed.",
        reasons::VARIANT_HAS_CHILDREN => {
            "Another variant has grown from this one. Remove that one first."
        }
        reasons::VARIANT_IN_HAND => {
            "This variant is being edited right now. Finish the edit first."
        }
        reasons::TOO_MANY_VARIANTS => {
            "The project has as many variants as it may have. Remove one you do not need."
        }
        reasons::VARIANT_NUMBERS_ENDED => {
            "This project has run out of numbers for variants, so no more can be made."
        }
        reasons::VARIANT_NOT_RELATED => {
            "Changes can be taken only between a variant and the version it has grown from."
        }
        reasons::VARIANT_SAME => "This is the same variant, so there is nothing to compare.",
        reasons::VARIANT_WORK_MOVED_ON => {
            "Some of these changes have been taken already. Look at the list again."
        }
        reasons::VARIANT_UNSEEN => "Say which version of the variant you have seen.",
        reasons::VARIANT_CHANGED_SINCE => {
            "This variant has changed since you decided. Look at it again."
        }
        reasons::VARIANT_DECIDED_UNSEEN => {
            "The versions have changed since you chose between them. Look at the list again."
        }
        reasons::VARIANT_NOTHING_TO_ACCEPT => "There is nothing new to take from this variant.",
        reasons::VARIANT_PICK_NOT_CHANGED => {
            "One of the chosen changes is not in the variant any more. Look at the list again."
        }
        reasons::VARIANT_CANNOT_PART => {
            "These changes only work together with the ones you have left out. Take them too."
        }
        reasons::HISTORY_NO_SUCH_EDIT => "This change is already undone or is too old to undo.",
        reasons::REVISION_FORGOTTEN => "This version is too old, and the editor has forgotten it.",
        _ => return None,
    })
}

/// Почему работу из варианта не взяли.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "это говорит панель веток: рисуют её следующим шагом"
    )
)]
pub fn not_taken_text(refusal: &Refusal) -> &'static str {
    match refusal.code {
        RefusalCode::Conflict => {
            "Both versions have changed the same thing. Choose which one to keep."
        }
        _ => core_refusal_text(refusal),
    }
}

/// Почему сделанное другим не отменилось.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "это говорит список чужой работы: рисуют его следующим шагом"
    )
)]
pub fn not_reverted_text(refusal: &Refusal) -> &'static str {
    match refusal.code {
        RefusalCode::Conflict => {
            "Later edits have changed the same thing, so this one cannot be undone without them."
        }
        _ => core_refusal_text(refusal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Всё, чем ядро отвечает владельцу о ветках, сказано своими словами: «The editor core has refused this edit» ничего бы не
    /// объяснило.
    #[test]
    fn every_reason_about_variants_has_its_own_words() {
        // Эти причины слышит только чужая программа: владельцу у окна отказать так нечем.
        let not_for_the_owner = [
            reasons::VARIANT_NOT_YOURS,
            reasons::VARIANT_NOT_YOUR_DISPUTE,
        ];
        let known = reasons::ALL.iter().map(|reason| reason.name);
        let about = known.filter(|reason| reason.starts_with("variant."));
        let about = about.filter(|reason| !not_for_the_owner.contains(reason));
        let past = [reasons::HISTORY_NO_SUCH_EDIT, reasons::REVISION_FORGOTTEN];
        let told: Vec<_> = about
            .chain(past)
            .map(|reason| variant_reason_text(reason).unwrap_or_else(|| panic!("{reason}")))
            .collect();
        assert!(told.len() > 10);
        for (place, text) in told.iter().enumerate() {
            assert!(!told[..place].contains(text), "{text}");
        }
    }

    /// Один и тот же спор значит разное: взять можно, решив его, а отменить поверх чужого нельзя вовсе.
    #[test]
    fn a_dispute_is_told_by_what_was_asked() {
        let dispute = Refusal::new(RefusalCode::Conflict);
        let told = [
            not_taken_text(&dispute),
            not_reverted_text(&dispute),
            core_refusal_text(&dispute),
        ];
        assert!(told[0] != told[1] && told[1] != told[2] && told[0] != told[2]);
        let gone = Refusal::new(RefusalCode::NotFound).because(reasons::VARIANT_NOT_FOUND);
        assert_eq!(not_taken_text(&gone), core_refusal_text(&gone));
        assert_eq!(not_reverted_text(&gone), core_refusal_text(&gone));
        assert_eq!(
            Some(core_refusal_text(&gone)),
            variant_reason_text(reasons::VARIANT_NOT_FOUND)
        );
    }
}
