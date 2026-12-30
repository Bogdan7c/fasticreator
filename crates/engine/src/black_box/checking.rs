//! Проверка сохранённого отчёта без окна и без исходного проекта: цел ли он, хватает ли его и читается ли то, что внутри.
use super::words;
use document::project_file::decode;
use recorder::{CaptureLayout, Folders, OpenError, Package, PackageCheck, PackedFile, PieceKind};
use serde::de::IgnoredAny;
use std::path::Path;

/// Что вышло из проверки.
pub struct CheckedReport {
    /// Когда отчёт сохранили, миллисекунды от 1970 года.
    pub saved_unix_ms: i64,
    pub happened_unix_ms: Option<i64>,
    pub files: Vec<PackedFile>,
    /// Целость и достаточность.
    pub check: PackageCheck,
    /// Файлы, которые дошли целыми, но не разбираются: имя и что не так.
    pub unreadable: Vec<(String, String)>,
}

impl CheckedReport {
    pub fn is_good(&self) -> bool {
        self.check.is_whole() && self.unreadable.is_empty()
    }
}

/// Проверяет отчёт в этой папке. Ничего в ней не меняет.
pub fn check_report(folder: &Path) -> Result<CheckedReport, OpenError> {
    let mut package = Package::open(&Folders, folder)?;
    let check = package.check()?;
    let files = package.files().to_vec();
    let is_damaged = |name: &str| check.damaged.iter().any(|own| own.name == name);
    let whole = files.iter().filter(|file| !is_damaged(&file.name));
    let unreadable = whole.filter_map(|file| {
        let read = package.read(&file.name);
        let read = read.map_err(|error| error.to_string());
        let trouble = read.and_then(|content| look_into(file, &content)).err()?;
        Some((file.name.clone(), trouble))
    });
    let unreadable = unreadable.collect();
    Ok(CheckedReport {
        saved_unix_ms: package.created_unix_milliseconds(),
        happened_unix_ms: package.started_unix_milliseconds(),
        files,
        check,
        unreadable,
    })
}

/// Разбирает содержимое так, как его разбирал бы тот, кому отчёт отдали.
fn look_into(file: &PackedFile, content: &[u8]) -> Result<(), String> {
    match file.kind {
        // Записи уже прочла проверка целости: она считает их блоки.
        PieceKind::Records => Ok(()),
        PieceKind::Document | PieceKind::Outline => {
            let read = decode(content);
            read.map(drop).map_err(|error| format!("{error:?}"))
        }
        PieceKind::Log => {
            let text = std::str::from_utf8(content);
            text.map(drop).map_err(|error| error.to_string())
        }
        PieceKind::Frame | PieceKind::Buffer | PieceKind::Sound => {
            let note = file.capture.as_ref();
            let note = note.ok_or("nothing says how to read it")?;
            let expected = bytes_of(&note.layout)
                .ok_or_else(|| format!("this version does not know its layout: {note}"))?;
            if expected == content.len() as u64 {
                Ok(())
            } else {
                let got = content.len();
                Err(format!("{expected} bytes are promised and {got} are here"))
            }
        }
        _ if file.format == "JSON" => {
            let json: Result<IgnoredAny, _> = serde_json::from_slice(content);
            json.map(drop).map_err(|error| error.to_string())
        }
        _ => Ok(()),
    }
}

/// Сколько байт обещает описание снимка. `None` — такого вида точек эта версия не знает.
fn bytes_of(layout: &CaptureLayout) -> Option<u64> {
    match layout {
        CaptureLayout::Picture {
            width,
            height,
            pixel,
            ..
        } => {
            let pixel = match pixel.as_str() {
                "r16float" => 2,
                "rgba8" => 4,
                "rgba16float" => 8,
                _ => return None,
            };
            Some(u64::from(*width) * u64::from(*height) * pixel)
        }
        CaptureLayout::Numbers { words, .. } => Some(words * 4),
        CaptureLayout::Sound {
            channels, frames, ..
        } => Some(frames * u64::from(*channels) * 4),
    }
}

/// То же обычным текстом.
pub fn told(checked: &CheckedReport) -> String {
    let check = &checked.check;
    let whole = match (check.is_whole(), checked.unreadable.is_empty()) {
        (true, true) => "The report is whole and every file in it can be read.",
        (true, false) => "The report is whole, but some files cannot be read by this version.",
        (false, _) => "The report is damaged.",
    };
    let inside = checked.files.iter().map(|file| {
        let what = words::piece(file.kind);
        format!("{}: {what}, {} bytes", file.name, file.bytes)
    });
    let mut lines = vec![whole.to_owned()];
    lines.push(String::new());
    let mut out = |title: &str, own: Vec<String>| {
        if !own.is_empty() {
            lines.push(title.to_owned());
            lines.extend(own.into_iter().map(|line| format!("  {line}")));
        }
    };
    out("Inside:", inside.collect());
    let damaged = check.damaged.iter();
    let damaged = damaged.map(|own| format!("{}: {}", own.name, own.problem.name()));
    out("Damaged:", damaged.collect());
    let unreadable = checked.unreadable.iter();
    let unreadable = unreadable.map(|(name, why)| format!("{name}: {why}"));
    out("Not readable:", unreadable.collect());
    let hidden = check.hidden.iter().map(|own| {
        let about = own.sensitivity.iter().map(|own| words::sensitivity(*own));
        let about = about.collect::<Vec<_>>().join(", ");
        format!("{} ({about})", words::piece(own.kind))
    });
    out("Left out by the person who saved it:", hidden.collect());
    let missing = check.missing.iter();
    let missing = missing.map(|own| {
        format!(
            "{}: {}",
            words::piece(own.kind),
            words::why_missing(own.why)
        )
    });
    out("Not here:", missing.collect());
    let limits = check.limits.iter().map(words::limit);
    out("What this report cannot tell:", limits.collect());
    lines.join("\n") + "\n"
}
