//! Чтение одной папки с эффектом.
use super::folder::Stamp;
use effect_catalog::{Effect, EffectFiles};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read as _},
    path::Path,
    sync::Arc,
};

pub(super) const DESCRIPTION: &str = "effect.toml";
const SHADER_EXTENSION: &str = "wgsl";
/// Больше не занимает ни описание, ни шейдер: читать дальше незачем.
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_FILES: usize = 64;

/// Относится ли файл к эффекту. Всё прочее в папке — дело автора.
fn belongs(name: &str) -> bool {
    let is_shader = Path::new(name)
        .extension()
        .is_some_and(|extension| extension == SHADER_EXTENSION);
    name == DESCRIPTION || is_shader && !name.starts_with('.')
}

/// Приметы файлов эффекта: по ним видно, что папку правили.
pub(super) fn stamp(folder: &Path) -> io::Result<Stamp> {
    let mut stamp = Stamp::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !belongs(&name) {
            continue;
        }
        // Не через `entry`: файл может быть ссылкой, и важен тот, на который она ведёт.
        match std::fs::metadata(entry.path()) {
            Ok(facts) if facts.is_file() => {
                stamp.insert(name, (facts.len(), facts.modified().ok()));
            }
            Ok(_) => {}
            // Редактор как раз подменяет файл: следующий обход увидит новый.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(stamp)
}

/// Читает и проверяет эффект. Ошибка — словами для автора эффекта.
pub(super) fn read(folder: &Path, stamp: &Stamp) -> Result<Arc<Effect>, String> {
    if !stamp.contains_key(DESCRIPTION) {
        return Err(format!("There is no {DESCRIPTION} in this folder."));
    }
    if stamp.len() > MAX_FILES {
        return Err(format!("Too many shader files, the limit is {MAX_FILES}."));
    }
    let text = |name: &str| read_text(&folder.join(name)).map_err(|why| format!("{name}: {why}"));
    let mut shaders = BTreeMap::new();
    for name in stamp.keys().filter(|name| *name != DESCRIPTION) {
        shaders.insert(name.clone(), Arc::from(text(name)?));
    }
    let files = EffectFiles {
        description: text(DESCRIPTION)?,
        shaders,
    };
    let effect = Effect::from_files(files).map_err(|error| error.to_string())?;
    Ok(Arc::new(effect))
}

/// Файлы эффекта из чужой папки, которую просят положить в библиотеку. Ссылок внутри быть не должно: по ним в библиотеку попал бы
/// файл, до которого просящего не пускали.
pub(crate) fn read_alone(folder: &Path) -> Result<EffectFiles, String> {
    let stamp = stamp(folder).map_err(|error| error.to_string())?;
    for name in stamp.keys() {
        let facts = std::fs::symlink_metadata(folder.join(name));
        if !facts.is_ok_and(|facts| facts.is_file()) {
            return Err(format!("{name}: it is a link, not a file"));
        }
    }
    read(folder, &stamp).map(|effect| effect.files().clone())
}

fn read_text(path: &Path) -> Result<String, String> {
    let cannot_read = |error: io::Error| format!("cannot be read: {error}");
    let file = File::open(path).map_err(cannot_read)?;
    let mut bytes = Vec::new();
    // Лишний байт отличает файл ровно в предел от того, который не поместился.
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(cannot_read)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        let most = MAX_FILE_BYTES / 1024;
        return Err(format!("the file is too large, the limit is {most} KB"));
    }
    String::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text".to_owned())
}
