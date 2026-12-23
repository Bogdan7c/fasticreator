//! Профиль съёмки, который камера сама записала в файл.
//!
//! В обычных отметках цвета Log не назвать: камеры ставят там Rec.709. Поэтому здесь читаются
//! собственные записи камер, и только те, что называют кривую прямо. По виду картинки ничего
//! не угадывается: без записи профиль выбирает человек.
use crate::error::{EngineError, Result};
use ::color::Profile;
use ffmpeg_next::{DictionaryRef, format};
use std::{
    fs::File,
    io::{ErrorKind, Read, Seek, SeekFrom},
    path::Path,
};

/// Описание съёмки занимает несколько килобайт; больше — это уже не оно.
const LONGEST_NOTE: u64 = 1 << 20;
/// Размер и имя блока MP4.
const HEADER: u64 = 8;
/// Блок длиннее 4 ГБ хранит свой размер отдельным числом после имени.
const LONG_HEADER: u64 = 16;

/// Профиль по записям камеры. `None` — камера его не назвала.
pub(super) fn marked_profile(
    path: &Path,
    input: &format::context::Input,
) -> Result<Option<Profile>> {
    let of_stream = || {
        let mut streams = input.streams();
        streams.find_map(|stream| profile_in_tags(&stream.metadata()))
    };
    let tagged = profile_in_tags(&input.metadata()).or_else(of_stream);
    if tagged.is_some() {
        return Ok(tagged);
    }
    let note = shooting_note(path).map_err(|error| EngineError::open(path, error))?;
    Ok(note.as_deref().and_then(profile_in_note))
}

/// Записи камер ARRI в MOV.
fn profile_in_tags(tags: &DictionaryRef<'_>) -> Option<Profile> {
    match tags.get("com.arri.camera.ColorGammaSxS")? {
        "LOG-C" | "LOG-C3" => Some(Profile::LogC3),
        "LOG-C4" => Some(Profile::LogC4),
        _ => None,
    }
}

/// Описание съёмки в XML, которое камеры Sony кладут в конец MP4.
fn profile_in_note(note: &str) -> Option<Profile> {
    let gamma = item(note, "CaptureGammaEquation")?.to_ascii_lowercase();
    let gamut = item(note, "CaptureColorPrimaries")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if gamma.starts_with("s-log3") {
        let is_cine = gamma.ends_with("cine") || gamut.ends_with("cine");
        return Some(if is_cine {
            Profile::SLog3Cine
        } else {
            Profile::SLog3
        });
    }
    gamma.starts_with("s-log2").then_some(Profile::SLog2)
}

/// Значение строки `<Item name="…" value="…"/>`.
fn item<'note>(note: &'note str, name: &str) -> Option<&'note str> {
    let (_, rest) = note.split_once(&format!("name=\"{name}\""))?;
    let (tag, _) = rest.split_once('>')?;
    let (_, value) = tag.split_once("value=\"")?;
    value.split_once('"').map(|(value, _)| value)
}

/// Блок `meta` верхнего уровня. FFmpeg его пропускает, поэтому блоки перебираются здесь: они
/// лежат подряд, и сами кадры при этом не читаются.
fn shooting_note(path: &Path) -> std::io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut start = 0;
    while start + HEADER <= length {
        let Some((size, name)) = read_header(&mut file, start, length)? else {
            return Ok(None);
        };
        // MP4 начинается с `ftyp`; всё остальное — другой формат, и блоков в нём нет.
        if start == 0 && &name != b"ftyp" {
            return Ok(None);
        }
        if &name == b"meta" && size <= LONGEST_NOTE {
            let mut note = Vec::new();
            file.seek(SeekFrom::Start(start))?;
            file.by_ref().take(size).read_to_end(&mut note)?;
            return Ok(Some(String::from_utf8_lossy(&note).into_owned()));
        }
        start += size;
    }
    Ok(None)
}

/// Размер и имя блока. `None` — дальше блоков нет или их размер неверен.
fn read_header(
    file: &mut File,
    start: u64,
    file_length: u64,
) -> std::io::Result<Option<(u64, [u8; 4])>> {
    let mut header = [0; LONG_HEADER as usize];
    file.seek(SeekFrom::Start(start))?;
    let mut filled = 0;
    while filled < header.len() {
        match file.read(&mut header[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let [a, b, c, d, name @ .., _, _, _, _, _, _, _, _] = header;
    let size = match u32::from_be_bytes([a, b, c, d]) {
        // Ноль — блок тянется до конца файла.
        0 => file_length - start,
        1 => {
            let [.., a, b, c, d, e, f, g, h] = header;
            u64::from_be_bytes([a, b, c, d, e, f, g, h])
        }
        size => u64::from(size),
    };
    Ok((size >= HEADER && start.checked_add(size).is_some()).then_some((size, name)))
}

#[cfg(test)]
mod tests {
    use super::super::probe;
    use super::*;
    use crate::test_support::counter;
    use std::path::PathBuf;

    /// Настоящее видео, к которому дописан блок камеры.
    fn with_note(name: &str, note: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("{}-{name}.mp4", std::process::id()));
        let mut bytes = std::fs::read(counter()).unwrap();
        bytes.extend((note.len() as u32 + 8).to_be_bytes());
        bytes.extend(b"meta");
        bytes.extend(note.as_bytes());
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn note(gamma: &str, gamut: &str) -> String {
        format!(
            "<NonRealTimeMeta><AcquisitionRecord><Group name=\"CameraUnitMetadataSet\">\
<Item name=\"CaptureGammaEquation\" value=\"{gamma}\"/>\
<Item name=\"CaptureColorPrimaries\" value=\"{gamut}\"/></Group></AcquisitionRecord>"
        )
    }

    fn profile_of(path: &Path) -> Option<Profile> {
        probe(path).unwrap().video.unwrap().marked_profile
    }

    #[test]
    fn a_camera_note_names_the_profile() {
        for (index, (gamma, gamut, expected)) in [
            ("s-log3-cine", "s-gamut3-cine", Some(Profile::SLog3Cine)),
            ("s-log3", "s-gamut3-cine", Some(Profile::SLog3Cine)),
            ("s-log3", "s-gamut3", Some(Profile::SLog3)),
            ("s-log2", "s-gamut", Some(Profile::SLog2)),
            ("rec709-xvycc", "rec709", None),
        ]
        .into_iter()
        .enumerate()
        {
            let path = with_note(&format!("note-{index}"), &note(gamma, gamut));
            assert_eq!(profile_of(&path), expected, "{gamma}");
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn nothing_is_guessed_without_a_note() {
        assert_eq!(profile_of(&counter()), None);
        let broken = with_note("broken", "<Item name=\"CaptureGammaEquation\" value=");
        assert_eq!(profile_of(&broken), None);
        std::fs::remove_file(broken).unwrap();
    }
}
