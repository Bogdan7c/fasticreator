//! Чему из лежащего на диске в этом сеансе уже не верят, а что проверено целиком.
//!
//! Файл узнают по приметам того, который открыли: под тем же именем могли уже положить другой, и приговор одному к другому не относится.
use super::head::Head;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, Metadata},
    io,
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
    /// Который это файл на диске. Копия с тем же временем и той же длины — уже другой.
    number: Option<(u64, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Condition {
    /// Прочли каждый кусок, и все суммы сошлись.
    Whole,
    Spoiled,
    /// Под этим именем лежит уже другой файл. О самом прежнем это ничего плохого не говорит, но играть из него больше нельзя.
    Gone,
}

/// Пока читали, под тем же именем положили другой файл.
#[derive(Debug, thiserror::Error)]
#[error("под этим именем уже другой файл")]
struct Replaced;

/// Отказ прочесть файл, которого под этим именем больше нет.
pub(super) fn replaced() -> io::Error {
    io::Error::other(Replaced)
}

/// Не в том ли дело, что файл заменили. Выбирать тогда надо заново: новый, возможно, годится.
pub fn is_replaced(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|own| own.is::<Replaced>())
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
    Some(Look::of(&fs::metadata(path).ok()?))
}

/// Приметы открытого файла, что бы ни лежало теперь под его именем.
pub(super) fn look_at(file: &File) -> io::Result<Look> {
    Ok(Look::of(&file.metadata()?))
}

impl Look {
    fn of(about: &Metadata) -> Self {
        Self {
            bytes: about.len(),
            changed: about.modified().ok(),
            number: number_of(about),
        }
    }

    pub(super) const fn bytes(self) -> u64 {
        self.bytes
    }
}

#[cfg(unix)]
fn number_of(about: &Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    Some((about.dev(), about.ino()))
}

/// Здесь номера файла не узнать, и судят по длине и времени.
#[cfg(not(unix))]
const fn number_of(_: &Metadata) -> Option<(u64, u64)> {
    None
}

impl Health {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        // Здесь только готовые записи: упавший хозяин их не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// Описание этого самого файла, если его уже читали.
    pub(super) fn opened(&self, path: &Path, look: Look) -> Option<Arc<Head>> {
        let (known, head) = self.seen().opened.get(path).cloned()?;
        (known == look).then_some(head)
    }

    pub(super) fn is_opened(&self, path: &Path, look: Look, head: &Arc<Head>) {
        /// Больше файлов рядом с проектом не бывает, а пропавшие здесь только занимали бы память.
        const MOST: usize = 64;
        let mut seen = self.seen();
        if seen.opened.len() >= MOST {
            seen.opened.clear();
        }
        seen.opened.insert(path.to_owned(), (look, head.clone()));
    }

    /// Прочесть файл не вышло. Не то, что туда писали, до конца сеанса не выбирает ни показ, ни запись. Диск не ответил — о самом файле это не говорит ничего.
    pub(super) fn has_trouble(&self, path: &Path, look: Look, error: &io::Error) {
        if is_spoiling(error) {
            self.judge(path, look, Condition::Spoiled);
        } else if is_replaced(error) {
            self.judge(path, look, Condition::Gone);
        }
    }

    /// Отвергли ли файл, каким его открыли. Диска здесь нет: спрашивают об этом на каждом шаге расчёта.
    pub(super) fn is_rejected(&self, path: &Path, look: Look) -> bool {
        let seen = self.seen();
        let looks = seen.files.get(path);
        let condition = looks.and_then(|looks| looks.get(&look));
        matches!(condition, Some(Condition::Spoiled | Condition::Gone))
    }

    pub(super) fn is_spoiled(&self, path: &Path) -> bool {
        self.condition_of(path) == Some(Condition::Spoiled)
    }

    /// Файл прочли до последнего байта, и он цел.
    pub(super) fn is_whole_now(&self, path: &Path, look: Look) {
        self.judge(path, look, Condition::Whole);
    }

    /// Дочитали ли этот самый файл до конца.
    pub(super) fn is_whole(&self, path: &Path, look: Look) -> bool {
        let seen = self.seen();
        let looks = seen.files.get(path);
        looks.and_then(|looks| looks.get(&look)) == Some(&Condition::Whole)
    }

    /// Файл цел, но падали в нём не эти картинки.
    pub(super) fn is_about_others(&self, path: &Path, look: Look, pictures: u64) {
        let key = (path.to_owned(), look, pictures);
        self.seen().foreign.insert(key);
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

    fn now(path: &Path) -> Look {
        look_of(path).unwrap()
    }

    fn spoiling() -> io::Error {
        io::ErrorKind::InvalidData.into()
    }

    /// Отвергнутому не верят, пока он тот же самый. Заменили — смотрят заново.
    #[test]
    fn a_verdict_belongs_to_the_very_file() {
        let folder = TempDir::new("kept-health");
        let path = folder.path().join("one");
        let health = Health::default();
        fs::write(&path, "spoiled").unwrap();
        assert!(health.may_suit(&path, 1) && !health.is_spoiled(&path));
        health.is_about_others(&path, now(&path), 1);
        assert!(!health.may_suit(&path, 1) && health.may_suit(&path, 2));
        let known = health.clone();
        known.has_trouble(&path, now(&path), &spoiling());
        assert!(health.is_spoiled(&path) && !health.may_suit(&path, 2));
        fs::write(&path, "written again").unwrap();
        assert!(!health.is_spoiled(&path) && health.may_suit(&path, 1));
        let whole = now(&path);
        health.is_whole_now(&path, whole);
        assert!(health.is_whole(&path, whole));
        fs::remove_file(&path).unwrap();
        assert!(!health.may_suit(&path, 2));
    }

    /// Файл заменили, а мир, который играл из прежнего, узнал о порче позже всех. Приговор прежнему не снимает приговора с того, что лежит теперь, и наоборот: иначе «Update» принял бы испорченный
    /// файл за целый и не тронул его.
    #[test]
    fn a_late_verdict_on_the_former_file_spares_the_new_one() {
        let folder = TempDir::new("kept-health-late");
        let path = folder.path().join("one");
        let health = Health::default();
        fs::write(&path, "first").unwrap();
        let first = now(&path);
        fs::write(&path, "second, and it is spoiled").unwrap();
        health.has_trouble(&path, now(&path), &spoiling());
        health.has_trouble(&path, first, &spoiling());
        assert!(health.is_spoiled(&path) && health.is_rejected(&path, first));

        fs::write(&path, "third, and it is as good as it can be").unwrap();
        health.is_whole_now(&path, now(&path));
        assert!(
            health.is_rejected(&path, first),
            "играющему из прежнего не поверят"
        );
        health.has_trouble(&path, first, &spoiling());
        assert!(health.is_whole(&path, now(&path)));
    }

    /// Из файла, который заменили, больше не играют, но испорченным его не зовут: вернётся на своё место — на него посмотрят снова. А о диске, который не ответил, не запоминают ничего.
    #[test]
    fn a_replaced_file_is_not_a_spoiled_one() {
        let folder = TempDir::new("kept-health-gone");
        let path = folder.path().join("one");
        let health = Health::default();
        fs::write(&path, "first").unwrap();
        let first = now(&path);
        health.has_trouble(&path, first, &io::ErrorKind::PermissionDenied.into());
        assert!(!health.is_rejected(&path, first));
        health.has_trouble(&path, first, &replaced());
        assert!(health.is_rejected(&path, first) && !health.is_spoiled(&path));
        assert!(health.may_suit(&path, 1));
    }

    /// Копия той же длины и с тем же временем — другой файл.
    #[cfg(unix)]
    #[test]
    fn a_twin_with_the_same_time_is_another_file() {
        let folder = TempDir::new("kept-health-twin");
        let [path, twin] = ["one", "twin"].map(|name| folder.path().join(name));
        fs::write(&path, "first").unwrap();
        fs::write(&twin, "other").unwrap();
        let first = now(&path);
        let same_time = fs::metadata(&path).unwrap().modified().unwrap();
        let twin_file = File::options().write(true).open(&twin).unwrap();
        twin_file.set_modified(same_time).unwrap();
        fs::rename(&twin, &path).unwrap();
        assert_ne!(now(&path), first);
    }
}
