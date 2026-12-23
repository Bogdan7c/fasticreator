//! Слова о пробе незнакомых эффектов.
use crate::effect_trial::Refusal;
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
    }
}

pub(crate) const EFFECT_IS_GONE: &str = "This effect is no longer in the library.";
