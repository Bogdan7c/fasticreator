//! Слова об эффектах: кто их получил, проба незнакомых и версии из библиотеки.
use crate::effect_trial::Refusal;
use crate::model::{effects::EffectTarget, project::SkipReason};
use effect_catalog::Effect;
use std::time::Duration;

pub(crate) const EFFECT_IS_CHECKED: &str = "Checking this effect. It appears when it is ready.";

pub(crate) fn refusal_text(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Broken { file, .. } => {
            format!("This effect is not shown: there is a mistake in {file}.")
        }
        Refusal::Interrupted => {
            "This effect is switched off: it stopped the graphics card, or its check was cut short."
                .to_owned()
        }
        Refusal::NotStarted(reason) => {
            format!("This effect is not shown: it could not be checked ({reason}).")
        }
        Refusal::Stopped => "This effect is not shown: its check was stopped.".to_owned(),
    }
}

/// Что именно не так в коде эффекта. `None` — дело не в нём.
pub(crate) fn refusal_details(refusal: &Refusal) -> Option<String> {
    let Refusal::Broken { line, reason, .. } = refusal else {
        return None;
    };
    Some(match line {
        Some(line) => format!("line {line}: {reason}"),
        None => reason.clone(),
    })
}

pub(crate) fn heavy_effect_text(frame: Duration) -> String {
    let milliseconds = frame.as_secs_f64() * 1e3;
    format!("Heavy effect: about {milliseconds:.0} ms per frame. Playback may skip frames.")
}

/// Одно сообщение на все отказы сразу. `None` — отказов нет.
pub(crate) fn refused_effects_text(mut names: Vec<&str>) -> Option<String> {
    names.sort_unstable();
    names.dedup();
    match names[..] {
        [] => None,
        [name] => Some(format!("{name} is not shown. Select its clip to see why.")),
        _ => Some(format!(
            "These effects are not shown: {}. Select their clips to see why.",
            names.join(", ")
        )),
    }
}

/// `None` — все эффекты проекта на месте.
pub(crate) fn missing_effects_text(missing: &[String]) -> Option<String> {
    match missing {
        [] => None,
        [one] => Some(format!(
            "The effect “{one}” is not installed. Its settings are kept, but it is not shown."
        )),
        many => Some(format!(
            "{} effects are not installed: {}. Their settings are kept, but they are not shown.",
            many.len(),
            many.join(", ")
        )),
    }
}

/// Почему эффект из папки не попал в библиотеку.
pub(crate) fn own_refusal_text(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Broken { file, .. } => {
            let details = refusal_details(refusal).unwrap_or_default();
            format!("{file}: {details}")
        }
        Refusal::Interrupted => {
            "It stopped the graphics card, or its check was cut short.".to_owned()
        }
        Refusal::NotStarted(reason) => format!("It could not be checked: {reason}."),
        Refusal::Stopped => "Its check was stopped.".to_owned(),
    }
}

/// Файл убрали из папки, пока плитку несли.
pub(crate) const LUT_IS_GONE: &str = "This LUT is no longer in the folder.";
pub(crate) const EFFECT_IS_GONE: &str = "This effect is no longer in the library.";

pub(crate) const NO_EFFECTS_FOLDER: &str = "There is no home folder to keep effects in.";
pub(crate) const OTHER_VERSION: &str = "The library has a different version of this effect.";

/// Что изменится, если взять из библиотеки версию `next`.
pub(crate) fn version_changes_text(now: &Effect, next: &Effect) -> String {
    let changes = now.changes_to(next);
    let mut lines = Vec::new();
    if now.version() != next.version() {
        // Номер ставит автор, и его может не быть у любой из версий.
        let number = |effect: &Effect| effect.version().unwrap_or("without a number").to_owned();
        lines.push(format!("Version: {} → {}", number(now), number(next)));
    }
    if changes.draws_differently {
        lines.push("It draws the picture differently.".to_owned());
    }
    for (title, knobs) in [
        ("New settings", changes.added),
        ("Settings that no longer work", changes.removed),
        ("Settings with other limits or defaults", changes.retuned),
    ] {
        if !knobs.is_empty() {
            let names: Vec<_> = knobs.iter().map(|knob| knob.name()).collect();
            lines.push(format!("{title}: {}", names.join(", ")));
        }
    }
    if lines.is_empty() {
        lines.push("Only its description has changed.".to_owned());
    }
    lines.join("\n")
}

/// Почему эффект не получил никто. `skipped` пуст, когда речь об одном клипе или о пустом выделении.
pub(crate) fn no_receiver_text(
    is_nothing_chosen: bool,
    target: EffectTarget,
    skipped: &[SkipReason],
) -> String {
    if let Some(text) = skipped_text(0, skipped) {
        return text;
    }
    match (is_nothing_chosen, target) {
        (true, _) => "Select a clip first.",
        (false, EffectTarget::Picture) => "This clip has no picture.",
        (false, EffectTarget::Sound) => "This clip has no sound.",
    }
    .to_owned()
}

/// Что сказать, когда положили не всем выделенным: сколько получило, сколько нет и почему. `None` — получили все.
pub(crate) fn skipped_text(added: usize, skipped: &[SkipReason]) -> Option<String> {
    if skipped.is_empty() {
        return None;
    }
    let mut told = vec![match added {
        0 => "Nothing was added.".to_owned(),
        1 => "Added to 1 clip.".to_owned(),
        _ => format!("Added to {added} clips."),
    }];
    let reasons = [
        SkipReason::LockedTrack,
        SkipReason::MissingFile,
        SkipReason::NoPicture,
        SkipReason::NoSound,
        SkipReason::NotAlike,
        SkipReason::Unfit,
        SkipReason::EdgeTaken,
    ];
    for reason in reasons {
        let count = skipped.iter().filter(|skip| **skip == reason).count();
        let (one, many) = match reason {
            SkipReason::LockedTrack => ("is on a locked track", "are on locked tracks"),
            SkipReason::MissingFile => ("has a missing file", "have missing files"),
            SkipReason::NoPicture => ("has no picture", "have no picture"),
            SkipReason::NoSound => ("has no sound", "have no sound"),
            SkipReason::NotAlike => (
                "does not match the copied clip",
                "do not match the copied clip",
            ),
            SkipReason::Unfit => ("cannot take it", "cannot take it"),
            SkipReason::EdgeTaken => (
                "already has a transition there",
                "already have a transition there",
            ),
        };
        match count {
            0 => {}
            1 => told.push(format!("1 {one}.")),
            _ => told.push(format!("{count} {many}.")),
        }
    }
    Some(told.join(" "))
}
