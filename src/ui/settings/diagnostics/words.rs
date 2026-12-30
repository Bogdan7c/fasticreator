//! Слова страницы: происшествия, причины и состояние записи по-английски и без жаргона.

use crate::{
    black_box::{
        Broken, Cause, DiskState, Happening, Incident, IncidentState, ReportRefusal, Status, Step,
        words::{is_personal, piece, sensitivity, why_missing},
    },
    ui::settings::storage::size_text,
};
use recorder::{Item, Missing, PinRefused, Size, Total};
use std::{
    io,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) const ABOUT: &str = "The editor remembers its last minutes: which frames were late, what the \
     computer was busy with, what failed. Names, texts and pictures are not recorded. Nothing leaves this \
     computer.";

pub(super) const NOTHING_WRONG: &str = "Nothing has gone wrong since the editor started.";

/// Промежуток так, как его читают: миллисекунды, секунды.
fn length_text(length: Duration) -> String {
    if length < Duration::from_secs(1) {
        format!("{} ms", length.as_millis())
    } else {
        format!("{:.1} s", length.as_secs_f64())
    }
}

fn ago_text(ago: Duration) -> String {
    let minutes = ago.as_secs() / 60;
    match minutes {
        0 => "Just now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        _ => format!("{} h {} min ago", minutes / 60, minutes % 60),
    }
}

pub(super) fn title(happening: Happening) -> String {
    match happening {
        Happening::Stumble { by: Some(by) } => {
            format!("Playback stumbled for {}", length_text(by))
        }
        Happening::Stumble { by: None } => "Playback stumbled".to_owned(),
        Happening::LateFrame { by: Some(by) } => {
            format!("A frame came {} late", length_text(by))
        }
        Happening::LateFrame { by: None } => "A frame came late".to_owned(),
        Happening::PictureBehindSound { by: Some(by) } => {
            format!("The picture fell {} behind the sound", length_text(by))
        }
        Happening::PictureBehindSound { by: None } => {
            "The picture and the sound drifted apart".to_owned()
        }
        Happening::VideoCardLost => "The video card stopped responding".to_owned(),
        Happening::SoundCardLost { .. } => "The sound card disappeared".to_owned(),
        Happening::FrameFailed => "A frame could not be drawn".to_owned(),
        Happening::ExportFailed => "An export failed".to_owned(),
        Happening::CardRefused => "The video card refused some work".to_owned(),
        Happening::MemoryRanOut => "The video card ran out of memory".to_owned(),
        Happening::SomethingFailed => "Something failed".to_owned(),
        Happening::DeviceLost => "A device stopped responding".to_owned(),
        Happening::AskedByPerson => "You kept this moment".to_owned(),
    }
}

fn step_text(step: Step) -> &'static str {
    match step {
        Step::Drawing => "The video card took long to draw it",
        Step::CardBusy => "The video card was busy with other work",
        Step::NewEffect => "The video card was preparing a new effect",
        Step::ReadingFile => "Reading the video file took long",
        Step::OpeningFile => "A file took long to open",
        Step::TakingPicture => "Handing the picture to the video card took long",
        Step::Processor => "The processor took long to prepare it",
        Step::WindowAway => "The window did not come for it in time",
        Step::PictureThreadAway => "The editor was busy with something else",
        Step::Sound => "Preparing the sound took long",
        Step::Export => "The export took long",
        Step::FrameTookLong => "Drawing the next frame took long",
        Step::SoundStopped => "The sound ran out and the picture waited for it",
        Step::EditorStood => "The whole editor stood still: window and sound stopped together",
        Step::Other => "One step of the work took unusually long",
    }
}

fn cause_text(cause: Cause) -> Option<String> {
    match cause {
        Cause::Step {
            step,
            is_certain: true,
        } => Some(step_text(step).to_owned()),
        Cause::Step {
            step,
            is_certain: false,
        } => {
            let mut letters = step_text(step).chars();
            let first = letters.next()?.to_ascii_lowercase();
            Some(format!("Most likely {first}{}", letters.as_str()))
        }
        Cause::NoSingleStep => Some("No single step explains the delay".to_owned()),
        Cause::NeedsTimings => Some("Choose \u{201c}With timings\u{201d} to see why".to_owned()),
        Cause::NotSought => None,
    }
}

/// Вторая строка происшествия: когда, из-за чего и что ещё о нём известно.
pub(super) fn details(incident: &Incident) -> String {
    let mut parts = vec![ago_text(incident.ago)];
    parts.extend(cause_text(incident.cause));
    // Свёрнутое окно не спрашивает кадров, и отличить это от занятой программы нечем: говорим прямо.
    if matches!(incident.happening, Happening::Stumble { .. })
        && matches!(
            incident.cause,
            Cause::Step {
                step: Step::WindowAway,
                ..
            }
        )
    {
        parts.push("A hidden or minimized window looks the same".to_owned());
    }
    if let Happening::SoundCardLost {
        returned_after: Some(after),
    } = incident.happening
    {
        parts.push(format!("The sound came back {} later", length_text(after)));
    }
    if incident.repeats > 0 {
        parts.push(format!("And {} more like it", incident.repeats));
    }
    match incident.state {
        IncidentState::StillRecording => parts.push("Still recording what happens next".to_owned()),
        IncidentState::OnDiskOnly => parts.push("Kept on disk only".to_owned()),
        IncidentState::Ready => {}
    }
    if incident.has_gaps {
        parts.push("Part of the time around it was not kept".to_owned());
    }
    parts.join(" \u{b7} ")
}

/// Рассказ для отчёта: что случилось, когда и почему. Читают его без редактора.
pub(crate) fn report_story(incident: &Incident, saved: SystemTime) -> String {
    let happened = saved.checked_sub(incident.ago).unwrap_or(saved);
    let mut lines = vec![
        format!("What happened: {}", title(incident.happening)),
        format!(
            "When: {}, {} before this report was saved",
            utc_text(happened),
            span_text(incident.ago)
        ),
    ];
    let cause = cause_text(incident.cause);
    let cause = cause.unwrap_or_else(|| "The records do not name a cause".to_owned());
    lines.push(format!("Why: {cause}"));
    if incident.repeats > 0 {
        lines.push(format!(
            "It happened {} more times nearby",
            incident.repeats
        ));
    }
    if incident.has_gaps {
        lines.push("Part of the time around it was not kept".to_owned());
    }
    lines.join("\n")
}

/// Сколько прошло, без «назад»: секунды, пока меньше минуты, дальше минуты.
fn span_text(span: Duration) -> String {
    let seconds = span.as_secs();
    match seconds {
        0..60 => format!("{seconds} s"),
        _ => format!("{} min", seconds / 60),
    }
}

/// «2026-12-28 14:03:07 UTC». Местного пояса стандартная библиотека не знает, а крейта времени ради одной строки
/// отчёта не берут.
fn utc_text(time: SystemTime) -> String {
    const DAY: u64 = 24 * 60 * 60;
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (days, rest) = (seconds / DAY, seconds % DAY);
    let (year, month, day) = date_of(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Дата по числу дней от 1970-01-01 (алгоритм `civil_from_days` Говарда Хиннанта): годы считают с марта, тогда
/// високосный день оказывается последним.
fn date_of(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let era = days / 146_097;
    let of_era = days - era * 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let from_march = (5 * of_year + 2) / 153;
    let day = of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// Сколько помнит память и чего это стоит.
pub(super) fn memory(status: &Status) -> String {
    let memory = &status.memory;
    if !memory.is_on {
        return "Nothing is kept in memory.".to_owned();
    }
    let cost = size_text(memory.rings_bytes);
    match memory.remembers_ms {
        // Ещё ничего не вытеснено: помнится всё с запуска.
        None => format!("Remembers everything since the editor started. Uses {cost} of memory."),
        Some(milliseconds) => {
            let seconds = milliseconds / 1000;
            let length = match seconds {
                0..90 => format!("{seconds} seconds"),
                _ => format!("{} minutes", (seconds + 30) / 60),
            };
            format!("Remembers the last {length}. Uses {cost} of memory.")
        }
    }
}

pub(super) fn disk_promise(megabytes: u32, days: Option<u64>) -> String {
    let kept = match days {
        Some(1) => ", for 1 day".to_owned(),
        Some(days) => format!(", for {days} days"),
        None => String::new(),
    };
    format!("Survives a crash of the editor. Up to {megabytes} MB{kept}.")
}

/// Как идёт запись на диск.
pub(super) fn disk_state(status: &Status) -> String {
    let disk = &status.disk;
    let used = size_text(disk.used_bytes);
    let failure = || {
        let reason = disk.last_failure.as_deref();
        reason.map_or_else(String::new, |reason| format!(" ({reason})"))
    };
    match disk.state {
        DiskState::Off => "Starting\u{2026}".to_owned(),
        DiskState::NoFolder => "There is no folder to write to. Choose one.".to_owned(),
        DiskState::Writing if disk.used_bytes == 0 => "Writing.".to_owned(),
        DiskState::Writing => format!("Writing. {used} used."),
        DiskState::Behind => "The disk is slow: some records are skipped.".to_owned(),
        DiskState::QuotaHeld => {
            "The space is taken by kept moments. Forget some or allow more.".to_owned()
        }
        DiskState::FolderBusy => {
            "Another copy of the editor is writing to this folder. Waiting for it.".to_owned()
        }
        DiskState::StorageFull => "The disk is full. Nothing is written.".to_owned(),
        DiskState::Failed => format!("Writing to the folder failed{}. Trying again.", failure()),
        DiskState::Finished => "Writing has stopped.".to_owned(),
    }
}

/// Чего в записях не хватает и что ждёт своего часа.
pub(super) fn notes(status: &Status, waits_for_restart: bool, was_corrected: bool) -> Vec<String> {
    let mut notes = Vec::new();
    if status.memory.unplaced > 0 {
        notes.push("Some records were not kept: too much was happening at once.".to_owned());
    }
    if status.disk.skipped_records > 0 {
        notes.push("Some records did not reach the disk.".to_owned());
    }
    if status.refused_fragments > 0 && status.last_refusal != Some(PinRefused::RecordingIsOff) {
        notes.push(format!(
            "{} problems were not kept: there is no room. Forget some of the list.",
            status.refused_fragments
        ));
    }
    if waits_for_restart {
        notes.push("Some changes take effect after a restart.".to_owned());
    }
    if was_corrected {
        notes.push("Some numbers in the settings file were out of range.".to_owned());
    }
    notes
}

pub(super) fn broken(reason: &Broken) -> String {
    let why = match reason {
        Broken::MemoryTooSmall => "the memory set aside for it is too small".to_owned(),
        Broken::JournalTaken => "something else is already recording".to_owned(),
        Broken::System(error) => error.clone(),
    };
    format!("The editor cannot remember anything this time: {why}.")
}

pub(crate) fn pin_refusal(refusal: PinRefused) -> String {
    let why = match refusal {
        PinRefused::MemoryIsPinned | PinRefused::TooManyFragments => {
            "there is no room. Forget something in the list first"
        }
        PinRefused::NoMemory => "the computer has no memory to spare",
        PinRefused::RecordingIsOff => "nothing is being recorded",
    };
    format!("Nothing was kept: {why}.")
}

pub(crate) fn report_saved(path: &Path) -> String {
    format!("Report saved to {}", path.display())
}

pub(crate) fn report_refusal(refusal: &ReportRefusal) -> String {
    let why = match refusal {
        ReportRefusal::TargetIsTaken => "something is already there. Choose a new name.".to_owned(),
        ReportRefusal::Unavailable(_) => "this moment is no longer kept.".to_owned(),
        ReportRefusal::TooLarge { limit_bytes } => format!(
            "it is larger than the allowed {}. Leave something out.",
            size_text(*limit_bytes)
        ),
        ReportRefusal::Failed(reason) => reason.clone(),
    };
    format!("The report was not saved: {why}")
}

pub(super) const REPORT_PROMISE: &str = "Nothing is sent anywhere: the report is a folder you give to someone yourself. \
     Whatever shows your work stays out until you tick it.";

/// Подпись куска. У сведений и записей своей нет: её даёт вид.
pub(super) fn item_title(item: &Item) -> String {
    if item.title == item.kind.name() {
        piece(item.kind).to_owned()
    } else {
        item.title.clone()
    }
}

/// Сколько кусок займёт и что в нём видно.
pub(super) fn item_note(item: &Item) -> String {
    let size = match item.size {
        Size::Exactly(bytes) => size_text(bytes),
        Size::AtMost(bytes) => format!("up to {}", size_text(bytes)),
        Size::Unknown => "size not known".to_owned(),
    };
    let personal = item.sensitivity.iter().filter(|own| is_personal(**own));
    let personal: Vec<_> = personal.map(|own| sensitivity(*own)).collect();
    if personal.is_empty() {
        return size;
    }
    format!("{size} \u{b7} shows {}", personal.join(", "))
}

pub(super) fn missing(missing: &Missing) -> String {
    format!("{}: {}", piece(missing.kind), why_missing(missing.why))
}

pub(super) fn report_size(total: Total, limit_bytes: u64) -> String {
    let more = if total.unmeasured > 0 {
        " and something not measured yet"
    } else {
        ""
    };
    let (size, limit) = (size_text(total.bytes), size_text(limit_bytes));
    format!("{size}{more}. A report may take up to {limit}.")
}

pub(crate) fn folder_not_opened(error: &io::Error) -> String {
    format!("Could not open the folder: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_the_moment_by_the_calendar() {
        let at = |seconds| utc_text(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(at(951_827_696), "2000-02-29 12:34:56 UTC");
        assert_eq!(at(1_798_408_242), "2026-12-27 21:50:42 UTC");
        assert_eq!(at(4_102_444_799), "2099-12-31 23:59:59 UTC");
    }
}
