//! Слова о чужих программах: что им можно, чего они просят и что сделали.
use crate::session::door::{Deed, GateView, What};
use channel::Why;
use protocol::{Question, Right, ShelfName};
use std::time::{Duration, SystemTime};

pub const ABOUT: &str =
    "Other programs can work in your project next to you. You decide what each one may do.";
pub const SECRET_ONCE: &str =
    "Give these two lines to the program. The secret is shown only once: copy it now.";
pub const CUSTOM: &str = "Its rights were made by hand. Choosing a step replaces them.";
pub const NO_FOLDERS: &str = "No folder: it cannot read or write files on your disk.";
pub const SEE_SETTINGS: &str = "See the editor settings";
pub const CHANGE_SETTINGS: &str = "Change the editor settings";
pub const ABOUT_SETTINGS: &str =
    "Theme, playback, noise and the like. Connections, autosave and disk space stay yours.";
pub const CHANGE_SHELVES: &str = "Change your presets";
pub const OWN_EFFECTS: &str = "Bring its own effects";
pub const ABOUT_SHELVES: &str = "Presets, curves, title styles, templates, LUTs and fonts are shared by all your projects. \
     A removed preset, curve or style is gone for good.";
pub const NOBODY: &str = "Nothing is connected yet.";

/// Чего просят у владельца, после имени программы.
pub fn wish(question: &Question) -> String {
    let what = match question.right {
        Right::ReadProject => "wants to see the project",
        Right::ReadContent => "wants to read your texts and file names",
        Right::ReadFrames => "wants to see frames of your video",
        Right::ReadSound => "wants to hear your sound",
        Right::ReadSources => "wants to copy your original files",
        Right::ReadSettings => "wants to see the editor settings",
        Right::ReadTelemetry | Right::ReadDeep => "wants to see how the editor works inside",
        Right::EditOwnVariant | Right::EditDirectly | Right::Merge => "wants to change the project",
        Right::SaveProject => "wants to save the project",
        Right::Export => "wants to export a video",
        Right::ControlPlayback => "wants to control playback",
        Right::ChangeSettings => "wants to change the editor settings",
        Right::ChangeShelves => "wants to change your presets, styles or templates",
        Right::Engineering => "wants to test and measure the editor",
        Right::CompileShaders => "wants to add its own effect",
        Right::ReadFiles => "wants to read a file",
        Right::WriteFiles => "wants to write a file",
        Right::Network => "wants to use the network",
        Right::Microphone => "wants to use the microphone",
        Right::RunPrograms => "wants to run another program",
        _ => "asks for permission",
    };
    match &question.path {
        Some(path) => format!("{what}: {path}"),
        None => what.to_owned(),
    }
}

pub fn deed(deed: &Deed, now: SystemTime) -> String {
    let what = match &deed.what {
        What::Edited { label, objects, .. } => match objects {
            0 | 1 => label.clone(),
            _ => format!("{label} · {objects} objects"),
        },
        What::SteppedBack { .. } => "Took back its own change".to_owned(),
        What::Acted { action, shelf } => {
            acted(action, *shelf).unwrap_or_else(|| "Used the editor".to_owned())
        }
    };
    let past = now.duration_since(deed.at).unwrap_or_default();
    format!("Last: {what} · {}", ago(past))
}

/// Действие словами. `None` — их ещё не придумали: имени из языка сообщений человеку не показывают, и о таком действии напоминает
/// проверка `every_action_has_words_for_the_person`.
pub fn acted(action: &str, shelf: Option<ShelfName>) -> Option<String> {
    let thing = shelf.map_or("something of yours", thing);
    Some(match action {
        "project.save" | "project.save_as" => "Saved the project".to_owned(),
        "project.open" => "Opened a project".to_owned(),
        "project.new" => "Started a new project".to_owned(),
        "export.video" => "Started a video export".to_owned(),
        "job.cancel" => "Stopped its own work".to_owned(),
        "settings.set" => "Changed the editor settings".to_owned(),
        "settings.reset" => "Reset some editor settings".to_owned(),
        "shelf.put" => format!("Saved {thing}"),
        "shelf.rename" => format!("Renamed {thing}"),
        "shelf.remove" => format!("Removed {thing}"),
        "shelf.import" => format!("Added {thing}"),
        "shelf.export" => format!("Copied {thing} to a folder"),
        _ => return None,
    })
}

/// Вещь с этой полки, какой её зовут в окне.
const fn thing(shelf: ShelfName) -> &'static str {
    match shelf {
        ShelfName::EffectPresets => "a preset",
        ShelfName::Curves => "a curve",
        ShelfName::TitleStyles => "a title style",
        ShelfName::Effects => "an effect",
        ShelfName::Luts => "a LUT",
        ShelfName::Templates => "a template",
        ShelfName::Fonts => "a font",
        _ => "something of yours",
    }
}

pub fn ago(past: Duration) -> String {
    let minutes = past.as_secs() / 60;
    match minutes {
        0 => "just now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// Сколько права ещё действуют.
pub fn left(until: u64, now: u64) -> String {
    match until.saturating_sub(now) / 60 {
        0 if until <= now => "over".to_owned(),
        0 => "less than a minute left".to_owned(),
        minutes @ 1..60 => format!("{minutes} min left"),
        minutes @ 60..1440 => format!("{} h left", minutes / 60),
        minutes => format!("{} days left", minutes / 1440),
    }
}

pub fn gate(gate: &GateView, closed: &str) -> String {
    match gate {
        GateView::Off => closed.to_owned(),
        GateView::Open(address) => format!("Open at {address}"),
        GateView::Failed(why) => format!("Not open: {why}"),
    }
}

pub const fn turned_away(why: Why) -> &'static str {
    match why {
        Why::NotAdmitted => "Wrong name or secret",
        Why::ForeignPage => "This page is not on any list",
        Why::ForeignHost => "A site pretended to be this computer",
        Why::NotOurs => "Not a program for this editor",
        Why::Late => "Did not introduce itself in time",
        Why::Malformed => "Sent something unreadable",
        Why::Crowded => "Too many programs at once",
        Why::ForeignUser => "Another user of this computer",
        Why::RefusedByKernel => "Speaks another version",
    }
}

/// Право, в котором отказали, словами просьбы: по ним человек решает, не дать ли его.
pub fn refused(times: u64) -> String {
    match times {
        1 => "1 request refused".to_owned(),
        _ => format!("{times} requests refused"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_right_is_asked_for_in_its_own_words() {
        let told = |right: &Right| {
            let question: Question = serde_json::from_value(serde_json::json!({
                "id": 1, "client": 1, "right": right, "expires_in_ms": 1000,
            }))
            .unwrap();
            wish(&question)
        };
        for right in Right::ALL {
            assert_ne!(told(right), "asks for permission", "{right:?}");
        }
    }

    #[test]
    fn time_is_told_in_the_largest_whole_measure() {
        assert_eq!(ago(Duration::from_secs(59)), "just now");
        assert_eq!(ago(Duration::from_secs(60)), "1 min ago");
        assert_eq!(ago(Duration::from_secs(7_300)), "2 h ago");
        assert_eq!(left(100, 200), "over");
        assert_eq!(left(230, 200), "less than a minute left");
        assert_eq!(left(200 + 86_400 * 3, 200), "3 days left");
    }
}
