//! Слова отчёта для человека: одни и те же на странице, в самом отчёте и у команды, которая отчёт проверяет.
use recorder::{Conclusion, Limit, PieceKind, Sensitivity, WhyMissing};
use trace::{Level, Subsystem};

/// Что за кусок.
pub const fn piece(kind: PieceKind) -> &'static str {
    match kind {
        PieceKind::Build => "Version of the editor and its libraries",
        PieceKind::System => "Operating system and processor",
        PieceKind::Driver => "Video card and driver",
        PieceKind::Tools => "Other tools",
        PieceKind::Document => "Your project as it was at that moment",
        PieceKind::Outline => "Structure of the project, without names, texts, drawings and paths",
        PieceKind::Settings => "Settings",
        PieceKind::Seeds => "Seeds of random motion",
        PieceKind::Inputs => "Source files: kind, size and whether they were in place",
        PieceKind::Records => "What the editor recorded",
        PieceKind::Causes => "What led to what",
        PieceKind::Frame => "Captured picture",
        PieceKind::Buffer => "Captured numbers",
        PieceKind::Sound => "Captured sound",
        PieceKind::Log => "Summary in plain words",
    }
}

/// Какая часть редактора пишет.
pub const fn subsystem(part: Subsystem) -> &'static str {
    match part {
        Subsystem::Interface => "Window",
        Subsystem::Commands => "Changes and requests",
        Subsystem::Timeline => "Timeline",
        Subsystem::Files => "Project files",
        Subsystem::Decoding => "Reading video and sound",
        Subsystem::Playback => "Playback",
        Subsystem::Sound => "Sound",
        Subsystem::Synchronization => "Picture and sound together",
        Subsystem::Memory => "Video memory",
        Subsystem::Card => "Video card",
        Subsystem::Color => "Color",
        Subsystem::Physics => "Physics",
        Subsystem::Networks => "Neural networks",
        Subsystem::Cache => "Finished results kept for later",
        Subsystem::Jobs => "Background work",
        Subsystem::Export => "Export",
        Subsystem::Tools => "Helper programs",
        Subsystem::Clients => "Connected programs",
    }
}

/// Насколько подробно она пишет.
pub const fn level(level: Level) -> &'static str {
    match level {
        Level::Off => "Nothing",
        Level::Events => "Events",
        Level::Telemetry => "With timings",
        Level::FrameSnapshot => "Every frame",
        Level::Trace => "Everything",
    }
}

/// Что из куска узнает чужой человек.
pub const fn sensitivity(what: Sensitivity) -> &'static str {
    match what {
        Sensitivity::Technical => "technical numbers",
        Sensitivity::SystemDetails => "details of this computer",
        Sensitivity::Settings => "your settings",
        Sensitivity::FilePaths => "names and places of your files",
        Sensitivity::ProjectText => "names and texts of the project",
        Sensitivity::SourceMedia => "your source files",
        Sensitivity::Picture => "pictures from the project",
        Sensitivity::Sound => "sound from the project",
        Sensitivity::ResourceContents => "contents of video memory",
        Sensitivity::FreeText => "text of any kind",
        Sensitivity::Fingerprints => {
            "fingerprints of your source files: whoever has the same file can recognize it"
        }
    }
}

/// Видно ли в таком куске что-то о человеке или его работе. Об этом страница предупреждает рядом с галочкой, а программе такого не дают
/// вовсе.
pub const fn is_personal(what: Sensitivity) -> bool {
    !matches!(
        what,
        Sensitivity::Technical | Sensitivity::SystemDetails | Sensitivity::Settings
    )
}

pub const fn why_missing(why: WhyMissing) -> &'static str {
    match why {
        WhyMissing::NotProvided => "the editor did not have it",
        WhyMissing::NotCaptured => "capture was off",
        WhyMissing::NotRecorded => "it was not recorded",
        WhyMissing::NoAccess => "it could not be read",
        WhyMissing::Failed => "it could not be prepared",
        WhyMissing::NotSupported => "this system does not tell it",
    }
}

/// Чего по отчёту сказать нельзя.
pub fn limit(limit: &Limit) -> String {
    let cannot = match limit.conclusion {
        Conclusion::SomethingDidNotHappen => {
            "That something did not happen: part of the records is missing"
        }
        Conclusion::TheCause => "The cause for certain: timings were off or some records are lost",
        Conclusion::CardAgainstProcessor => {
            "The exact order of work on the video card and the processor"
        }
        Conclusion::SamePicture => "Draw exactly the same picture again",
        Conclusion::WhatWasOnScreen => "What was on the screen",
        Conclusion::WhatWasHeard => "What was heard",
        Conclusion::PlaceInCode => "The place in the code",
        Conclusion::DriverFault => "Whether the driver is to blame",
        Conclusion::SameRace => {
            "Repeat a race between threads or a failure of the video card: records never allow that"
        }
    };
    if limit.lacking.is_empty() {
        return cannot.to_owned();
    }
    let lacking: Vec<_> = limit.lacking.iter().map(|kind| short(*kind)).collect();
    format!("{cannot} (not here: {})", lacking.join(", "))
}

/// Тот же кусок одним-двумя словами: для перечисления внутри фразы.
const fn short(kind: PieceKind) -> &'static str {
    match kind {
        PieceKind::Build => "version",
        PieceKind::System => "system",
        PieceKind::Driver => "driver",
        PieceKind::Tools => "tools",
        PieceKind::Document => "project",
        PieceKind::Outline => "structure",
        PieceKind::Settings => "settings",
        PieceKind::Seeds => "seeds",
        PieceKind::Inputs => "source files",
        PieceKind::Records => "records",
        PieceKind::Causes => "causes",
        PieceKind::Frame => "picture",
        PieceKind::Buffer => "numbers",
        PieceKind::Sound => "sound",
        PieceKind::Log => "summary",
    }
}
