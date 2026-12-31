//! Слова страницы: происшествия, причины и состояние записи по-английски и без жаргона.

use super::recording::Unit;
use crate::{
    black_box::{
        Broken, CaptureRefusal, CaptureStatus, Cause, DiskState, Happening, Incident,
        IncidentState, ReportRefusal, Status, Step, TakenFrom,
        words::{is_personal, piece, sensitivity, why_missing},
    },
    state::format_timecode,
    ui::settings::storage::size_text,
};
use recorder::{
    CapturePoint, Item, KeptBefore, Metric, Missing, PinRefused, Size, Total, TriggerKind,
    Unavailable, WhyUnavailable,
};
use std::{
    io,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) const ABOUT: &str = "The editor remembers its last minutes: which frames were late, what the \
     computer was busy with, what failed. Names, texts and pictures are not recorded. Nothing leaves this \
     computer.";

/// С этого размера [`size_text`] называет число, а не «меньше чем».
const SMALLEST_SHOWN: u64 = 100_000;

pub(super) const NOTHING_WRONG: &str = "Nothing has gone wrong since the editor started.";
const UNMARKED: &str = "It could not be protected on the disk and will be gone after a restart";
pub(super) const EARLIER: &str = "Kept before the editor was restarted";

/// Что известно о моменте, сбережённом в прошлый запуск.
pub(super) fn earlier(own: &KeptBefore, now: SystemTime) -> String {
    let when = own.fired_unix_ms.and_then(|at| u64::try_from(at).ok());
    let when = when.map(|at| {
        let happened = UNIX_EPOCH + Duration::from_millis(at);
        // Часы компьютера могли и перевести назад: тогда это «только что».
        ago_text(now.duration_since(happened).unwrap_or_default())
    });
    let mut parts = vec![when.unwrap_or_else(|| "The mark is damaged".to_owned())];
    parts.extend(own.kind.map(|kind| title(Happening::of(kind))));
    parts.push("Its records stay on the disk until you forget it".to_owned());
    parts.join(" \u{b7} ")
}

/// Промежуток так, как его читают: миллисекунды, секунды.
pub(super) fn length_text(length: Duration) -> String {
    if length < Duration::from_millis(10) {
        // Звенья одной правки идут вплотную: без долей они все стояли бы на нуле.
        format!("{:.1} ms", length.as_secs_f64() * 1e3)
    } else if length < Duration::from_secs(1) {
        format!("{} ms", length.as_millis())
    } else {
        format!("{:.1} s", length.as_secs_f64())
    }
}

fn ago_text(ago: Duration) -> String {
    const DAY: u64 = 24 * 60;
    const TWO_DAYS: u64 = 2 * DAY;
    let minutes = ago.as_secs() / 60;
    match minutes {
        0 => "Just now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        60..TWO_DAYS => format!("{} h {} min ago", minutes / 60, minutes % 60),
        _ => format!("{} days ago", minutes / DAY),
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
        Happening::PhysicsFailed => "The physics could not be calculated".to_owned(),
        Happening::CardRefused => "The video card refused some work".to_owned(),
        Happening::MemoryRanOut => "The video card ran out of memory".to_owned(),
        Happening::MemoryAlmostFull {
            percent: Some(percent),
        } => format!("Video memory was {percent}% full"),
        Happening::MemoryAlmostFull { percent: None } => "Video memory was almost full".to_owned(),
        Happening::SomethingFailed => "Something failed".to_owned(),
        Happening::DeviceLost => "A device stopped responding".to_owned(),
        Happening::AskedByPerson => "You kept this moment".to_owned(),
    }
}

pub(super) fn step_text(step: Step) -> &'static str {
    match step {
        Step::Drawing => "The video card took long to draw it",
        Step::DriverWait => "The editor waited for the video card and its driver",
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
        Step::FrameTookLong => "The next frame took long to get ready",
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
        Cause::NeedsTimings => Some("Timings were off, so the cause is not known".to_owned()),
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
    if incident.is_unmarked {
        parts.push(UNMARKED.to_owned());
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

/// Сколько пишется прямо сейчас и чего это стоит.
pub(super) fn cost(status: &Status) -> String {
    if !status.is_recording() {
        return "Right now nothing is being recorded.".to_owned();
    }
    let mut lacking = status.unavailable.iter();
    if lacking.any(|own| own.metric == Metric::Rates) {
        return "Recording has just started: what it costs will be known in a moment.".to_owned();
    }
    let permille = status.cost.collector_permille + status.cost.disk_permille;
    let share = if permille == 0 {
        "less than 0.1%".to_owned()
    } else {
        format!("{:.1}%", f64::from(permille) / 10.0)
    };
    let records = status.cost.records_per_second;
    let mut text = format!("Right now: {records} records a second, {share} of one processor core.");
    if status.is_deep {
        text.push_str(" Deep recording is on: it makes the editor slower.");
    }
    text
}

/// Как идёт съёмка изнутри.
pub(super) fn capturing(status: &CaptureStatus) -> String {
    let mut text = if status.taking > 0 {
        "Taking pictures\u{2026}".to_owned()
    } else if status.is_ready {
        format!(
            "{} frames are ready, {} of video memory.",
            status.ready_frames,
            size_text(status.card_bytes)
        )
    } else {
        "Off. It costs nothing until you ask.".to_owned()
    };
    if let Some(why) = status.last_refusal {
        let why = match why {
            CaptureRefusal::NotAllowed => "such contents are not allowed",
            CaptureRefusal::NoRoom => "there is no room for them",
            CaptureRefusal::IncidentGone => "the moment was forgotten",
            CaptureRefusal::CardFailed => "the video card could not do it",
            CaptureRefusal::Behind => "the computer could not keep up",
            CaptureRefusal::Crashed => "taking them failed inside the editor",
        };
        text.push_str(&format!(
            " {} pictures were not taken: {why}.",
            status.refused
        ));
    }
    text
}

pub(super) const fn taken_after(kind: TriggerKind) -> &'static str {
    match kind {
        TriggerKind::Manual => "The button that keeps the last moments",
        TriggerKind::Error => "Any error",
        TriggerKind::LongFrame => "Any late frame",
        TriggerKind::Desynchronization => "Picture and sound drifting apart",
        TriggerKind::MemoryShortage => "Video memory running out",
        TriggerKind::DeviceLost => "Losing a device",
    }
}

pub(super) const fn point(point: CapturePoint) -> &'static str {
    match point {
        CapturePoint::Source => "The picture of the file, before anything is done to it",
        CapturePoint::Clip => "Each clip after its effects and color",
        CapturePoint::Mask => "Masks",
        CapturePoint::Matter => "Numbers of water, sand, smoke and fire",
        CapturePoint::Frame => "The finished frame",
        CapturePoint::Sound => "The sound sent to the sound card",
    }
}

/// Какого числа здесь нет и почему.
pub(super) fn unavailable(own: &Unavailable) -> String {
    let what = match own.metric {
        Metric::FreeSpace => "Free space on the disk",
        Metric::CostOnWriters => "Time the records take from the parts that write them",
        Metric::DeviceTime => "Time on the clock of the video card",
        Metric::Rates => "Records a second",
        Metric::DiskUse => "Space used on the disk",
    };
    let why = match own.why {
        WhyUnavailable::StorageDoesNotSay => "the disk does not tell it",
        WhyUnavailable::MeasuringCostsMore => "measuring it would cost more than the records",
        WhyUnavailable::ClocksNotCompared => "the clocks have not been compared yet",
        WhyUnavailable::NotMeasuredYet => "recording has just started",
        WhyUnavailable::NothingWritten => "nothing is written there",
    };
    format!("{what}: {why}")
}

pub(super) const MEMORY_ONLY: &str = "Memory only: if the editor crashes or the power goes, nothing of this is left. Turn on \
     \u{201c}Keep on disk too\u{201d} to have it afterwards.";
pub(super) const LEVELS: &str = "How much each part of the editor writes. \u{201c}Every frame\u{201d} and \
     \u{201c}Everything\u{201d} make it slower: use them while looking for one problem.";
pub(super) const RINGS: &str = "More memory means a longer past. Changes after a restart.";
pub(super) const FRAGMENT: &str =
    "Each problem in the list holds its own copy of the records around it.";
pub(super) const ROTATION: &str =
    "Old files are deleted one by one, so smaller files free the space more evenly.";
pub(super) const COMPRESSION: &str = "0 writes as is, 9 takes the least space and the most work.";
pub(super) const CLEARING: &str = "The file being written and the kept moments stay.";
pub(super) const REPORT_CONTENTS: &str =
    "What goes into a report you choose each time before saving it.";
pub(super) const RESET: &str = "Files already written stay where they are.";
pub(super) const PROBLEMS: &str =
    "When one of these happens, the editor keeps the time around it by itself.";
pub(super) const AROUND: &str = "Before a problem there is only what the memory still holds.";
pub(super) const NO_ROOM: &str = "A moment you kept yourself never gives way.";
pub(super) const CAPTURES: &str = "Shows what a frame is made of: the clip, its mask, the finished picture. Taken only when you ask \
     or allow it here, kept in memory, and it goes nowhere until you save it in a report.";
pub(super) const READY_FRAMES: &str =
    "Then a problem also shows the frames before it. Every frame costs more while this is on.";
pub(super) const CAPTURE_ROOM: &str =
    "The same limit holds for video memory while the frames wait.";
pub(super) const NO_TIMINGS: &str = "Timings were off, so what took the time is not known.";
pub(super) const TIMINGS_ARE_ON: &str = "They are on now: the next problem will tell more.";
pub(super) const NOTHING_TO_FOLLOW: &str =
    "Nothing single stands behind this moment. Save a report to look through all the records.";
pub(super) const BEGINNING_IS_GONE: &str = "The record this moment started from has already given way to newer ones, so what led to it \
     cannot be followed.";
pub(super) const NEVER_ARRIVED: &str = "The records do not show it reaching the screen or a file.";
pub(super) const MAY_BE_MORE: &str = "Part of the records is missing, so there may be more to it.";

pub(crate) const fn clearing(is_asked: bool) -> &'static str {
    if is_asked {
        "Old records are being deleted"
    } else {
        "Nothing is being written to the disk"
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
        notes.push("Some numbers were out of range: the nearest allowed ones are used.".to_owned());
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
            limit_text(*limit_bytes)
        ),
        ReportRefusal::Failed(reason) => reason.clone(),
    };
    format!("The report was not saved: {why}")
}

pub(super) const REPORT_PROMISE: &str = "Nothing is sent anywhere: the report is a folder you give to someone yourself. \
     Whatever shows your work stays out until you tick it.";

/// Подпись куска. У сведений и записей своей нет: её даёт вид.
pub(super) fn item_title(item: &Item, taken: Option<&TakenFrom>) -> String {
    if let Some(taken) = taken {
        taken_title(item, taken)
    } else if item.title == item.kind.name() {
        piece(item.kind).to_owned()
    } else {
        item.title.clone()
    }
}

/// Снятый кусок так, как его узнает человек: имя клипа, его место на таймлайне и который это кадр. Номер клипа, под которым он лежит в
/// отчёте, ничего бы не сказал.
fn taken_title(item: &Item, taken: &TakenFrom) -> String {
    let at = |time| format_timecode(time, taken.frame_rate);
    // Кадр, который видела программа, а не человек, уже назван её номером.
    let clip = taken.clip.as_ref().filter(|_| taken.drawn_for.is_none());
    let what = match clip {
        None => item.title.clone(),
        Some(clip) => {
            let inside = clip.inside.as_deref().map(short_name);
            let inside = inside.map(|own| format!(" inside \u{201c}{own}\u{201d}"));
            let clip = format!(
                "\u{201c}{}\u{201d}{} at {}",
                short_name(&clip.name),
                inside.unwrap_or_default(),
                at(clip.starts)
            );
            match taken.point {
                CapturePoint::Source => format!("{clip}, just decoded"),
                CapturePoint::Clip => format!("{clip}, after its effects and color"),
                CapturePoint::Mask => format!("Mask of {clip}"),
                CapturePoint::Matter => format!("Physics of {clip}"),
                CapturePoint::Frame | CapturePoint::Sound => item.title.clone(),
            }
        }
    };
    let frame = taken
        .frame_at
        .map(|time| format!(" \u{b7} frame {}", at(time)));
    what + &frame.unwrap_or_default()
}

/// Имя, которое помещается в строку состава. Середина уступает место: и начало имени, и его конец с номером дубля важнее.
fn short_name(name: &str) -> String {
    /// Букв в самой длинной строке, которая ещё не шире страницы. Ширина страницы постоянна, поэтому и это не настройка.
    const LONGEST: usize = 24;
    let letters: Vec<char> = name.chars().collect();
    if letters.len() <= LONGEST {
        return name.to_owned();
    }
    let kept = LONGEST - 1;
    let (start, end) = letters.split_at(kept.div_ceil(2));
    let end = &end[end.len() - kept / 2..];
    start.iter().chain(&['\u{2026}']).chain(end).collect()
}

/// Сколько кусок займёт.
pub(super) fn item_size(item: &Item) -> String {
    match item.size {
        Size::Exactly(bytes) => size_text(bytes),
        // «До меньше чем» сказать нельзя: у крошечного куска предел и есть ответ.
        Size::AtMost(bytes) if bytes < SMALLEST_SHOWN => size_text(bytes),
        Size::AtMost(bytes) => format!("up to {}", size_text(bytes)),
        Size::Unknown => "size not known".to_owned(),
    }
}

/// Что в куске видно о человеке и его работе. `None` — ничего.
pub(super) fn item_reveals(item: &Item) -> Option<String> {
    let personal = item.sensitivity.iter().filter(|own| is_personal(**own));
    let personal: Vec<_> = personal.map(|own| sensitivity(*own)).collect();
    (!personal.is_empty()).then(|| format!("Shows {}", personal.join(", ")))
}

pub(super) fn missing(missing: &Missing) -> String {
    format!("{}: {}", piece(missing.kind), why_missing(missing.why))
}

/// Предел теми же мегабайтами, что и в поле, где его ставят.
fn limit_text(bytes: u64) -> String {
    let unit = Unit::MEGABYTES;
    format!("{}{}", bytes / unit.size, unit.suffix)
}

pub(super) fn report_size(total: Total, limit_bytes: u64) -> String {
    let more = if total.unmeasured > 0 {
        " and something not measured yet"
    } else {
        ""
    };
    let (size, limit) = (size_text(total.bytes), limit_text(limit_bytes));
    format!("{size}{more} in all. A report may take up to {limit}.")
}

pub(crate) fn folder_not_opened(error: &io::Error) -> String {
    format!("Could not open the folder: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        black_box::NamedClip,
        model::{project::Project, time::Time},
    };
    use recorder::PieceKind;

    #[test]
    fn a_long_name_gives_up_its_middle() {
        assert_eq!(short_name("beach.mov"), "beach.mov");
        let whole = "\u{44f}".repeat(24);
        assert_eq!(short_name(&whole), whole, "ровно столько ещё помещается");
        let short = short_name("DJI_20261214153322_0042_D_very_long.MP4");
        assert_eq!(short, "DJI_20261214\u{2026}ry_long.MP4");
        assert_eq!(short.chars().count(), 24);
        assert_eq!(short_name(""), "");
    }

    /// Клип внутри составного назван обоими именами, а время — то, где на таймлайне стоит составной.
    #[test]
    fn a_clip_inside_another_is_named_with_both() {
        let taken = TakenFrom {
            point: CapturePoint::Clip,
            clip: Some(NamedClip {
                name: "beach.mov".to_owned(),
                inside: Some("Summer".to_owned()),
                starts: Time::try_from_secs_f64(10.0).unwrap(),
            }),
            frame_at: Some(Time::try_from_secs_f64(12.5).unwrap()),
            frame_rate: Project::new(Default::default()).settings().frame_rate(),
            drawn_for: None,
        };
        let item = Item {
            id: recorder::ItemId(0),
            kind: PieceKind::Frame,
            title: "Clip 7, after its effects and color".to_owned(),
            format: String::new(),
            sensitivity: Default::default(),
            size: Size::Unknown,
            is_included: false,
        };
        let title = |taken: &TakenFrom| item_title(&item, Some(taken));
        assert_eq!(
            title(&taken),
            "\u{201c}beach.mov\u{201d} inside \u{201c}Summer\u{201d} at 00:00:10:00, after its effects and color \
             \u{b7} frame 00:00:12:15"
        );
        // Кадр программы человек не видел: его подпись остаётся такой, какой её составил чёрный ящик.
        let drawn_for = Some(recorder::DrawnFor {
            client: 3,
            branch: 1,
        });
        let for_program = TakenFrom { drawn_for, ..taken };
        assert!(title(&for_program).starts_with("Clip 7, after its effects"));
    }

    #[test]
    fn the_report_names_the_moment_by_the_calendar() {
        let at = |seconds| utc_text(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(at(951_827_696), "2000-02-29 12:34:56 UTC");
        assert_eq!(at(1_798_408_242), "2026-12-27 21:50:42 UTC");
        assert_eq!(at(4_102_444_799), "2099-12-31 23:59:59 UTC");
    }
}
