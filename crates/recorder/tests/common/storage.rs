//! Хранилище в памяти с управляемыми бедами.
use recorder::{Claim, Sink, Storage, Storages, StoredFile};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, SystemTime},
};

#[derive(Default)]
struct Inner {
    folders: BTreeMap<PathBuf, BTreeMap<String, File>>,
    /// Сколько байт вмещает носитель.
    capacity: Option<usize>,
    /// Каждая запись стоит на месте, пока её не отпустят.
    is_stuck: bool,
    delay: Duration,
    is_broken: bool,
    panics: bool,
    /// Удаление этих файлов не удаётся.
    undeletable: Vec<String>,
    /// Эти файлы не открываются.
    unreadable: Vec<String>,
    /// Файлы с таким концом имени не заводятся.
    uncreatable: Option<&'static str>,
    /// Обращения любого рода.
    calls: usize,
    /// Папки, в которые сейчас пишут.
    claimed: BTreeSet<PathBuf>,
    /// Сколько раз дожидались носителя.
    settles: usize,
    /// Наибольший размер журнала в папке за всё время. Отметки о сбережённом не в счёт: в квоту они не входят.
    peak: BTreeMap<PathBuf, usize>,
}

#[derive(Clone)]
struct File {
    bytes: Vec<u8>,
    /// Столько байт пережило бы пропажу питания.
    settled: usize,
    modified: SystemTime,
}

/// Копии — одно и то же хранилище.
#[derive(Clone, Default)]
pub struct FakeStorages(Arc<(Mutex<Inner>, Condvar)>);

type Change<'a, Answer> = &'a mut dyn FnMut(&mut Inner) -> Answer;

impl FakeStorages {
    fn change<Answer>(&self, mut change: impl FnMut(&mut Inner) -> Answer) -> Answer {
        let answer = change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
        answer
    }

    pub fn set_capacity(&self, bytes: Option<usize>) {
        self.change(|inner| inner.capacity = bytes);
    }

    pub fn set_stuck(&self, is_stuck: bool) {
        self.change(|inner| inner.is_stuck = is_stuck);
    }

    pub fn set_delay(&self, delay: Duration) {
        self.change(|inner| inner.delay = delay);
    }

    pub fn set_broken(&self, is_broken: bool) {
        self.change(|inner| inner.is_broken = is_broken);
    }

    pub fn set_panicking(&self) {
        self.change(|inner| inner.panics = true);
    }

    pub fn forbid_removing(&self, name: &str) {
        self.change(|inner| inner.undeletable.push(name.to_owned()));
    }

    /// С этого мига не открываются только названные файлы.
    pub fn forbid_opening(&self, names: Vec<String>) {
        self.change(|inner| inner.unreadable = names.clone());
    }

    /// С этого мига не заводятся файлы с таким концом имени.
    pub fn forbid_creating(&self, ending: Option<&'static str>) {
        self.change(|inner| inner.uncreatable = ending);
    }

    pub fn calls(&self) -> usize {
        self.change(|inner| inner.calls)
    }

    pub fn settles(&self) -> usize {
        self.change(|inner| inner.settles)
    }

    /// Файлы, которые пропажа питания оборвала бы.
    pub fn unsettled(&self, folder: &str) -> Vec<String> {
        self.change(|inner| {
            let files = inner.folders.get(Path::new(folder)).into_iter().flatten();
            let unsettled = files.filter(|(_, file)| file.settled < file.bytes.len());
            unsettled.map(|(name, _)| name.clone()).collect()
        })
    }

    pub fn delete(&self, folder: &str, name: &str) {
        self.change(|inner| {
            let folder = inner.folders.get_mut(Path::new(folder));
            assert!(folder.is_some_and(|folder| folder.remove(name).is_some()));
        });
    }

    pub fn peak(&self, folder: &str) -> usize {
        let folder = Path::new(folder);
        self.change(|inner| inner.peak.get(folder).copied().unwrap_or_default())
    }

    pub fn put(&self, folder: &str, name: &str, bytes: Vec<u8>, modified: SystemTime) {
        let file = File {
            settled: bytes.len(),
            bytes,
            modified,
        };
        self.change(|inner| {
            let folder = inner.folders.entry(folder.into()).or_default();
            folder.insert(name.to_owned(), file.clone());
        });
    }

    pub fn names(&self, folder: &str) -> Vec<String> {
        files_of(self, folder).into_keys().collect()
    }

    pub fn folders(&self) -> Vec<PathBuf> {
        self.change(|inner| inner.folders.keys().cloned().collect())
    }

    /// Обращение, которое задевают беды носителя.
    fn call<Answer>(&self, act: Change<io::Result<Answer>>) -> io::Result<Answer> {
        let (inner, released) = &*self.0;
        let mut inner = inner.lock().unwrap();
        inner.calls += 1;
        while inner.is_stuck {
            inner = released.wait(inner).unwrap();
        }
        if inner.panics {
            drop(inner);
            panic!("хранилище упало");
        }
        let delay = inner.delay;
        if !delay.is_zero() {
            drop(inner);
            std::thread::sleep(delay);
            inner = self.0.0.lock().unwrap();
        }
        if inner.is_broken {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "/secret/path"));
        }
        act(&mut inner)
    }
}

/// Файлы папки с содержимым.
pub fn files_of(storages: &FakeStorages, folder: &str) -> BTreeMap<String, Vec<u8>> {
    storages.change(|inner| {
        let files = inner.folders.get(Path::new(folder)).into_iter().flatten();
        files
            .map(|(name, file)| (name.clone(), file.bytes.clone()))
            .collect()
    })
}

struct Folder {
    storages: FakeStorages,
    path: PathBuf,
}

struct OpenFile {
    storages: FakeStorages,
    folder: PathBuf,
    name: String,
}

fn not_found() -> io::Error {
    io::ErrorKind::NotFound.into()
}

impl Write for OpenFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.storages.call(&mut |inner| {
            let used: usize = inner
                .folders
                .values()
                .flat_map(BTreeMap::values)
                .map(|file| file.bytes.len())
                .sum();
            let room = inner
                .capacity
                .map_or(usize::MAX, |most| most.saturating_sub(used));
            // Как настоящий диск: влезло сколько влезло, а следующая запись отказала.
            let fits = bytes.len().min(room);
            if fits == 0 && !bytes.is_empty() {
                return Err(io::ErrorKind::StorageFull.into());
            }
            let folder = inner.folders.get_mut(&self.folder).ok_or_else(not_found)?;
            let file = folder.get_mut(&self.name).ok_or_else(not_found)?;
            file.bytes.extend_from_slice(&bytes[..fits]);
            file.modified = SystemTime::now();
            let journal = folder.iter().filter(|(name, _)| !name.ends_with(".fckept"));
            let size: usize = journal.map(|(_, file)| file.bytes.len()).sum();
            let peak = inner.peak.entry(self.folder.clone()).or_default();
            *peak = size.max(*peak);
            Ok(fits)
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Sink for OpenFile {
    fn settle(&mut self) -> io::Result<()> {
        self.storages.call(&mut |inner| {
            inner.settles += 1;
            let folder = inner.folders.get_mut(&self.folder).ok_or_else(not_found)?;
            let file = folder.get_mut(&self.name).ok_or_else(not_found)?;
            file.settled = file.bytes.len();
            Ok(())
        })
    }
}

/// Отметка о занятой папке: гибель пишущего её снимает.
struct Claimed {
    storages: FakeStorages,
    folder: PathBuf,
}

impl Drop for Claimed {
    fn drop(&mut self) {
        self.storages
            .change(|inner| inner.claimed.remove(&self.folder));
    }
}

impl Storage for Folder {
    fn claim(&mut self) -> io::Result<Claim> {
        let is_ours = self
            .storages
            .call(&mut |inner| Ok(inner.claimed.insert(self.path.clone())))?;
        Ok(if is_ours {
            Claim::Ours(Box::new(Claimed {
                storages: self.storages.clone(),
                folder: self.path.clone(),
            }))
        } else {
            Claim::Busy
        })
    }

    fn files(&mut self) -> io::Result<Vec<StoredFile>> {
        self.storages.call(&mut |inner| {
            let files = inner.folders.get(&self.path).into_iter().flatten();
            let files = files.map(|(name, file)| StoredFile {
                name: name.clone(),
                bytes: file.bytes.len() as u64,
                modified: Some(file.modified),
            });
            Ok(files.collect())
        })
    }

    fn create(&mut self, name: &str) -> io::Result<Box<dyn Sink>> {
        self.storages.call(&mut |inner| {
            if inner
                .uncreatable
                .is_some_and(|ending| name.ends_with(ending))
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let folder = inner.folders.entry(self.path.clone()).or_default();
            if folder.contains_key(name) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            let file = File {
                bytes: Vec::new(),
                settled: 0,
                modified: SystemTime::now(),
            };
            folder.insert(name.to_owned(), file);
            Ok(())
        })?;
        Ok(Box::new(OpenFile {
            storages: self.storages.clone(),
            folder: self.path.clone(),
            name: name.to_owned(),
        }))
    }

    fn open(&mut self, name: &str) -> io::Result<Box<dyn Read>> {
        self.storages.call(&mut |inner| {
            if inner.unreadable.iter().any(|own| own == name) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let folder = inner.folders.get(&self.path).ok_or_else(not_found)?;
            let file = folder.get(name).ok_or_else(not_found)?;
            Ok(Box::new(io::Cursor::new(file.bytes.clone())) as Box<dyn Read>)
        })
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.storages.call(&mut |inner| {
            if inner.undeletable.iter().any(|kept| kept == name) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            if let Some(folder) = inner.folders.get_mut(&self.path) {
                folder.remove(name);
            }
            Ok(())
        })
    }
}

impl Storages for FakeStorages {
    fn folder(&self, path: &Path) -> io::Result<Box<dyn Storage>> {
        self.call(&mut |_| Ok(()))?;
        Ok(Box::new(Folder {
            storages: self.clone(),
            path: path.to_path_buf(),
        }))
    }

    fn is_taken(&self, path: &Path) -> io::Result<bool> {
        self.call(&mut |inner| Ok(inner.folders.contains_key(path)))
    }

    fn create_folder(&self, path: &Path) -> io::Result<Box<dyn Storage>> {
        self.call(&mut |inner| {
            if inner.folders.contains_key(path) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            inner.folders.insert(path.to_path_buf(), BTreeMap::new());
            Ok(())
        })?;
        self.folder(path)
    }

    fn publish(&self, ready: &Path, target: &Path) -> io::Result<()> {
        self.call(&mut |inner| {
            if inner.folders.contains_key(target) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            let folder = inner.folders.remove(ready).ok_or_else(not_found)?;
            inner.folders.insert(target.to_path_buf(), folder);
            Ok(())
        })
    }

    fn remove_empty(&self, path: &Path) -> io::Result<()> {
        // Уборка удаётся и на полном носителе.
        self.change(|inner| match inner.folders.get(path) {
            Some(files) if !files.is_empty() => Err(io::ErrorKind::DirectoryNotEmpty.into()),
            _ => {
                inner.folders.remove(path);
                Ok(())
            }
        })
    }
}
