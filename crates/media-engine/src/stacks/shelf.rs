//! Готовые склейки на диске. Одна склейка — папка с роликом и его описанием; под своим именем она
//! появляется только целиком.
use super::{StackPrint, Survey};
use crate::{
    error::{EngineError, Result},
    used_mark::mark_as_used,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

pub(super) const FILM: &str = "film";
const ABOUT: &str = "about";
/// Пустой файл в папке ролика, который перестал подходить открытому монтажу. Время файла — когда
/// это случилось: уборка по нему решает, пора ли удалять.
pub const OUTDATED_MARK: &str = "outdated";

/// Что записано в ролике.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct About {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) frames: usize,
    /// Кадр закрыт целиком: пустых мест, сквозь которые что-то видно, в нём нет.
    pub(crate) is_solid: bool,
}

/// Готовая склейка.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stack {
    pub(crate) film: Arc<Path>,
    pub(crate) about: About,
}

#[derive(Default)]
struct Known {
    ready: HashMap<StackPrint, Stack>,
    /// Какими уже пользовались в этом запуске: отметка об этом на диске ставится один раз.
    used: HashSet<StackPrint>,
    /// Что понадобилось открытому монтажу в этом запуске.
    needed: HashSet<StackPrint>,
    /// Ролики мельче не показываем: их делали, пока хватало меньшего размера.
    least_width: u32,
    /// Растёт с каждой переменой: по нему видно, что картинку пора собрать заново.
    edition: u64,
}

impl Known {
    fn find(&self, print: StackPrint) -> Option<&Stack> {
        let stack = self.ready.get(&print)?;
        (stack.about.width >= self.least_width).then_some(stack)
    }

    /// Уборка первым выбрасывает давно забытое, поэтому нужное отмечаем, раз за запуск.
    fn mark_as_used(&mut self, print: StackPrint) {
        let Some(stack) = self.ready.get(&print) else {
            return;
        };
        if self.used.insert(print) {
            mark_as_used(&stack.film.with_file_name(ABOUT));
        }
    }
}

/// Полка готовых склеек. Копия дешёвая и указывает на ту же полку.
#[derive(Clone)]
pub struct StackShelf {
    folder: Arc<Path>,
    known: Arc<Mutex<Known>>,
}

impl PartialEq for StackShelf {
    /// Равны указатели на одну и ту же полку, а не похожие полки.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.known, &other.known)
    }
}

impl std::fmt::Debug for StackShelf {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "StackShelf({})", self.folder.display())
    }
}

impl StackShelf {
    /// Полка в папке `folder`. Папки может ещё не быть.
    pub fn open(folder: PathBuf) -> Self {
        let shelf = Self {
            folder: folder.into(),
            known: Arc::default(),
        };
        shelf.look_again();
        shelf
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Перечитывает папку: её могли почистить.
    pub fn look_again(&self) {
        let ready = read_all(&self.folder).unwrap_or_else(|error| {
            eprintln!("Готовые кадры не прочитаны: {error}");
            HashMap::new()
        });
        let mut known = self.known();
        if known.ready != ready {
            known.ready = ready;
            known.edition += 1;
        }
    }

    /// Склейка легла на диск: её записал другой процесс.
    pub fn arrived(&self, print: StackPrint) {
        if let Some(stack) = read(&self.folder_of(print)) {
            let mut known = self.known();
            known.ready.insert(print, stack);
            known.edition += 1;
        }
    }

    pub fn has(&self, print: StackPrint) -> bool {
        self.known().find(print).is_some()
    }

    /// Ролики мельче `width` больше не годятся: на их месте сделают новые.
    pub fn accept_from_width(&self, width: u32) {
        let mut known = self.known();
        if known.least_width != width {
            known.least_width = width;
            known.edition += 1;
        }
    }

    /// Открыли другой монтаж: ненужное ему не устарело, а просто чужое.
    pub fn forget_montage(&self) {
        self.known().needed.clear();
    }

    /// Помечает ролики, которые открытому монтажу были нужны и перестали. Понадобились снова —
    /// например, правку отменили — пометка снимается.
    pub fn keep_needed(&self, survey: &Survey) {
        let wanted: HashSet<StackPrint> = survey.prints().collect();
        let mut known = self.known();
        let ready: Vec<StackPrint> = known.ready.keys().copied().collect();
        for print in ready {
            let mark = self.folder_of(print).join(OUTDATED_MARK);
            let outcome = if wanted.contains(&print) {
                if !known.needed.insert(print) {
                    continue;
                }
                known.mark_as_used(print);
                match fs::remove_file(mark) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    outcome => outcome,
                }
            } else if known.needed.remove(&print) {
                fs::write(mark, [])
            } else {
                continue;
            };
            if let Err(error) = outcome {
                eprintln!("Пометка готовых кадров не поменялась: {error}");
            }
        }
    }

    /// Номер последней перемены на полке.
    pub fn edition(&self) -> u64 {
        self.known().edition
    }

    /// Ролик не прочитался. Больше его не предлагаем, а на его месте сделают новый.
    pub(crate) fn lost(&self, print: StackPrint) {
        let mut known = self.known();
        if known.ready.remove(&print).is_some() {
            known.edition += 1;
            drop(known);
            if let Err(error) = fs::remove_dir_all(self.folder_of(print)) {
                eprintln!("Негодный ролик не убран: {error}");
            }
        }
    }

    /// Склейка для показа.
    pub(crate) fn take(&self, print: StackPrint) -> Option<Stack> {
        let mut known = self.known();
        let stack = known.find(print)?.clone();
        known.mark_as_used(print);
        Some(stack)
    }

    pub(super) fn folder_of(&self, print: StackPrint) -> PathBuf {
        self.folder.join(format!("{:016x}", print.0))
    }

    /// Кладёт дописанный ролик на место.
    pub(super) fn put(&self, print: StackPrint, about: About, unfinished: &Path) -> Result<()> {
        let target = self.folder_of(print);
        let failure = |error: std::io::Error| EngineError::Output {
            path: target.clone(),
            reason: error.to_string(),
        };
        let text = serde_json::to_vec(&about).map_err(|error| failure(error.into()))?;
        fs::write(unfinished.join(ABOUT), text).map_err(failure)?;
        // Здесь мог лежать такой же ролик меньшего размера.
        match fs::remove_dir_all(&target) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(failure(error));
            }
            _ => {}
        }
        fs::rename(unfinished, &target).map_err(failure)?;
        self.arrived(print);
        Ok(())
    }
}

fn read(folder: &Path) -> Option<Stack> {
    let about = serde_json::from_slice(&fs::read(folder.join(ABOUT)).ok()?).ok()?;
    let film = folder.join(FILM);
    film.is_file().then(|| Stack {
        film: film.into(),
        about,
    })
}

fn read_all(folder: &Path) -> std::io::Result<HashMap<StackPrint, Stack>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        entries => entries?,
    };
    let mut ready = HashMap::new();
    for entry in entries {
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        // Недописанное и чужое так не называется.
        let print = name
            .filter(|name| name.len() == 16)
            .and_then(|name| u64::from_str_radix(name, 16).ok());
        if let Some((print, stack)) = print.zip(read(&path)) {
            ready.insert(StackPrint(print), stack);
        }
    }
    Ok(ready)
}
