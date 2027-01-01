//! Чему из лежащего на диске в этом сеансе уже не верят, а что проверено целиком.
//!
//! Файл узнают вместе с его размером и временем: заменили его — смотрят на него заново.
use super::head::Head;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

/// Копия — та же самая память: показ, запись и экспорт знают об одном файле одно и то же.
#[derive(Clone, Debug, Default)]
pub(super) struct Health(Arc<Mutex<Seen>>);

#[derive(Debug, Default)]
struct Seen {
    /// Описания открытых файлов.
    opened: HashMap<PathBuf, (Look, Arc<Head>)>,
    /// Приговор каждому виду файла свой: о прежнем под тем же именем узнают и позже, чем о новом.
    files: HashMap<PathBuf, HashMap<Look, Condition>>,
    /// Целые файлы, в которых предметы другой формы: картинку заменили, а имя у неё прежнее. Второе число — приметы нынешних картинок.
    foreign: HashSet<(PathBuf, Look, u64)>,
}

/// Каким файл был, когда на него смотрели.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Look {
    bytes: u64,
    changed: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Condition {
    /// Прочли каждый кусок, и все суммы сошлись.
    Whole,
    Spoiled,
}

/// Говорит ли эта беда о самом файле. Диск, который на миг не ответил, файла не портит.
pub fn is_spoiling(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
    )
}

/// `None` — файла нет.
pub(super) fn look_of(path: &Path) -> Option<Look> {
    let about = fs::metadata(path).ok()?;
    Some(Look {
        bytes: about.len(),
        changed: about.modified().ok(),
    })
}

impl Health {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        // Здесь только готовые записи: упавший хозяин их не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, path: &Path, condition: Condition) {
        // Пропавший файл помнить незачем: выбрать его и так нельзя.
        if let Some(look) = look_of(path) {
            self.judge(path, look, condition);
        }
    }

    fn judge(&self, path: &Path, look: Look, condition: Condition) {
        let mut seen = self.seen();
        let looks = seen.files.entry(path.to_owned()).or_default();
        looks.insert(look, condition);
    }

    fn condition_of(&self, path: &Path) -> Option<Condition> {
        let look = look_of(path)?;
        self.seen().files.get(path)?.get(&look).copied()
    }

    pub(super) fn opened(&self, path: &Path) -> Option<Arc<Head>> {
        let (look, head) = self.seen().opened.get(path).cloned()?;
        (look_of(path) == Some(look)).then_some(head)
    }

    pub(super) fn is_opened(&self, path: &Path, head: &Arc<Head>) {
        /// Больше файлов рядом с проектом не бывает, а пропавшие здесь только занимали бы память.
        const MOST: usize = 64;
        if let Some(look) = look_of(path) {
            let mut seen = self.seen();
            if seen.opened.len() >= MOST {
                seen.opened.clear();
            }
            seen.opened.insert(path.to_owned(), (look, head.clone()));
        }
    }

    /// В файле не то, что туда писали. До конца сеанса его не выбирает ни показ, ни запись.
    pub(super) fn is_spoiled_now(&self, path: &Path) {
        self.note(path, Condition::Spoiled);
    }

    /// То же о файле, каким его открыли: на его месте мог уже лежать другой.
    pub(super) fn is_rejected_now(&self, path: &Path, look: Look) {
        self.judge(path, look, Condition::Spoiled);
    }

    /// Отвергли ли файл, каким его открыли. Диска здесь нет: спрашивают об этом на каждом шаге расчёта.
    pub(super) fn is_rejected(&self, path: &Path, look: Look) -> bool {
        let seen = self.seen();
        let looks = seen.files.get(path);
        looks.and_then(|looks| looks.get(&look)) == Some(&Condition::Spoiled)
    }

    pub(super) fn is_spoiled(&self, path: &Path) -> bool {
        self.condition_of(path) == Some(Condition::Spoiled)
    }

    /// Файл прочли до последнего байта, и он цел.
    pub(super) fn is_whole_now(&self, path: &Path) {
        self.note(path, Condition::Whole);
    }

    pub(super) fn is_whole(&self, path: &Path) -> bool {
        self.condition_of(path) == Some(Condition::Whole)
    }

    /// Файл цел, но падали в нём не эти картинки.
    pub(super) fn is_about_others(&self, path: &Path, pictures: u64) {
        if let Some(look) = look_of(path) {
            self.seen()
                .foreign
                .insert((path.to_owned(), look, pictures));
        }
    }

    /// Стоит ли пробовать этот файл миру с такими картинками.
    pub(super) fn may_suit(&self, path: &Path, pictures: u64) -> bool {
        let Some(look) = look_of(path) else {
            return false;
        };
        let key = (path.to_owned(), look, pictures);
        !self.is_spoiled(path) && !self.seen().foreign.contains(&key)
    }
}

/// Полки сравнивают по тому, где они: у копий память одна.
impl PartialEq for Health {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Health {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// Отвергнутому не верят, пока он тот же самый. Заменили — смотрят заново.
    #[test]
    fn a_verdict_belongs_to_the_very_file() {
        let folder = TempDir::new("kept-health");
        let path = folder.path().join("one");
        let health = Health::default();
        fs::write(&path, "spoiled").unwrap();
        assert!(health.may_suit(&path, 1) && !health.is_spoiled(&path));
        health.is_about_others(&path, 1);
        assert!(!health.may_suit(&path, 1) && health.may_suit(&path, 2));
        let known = health.clone();
        known.is_spoiled_now(&path);
        assert!(health.is_spoiled(&path) && !health.may_suit(&path, 2));
        fs::write(&path, "written again").unwrap();
        assert!(!health.is_spoiled(&path) && health.may_suit(&path, 1));
        health.is_whole_now(&path);
        assert!(health.is_whole(&path));
        fs::remove_file(&path).unwrap();
        assert!(!health.is_whole(&path) && !health.may_suit(&path, 2));
    }

    /// Файл заменили, а мир, который играл из прежнего, узнал о порче позже всех. Приговор прежнему не снимает приговора с того, что лежит теперь, и наоборот: иначе «Update» принял бы испорченный
    /// файл за целый и не тронул его.
    #[test]
    fn a_late_verdict_on_the_former_file_spares_the_new_one() {
        let folder = TempDir::new("kept-health-late");
        let path = folder.path().join("one");
        let health = Health::default();
        fs::write(&path, "first").unwrap();
        let first = look_of(&path).unwrap();
        fs::write(&path, "second, and it is spoiled").unwrap();
        health.is_spoiled_now(&path);
        health.is_rejected_now(&path, first);
        assert!(health.is_spoiled(&path) && health.is_rejected(&path, first));

        fs::write(&path, "third, and it is as good as it can be").unwrap();
        health.is_whole_now(&path);
        assert!(
            health.is_rejected(&path, first),
            "играющему из прежнего не поверят"
        );
        health.is_rejected_now(&path, first);
        assert!(health.is_whole(&path));
    }
}
