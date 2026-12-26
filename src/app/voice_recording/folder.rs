//! Где лежат записи голоса и как они называются.
//!
//! У сохранённого проекта папка стоит рядом с ним: её переносят и копируют вместе. Пока проект
//! не сохранён, записи лежат в данных программы.
use std::path::{Path, PathBuf};

const FOLDER: &str = "Voice recordings";
const NAME: &str = "Voice";
const EXTENSION: &str = "wav";

/// Папка записей проекта из файла `project`, а без него — внутри `program`. `None` — хранить
/// негде.
pub(super) fn folder_for(project: Option<&Path>, program: Option<&Path>) -> Option<PathBuf> {
    let beside = project.and_then(Path::parent);
    Some(beside.or(program)?.join(FOLDER))
}

/// Свободное имя: «Voice 1», «Voice 2» и так далее. Имена удалённых записей не повторяются,
/// пока жива хотя бы одна более новая.
pub(super) fn new_take_in(folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let mut latest = 0;
    for entry in std::fs::read_dir(folder)? {
        let name = entry?.file_name();
        let stem = Path::new(&name).file_stem().and_then(|stem| stem.to_str());
        let number = stem.and_then(|stem| stem.strip_prefix(NAME)?.trim().parse::<u32>().ok());
        latest = latest.max(number.unwrap_or(0));
    }
    Ok(folder.join(format!("{NAME} {}.{EXTENSION}", latest.saturating_add(1))))
}

/// Записан ли этот файл здесь, а не принесён со стороны.
pub(in crate::app) fn is_take(path: &str) -> bool {
    let folder = Path::new(path).parent().and_then(Path::file_name);
    folder.is_some_and(|name| name == FOLDER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_are_numbered_and_recognised_later() {
        let base = std::env::temp_dir().join(format!("fasticreator-voice-{}", std::process::id()));
        let folder = folder_for(Some(&base.join("Trip.fcreator")), None).unwrap();
        assert_eq!(folder, base.join(FOLDER));
        assert_eq!(folder_for(None, Some(&base)), Some(folder.clone()));
        assert_eq!(folder_for(None, None), None);
        let first = new_take_in(&folder).unwrap();
        assert_eq!(first, folder.join("Voice 1.wav"));
        for name in ["Voice 1.wav", "Voice 7.wav", "Voice of a friend.wav"] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        let next = new_take_in(&folder).unwrap();
        assert_eq!(next, folder.join("Voice 8.wav"));
        assert!(is_take(next.to_str().unwrap()));
        assert!(!is_take("/home/me/Voice 8.wav"));
        std::fs::remove_dir_all(&base).unwrap();
        assert!(new_take_in(Path::new("/proc/nowhere")).is_err());
    }
}
