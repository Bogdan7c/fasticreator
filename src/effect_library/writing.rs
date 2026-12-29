//! Запись эффекта папкой: в библиотеку или туда, куда его выгружают.
use super::{Found, reading::DESCRIPTION};
use crate::atomic_file::settle;
use effect_catalog::{EffectFiles, built_in};
use property::Id;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Больше одноимённых папок не бывает; предел нужен, чтобы перебор имён кончался.
const MAX_NAMESAKES: usize = 1000;

/// Занято ли имя `id` встроенным эффектом или одной из папок `known`: двух эффектов с одним именем не бывает.
pub(crate) fn is_id_taken(id: Id, known: &[Found]) -> bool {
    let mut own = known.iter().filter_map(|found| found.effect.as_ref().ok());
    built_in::effect(id).is_some()
        || id == built_in::lut().id()
        || own.any(|effect| effect.id() == id)
}

/// Кладёт эффект новой папкой внутрь `parent` и отдаёт её место. Занятое имя получает номер:
/// чужая папка не меняется никогда.
///
/// Папка появляется сразу целой: слежение не застанет её наполовину записанной.
pub(crate) fn put_effect_folder(
    parent: &Path,
    name: &str,
    files: &EffectFiles,
) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    // Имя с точкой впереди слежение пропускает.
    let draft = parent.join(format!(".{name}.{}", std::process::id()));
    let written = fill(&draft, files).and_then(|()| publish(&draft, parent, name));
    if written.is_err()
        && let Err(error) = fs::remove_dir_all(&draft)
        && error.kind() != io::ErrorKind::NotFound
    {
        eprintln!("effect: черновик {} не убран: {error}", draft.display());
    }
    written
}

fn fill(draft: &Path, files: &EffectFiles) -> io::Result<()> {
    fs::create_dir(draft)?;
    fs::write(draft.join(DESCRIPTION), &files.description)?;
    for (name, text) in &files.shaders {
        // Имена приходят и из чужого проекта: за пределы папки они выводить не должны.
        if Path::new(name).file_name() != Some(name.as_ref()) {
            let reason = format!("`{name}` is not a file name");
            return Err(io::Error::new(io::ErrorKind::InvalidInput, reason));
        }
        fs::write(draft.join(name), text.as_ref())?;
    }
    Ok(())
}

/// Даёт черновику первое свободное имя. Занято оно или нет, решает сам переезд: увидеть место свободным заранее мало.
fn publish(draft: &Path, parent: &Path, name: &str) -> io::Result<PathBuf> {
    for number in 1..=MAX_NAMESAKES {
        let place = parent.join(match number {
            1 => name.to_owned(),
            number => format!("{name}-{number}"),
        });
        match settle(draft, &place) {
            // Папка переезжает сама, второго имени у неё не бывает.
            Ok(_) => return Ok(place),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, sample_files};
    use effect_catalog::Effect;

    #[test]
    fn a_written_effect_reads_back_and_never_replaces_a_namesake() {
        let folder = TempDir::new("effect-writing");
        let home = folder.file("effects");
        let files = sample_files();
        let first = put_effect_folder(&home, "flare", &files).unwrap();
        let second = put_effect_folder(&home, "flare", &files).unwrap();
        assert_eq!(first, home.join("flare"));
        assert_eq!(second, home.join("flare-2"));
        for place in [first, second] {
            let stamp = super::super::reading::stamp(&place).unwrap();
            let read = super::super::reading::read(&place, &stamp).unwrap();
            assert_eq!(*read, Effect::from_files(files.clone()).unwrap());
        }
    }

    #[test]
    fn a_shader_name_cannot_lead_out_of_the_folder() {
        let folder = TempDir::new("effect-writing");
        for name in ["../out.wgsl", "/tmp/out.wgsl", "a/b.wgsl", ".."] {
            let mut files = sample_files();
            files.shaders.insert(name.to_owned(), "".into());
            let error = put_effect_folder(folder.path(), "flare", &files).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name}");
        }
        assert_eq!(folder.entries(), Vec::<String>::new(), "следов нет");
    }
}
