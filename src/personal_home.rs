//! Личные папки программы: настройки, своё (шрифты, модели, записи) и кеш.
//!
//! Программа раньше называлась Fasticut. При первом запуске под новым именем прежние папки переезжают
//! целиком, а на старом месте остаётся ссылка: проекты помнят полные пути к своим записям.
use std::{io, path::Path, path::PathBuf};

/// Не настройка: по этому имени папки находят сам редактор и его помощники.
const FOLDER: &str = "fasticreator";
const FORMER_FOLDER: &str = "fasticut";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Home {
    Settings,
    Own,
    Cache,
}

impl Home {
    const ALL: [Self; 3] = [Self::Settings, Self::Own, Self::Cache];

    /// Переменная системы и место внутри домашней папки, когда переменной нет.
    const fn system(self) -> (&'static str, &'static str) {
        match self {
            Self::Settings => ("XDG_CONFIG_HOME", ".config"),
            Self::Own => ("XDG_DATA_HOME", ".local/share"),
            Self::Cache => ("XDG_CACHE_HOME", ".cache"),
        }
    }

    /// Общая для всех программ папка. `None` — у пользователя нет домашней.
    pub fn shared(self) -> Option<PathBuf> {
        let (variable, usual) = self.system();
        let named = |name: &str| std::env::var_os(name).filter(|folder| !folder.is_empty());
        named(variable)
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(named("HOME")?).join(usual)))
    }

    /// Папка программы. На диске её может ещё не быть.
    pub fn folder(self) -> Option<PathBuf> {
        self.shared().map(|shared| within(&shared))
    }
}

/// Папка программы внутри общей папки `shared`.
pub fn within(shared: &Path) -> PathBuf {
    shared.join(FOLDER)
}

/// Папка, в которой живут модели нейросетей. Без домашней папки программа тоже работает; скачанное тогда доживёт до перезагрузки.
pub fn models_home() -> PathBuf {
    Home::Own.folder().unwrap_or_else(std::env::temp_dir)
}

/// Книга черновиков: по ней убирают то, что осталось после падения программы. Не в кеше: его чистят, и черновики в чужих папках остались бы навсегда.
pub fn drafts_home() -> PathBuf {
    let own = Home::Own.folder().unwrap_or_else(std::env::temp_dir);
    own.join("drafts")
}

/// Запасные папки вместо обычных, через разделитель путей этой системы.
const SPARE: &str = "FASTICREATOR_SPARE_FOLDERS";

/// Общие временные папки: сюда ложится копия работы, когда закрыта и личная папка, и папка проекта. Человек вправе назвать свои.
///
/// Сборка для проверок настоящих не знает вовсе. Общие они для всей машины, и копия, которую оставила проверка, вышла бы вопросом в живом редакторе человека.
pub fn spare_homes() -> Vec<PathBuf> {
    if let Some(chosen) = std::env::var_os(SPARE) {
        let folders = std::env::split_paths(&chosen);
        return folders
            .filter(|folder| !folder.as_os_str().is_empty())
            .collect();
    }
    if engine::IS_BUILT_FOR_CHECKS {
        return Vec::new();
    }
    // Обычную временную папку система чистит при выключении, а гасят компьютер как раз тогда, когда копия и нужна. Поэтому сперва пробуют ту, что перезапуск переживает.
    #[cfg(unix)]
    let usual = vec![PathBuf::from("/var/tmp"), std::env::temp_dir()];
    #[cfg(not(unix))]
    let usual = vec![std::env::temp_dir()];
    usual
}

/// Место кеша, пока владелец не выбрал другое.
pub fn usual_cache() -> PathBuf {
    // Домашней папки нет: временная хуже только тем, что её чистит система.
    Home::Cache
        .folder()
        .unwrap_or_else(|| within(&std::env::temp_dir()))
}

/// Переносит папки, оставшиеся от прежнего имени. Зовут в начале программы, пока никто их не открыл.
/// Неудача не мешает работать: прежняя папка остаётся целой, а в журнале видно почему.
pub fn adopt_former_folders() {
    for home in Home::ALL {
        let Some(shared) = home.shared() else {
            continue;
        };
        if let Err(error) = adopt(&shared) {
            eprintln!(
                "Папка прежнего имени {} не перенесена: {error}",
                shared.join(FORMER_FOLDER).display()
            );
        }
    }
}

/// Перенос идёт переименованием: модели на гигабайты не копируются, а половины папки не бывает.
fn adopt(shared: &Path) -> io::Result<()> {
    let (former, current) = (shared.join(FORMER_FOLDER), within(shared));
    // Ссылку на старом месте оставил прошлый перенос: переносить её саму незачем.
    let is_own_folder = former
        .symlink_metadata()
        .is_ok_and(|former| former.is_dir());
    if !is_own_folder || current.symlink_metadata().is_ok() {
        return Ok(());
    }
    match std::fs::rename(&former, &current) {
        // Папку только что перенёс соседний запуск.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        moved => moved?,
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(FOLDER, &former)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::fs;

    /// Программа, собранная для проверок, общих папок машины не знает, пока ей не назовут свои. Иначе её копию однажды предложил бы живой редактор человека.
    #[test]
    fn a_program_built_for_checks_knows_no_real_folders() {
        assert!(std::env::var_os(SPARE).is_none(), "папки назвали снаружи");
        assert_eq!(spare_homes(), [] as [PathBuf; 0]);
    }

    #[test]
    fn everything_kept_under_the_former_name_is_found_under_the_new_one() {
        let shared = TempDir::new("former-name");
        let voice = shared.file("fasticut/recordings/voice 1.flac");
        fs::create_dir_all(voice.parent().unwrap()).unwrap();
        fs::write(&voice, b"voice").unwrap();
        // Второй запуск ничего не меняет.
        for _ in 0..2 {
            adopt(shared.path()).unwrap();
            let moved = within(shared.path()).join("recordings/voice 1.flac");
            assert_eq!(fs::read(moved).unwrap(), b"voice");
            // Проект помнит запись по прежнему полному пути.
            assert_eq!(fs::read(&voice).unwrap(), b"voice");
        }
    }

    #[test]
    fn a_folder_of_the_new_name_is_never_replaced() {
        let shared = TempDir::new("both-names");
        for name in ["fasticut", "fasticreator"] {
            fs::create_dir_all(shared.file(name)).unwrap();
            fs::write(shared.file(&format!("{name}/workspace.toml")), name).unwrap();
        }
        adopt(shared.path()).unwrap();
        for name in ["fasticut", "fasticreator"] {
            let own = fs::read_to_string(shared.file(&format!("{name}/workspace.toml")));
            assert_eq!(own.unwrap(), name);
        }
    }

    #[test]
    fn a_first_start_creates_nothing() {
        let shared = TempDir::new("no-former-name");
        adopt(shared.path()).unwrap();
        assert_eq!(fs::read_dir(shared.path()).unwrap().count(), 0);
    }
}
