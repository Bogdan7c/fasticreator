//! Последняя запись настроек. Правило то же, что у проекта ([`crate::ending`]): перемен больше не принимают, о последней уже
//! рассказали, а файл пишет отдельный поток, и дольше срока его не ждут. Не вышло — несохранённое ложится запиской рядом с копиями
//! работы, и следующий запуск вернёт его, если файл за это время не поменял того же сам.
use super::{Known, SettingsHome};
use crate::{
    ending::{DISK_ANSWERS_WITHIN, HURRIED_PLACE_ANSWERS_WITHIN},
    preferences::tree::{at, put, settings_of, tree_of},
    session::project::{LOOKS_EVERY, Lifetime, PLACE_ANSWERS_WITHIN, SafePlaces, in_time},
    terminal::say,
    workspace::{
        WindowMemory, WorkspaceError, WorkspaceSettings,
        patch::{Change, Changes},
        registry::{self, Key},
        words::last_write_text,
    },
};
use kernel::Cause;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    time::{Duration, Instant},
};

/// Чем кончаются имена записок.
const NOTE: &str = ".settings";

/// Сколько запуску ждать записок. Не настройка: исправный диск отвечает за миллисекунды, а с мёртвым окно не должно не открыться.
/// Не дождались — перемены вернутся в следующий раз.
const NOTES_ARE_SOUGHT_WITHIN: Duration = Duration::from_millis(500);

/// Чем последняя запись кончилась.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastWrite {
    InFile,
    /// Перемены ждут следующего запуска в записке.
    Aside {
        why: WorkspaceError,
        note: PathBuf,
        lives: Lifetime,
    },
    /// Их нет нигде, кроме памяти программы.
    Nowhere {
        why: WorkspaceError,
    },
}

/// Последняя запись, которая уже идёт. Окно в это время исчезает, а служба прощается с гостями.
#[must_use = "без ожидания программа кончится раньше записи"]
pub struct LastWriting {
    home: SettingsHome,
    told: Receiver<LastWrite>,
    is_hurried: Arc<AtomicBool>,
}

impl LastWriting {
    pub fn begin(home: &SettingsHome, places: SafePlaces) -> Self {
        let (tell, told) = sync_channel(1);
        let is_hurried = Arc::<AtomicBool>::default();
        let (own, hurry) = (home.clone(), is_hurried.clone());
        let writing = std::thread::Builder::new()
            .name("last-settings".to_owned())
            .spawn(move || {
                let last = own.write_last(&places, &|| hurry.load(Ordering::Acquire));
                // Не дождались — и рассказывать некому.
                drop(tell.send(last));
            });
        if let Err(error) = writing {
            say(format_args!("The settings were not saved: {error}"));
        }
        Self {
            home: home.clone(),
            told,
            is_hurried,
        }
    }

    /// Ждёт её конца и говорит о неудаче тому, кто читает терминал. Просят поторопиться — ждёт меньше. `None` — писать было некому.
    pub fn wait(self, is_hurried: &dyn Fn() -> bool) -> Option<LastWrite> {
        loop {
            match self.told.recv_timeout(LOOKS_EVERY) {
                Ok(last) => {
                    self.home.say_last(&last);
                    return Some(last);
                }
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    if is_hurried() {
                        self.is_hurried.store(true, Ordering::Release);
                    }
                }
            }
        }
    }
}

/// Несохранённое одного запуска.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Note {
    /// Чей это файл настроек: у проверок и у `--workspace` он свой.
    file: PathBuf,
    keys: Vec<Unsaved>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Unsaved {
    key: Key,
    change: Change,
    /// Что в файле стояло, когда меняли. Стоит уже другое — его выбрали позже, и оно новее.
    was: Option<Value>,
}

impl Known {
    /// Чего в файле нет. `None` — всё в нём.
    fn unsaved(&self, file: &Path) -> Option<Note> {
        let keys = self.unwritten.iter().map(|(key, change)| Unsaved {
            key: key.clone(),
            change: change.clone(),
            was: at(&self.in_file, &key.0).cloned(),
        });
        let note = Note {
            file: file.to_owned(),
            keys: keys.collect(),
        };
        (!note.keys.is_empty()).then_some(note)
    }
}

impl SettingsHome {
    /// С этого мига чужим программам отвечают отказом: записать их просьбу уже некому. О том, что приняли раньше, рассказывают
    /// сразу, пока связь с ними есть.
    pub fn stop_accepting(&self) {
        self.known().is_ending = true;
        self.tell();
    }

    /// Программа остаётся: человек передумал или его работе не нашлось места.
    pub fn accept_again(&self) {
        self.known().is_ending = false;
    }

    /// Пишет в файл, а не вышло — кладёт несохранённое в сторону. Диска ждёт не дольше срока.
    fn write_last(&self, places: &SafePlaces, is_hurried: &dyn Fn() -> bool) -> LastWrite {
        let began = Instant::now();
        // Торопят — ждут меньше, но не вовсе: исправному диску довольно и этого, а перемену иначе пришлось бы класть в сторону.
        let patience = || match is_hurried() {
            true => HURRIED_PLACE_ANSWERS_WITHIN,
            false => DISK_ANSWERS_WITHIN,
        };
        let is_over = || began.elapsed() >= patience();
        let home = self.clone();
        let why = match in_time(&is_over, move || home.write_all()) {
            Some(Ok(())) => return LastWrite::InFile,
            Some(Err(why)) => why,
            None => WorkspaceError::Write {
                path: self.0.store.path().map(Path::to_owned).unwrap_or_default(),
                kind: std::io::ErrorKind::TimedOut,
            },
        };
        let Some(file) = self.0.store.absolute() else {
            return LastWrite::Nowhere { why };
        };
        let (note, former) = {
            let known = self.known();
            (known.unsaved(&file), known.aside.clone())
        };
        let Some(note) = note else {
            return LastWrite::InFile;
        };
        let place_waits = || match is_hurried() {
            true => HURRIED_PLACE_ANSWERS_WITHIN,
            false => PLACE_ANSWERS_WITHIN,
        };
        let is_same = |former: &&Aside| former.note == note;
        if let Some(Aside { path, lives, .. }) = former.as_ref().filter(is_same) {
            return LastWrite::Aside {
                why,
                note: path.clone(),
                lives: *lives,
            };
        }
        let Ok(bytes) = serde_json::to_vec_pretty(&note) else {
            return LastWrite::Nowhere { why };
        };
        let name = std::process::id().to_string();
        match places.put_note(&name, NOTE, &bytes.into(), &place_waits) {
            Ok((path, lives)) => {
                let aside = Aside {
                    path: path.clone(),
                    lives,
                    note,
                };
                let former = self.known().aside.replace(aside);
                if let Some(former) = former {
                    in_time(&is_over, move || forget(&former.path));
                }
                LastWrite::Aside {
                    why,
                    note: path,
                    lives,
                }
            }
            Err(_) => LastWrite::Nowhere { why },
        }
    }

    /// Пишет, пока не ляжет всё: за время записи могла выйти ещё одна перемена.
    fn write_all(&self) -> Result<(), WorkspaceError> {
        while !self.known().unwritten.is_empty() {
            self.write_now()?;
        }
        Ok(())
    }

    /// Конец бывает и в два приёма: об одном и том же говорят один раз.
    fn say_last(&self, last: &LastWrite) {
        let former = self.known().said_last.replace(last.clone());
        if former.as_ref() != Some(last)
            && let Some(text) = last_write_text(last)
        {
            say(format_args!("{text}"));
        }
    }

    /// Возвращает то, что прошлый запуск не смог записать. Зовут при запуске, раньше всех, кто по настройкам живёт.
    pub fn bring_back(self, places: &SafePlaces) -> Self {
        let Some(file) = self.0.store.absolute() else {
            return self;
        };
        // Файл не разобрать — и сличать не с чем: записка подождёт, пока его починят.
        if self.known().trouble().is_some() {
            return self;
        }
        let places = places.clone();
        let read = move || {
            let notes = places.notes(NOTE).into_iter();
            // Чужую записку и такую, которой не прочесть, не трогают.
            let ours = notes.filter_map(|path| {
                let note: Note = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
                (note.file == file).then_some((path, note))
            });
            ours.collect::<Vec<_>>()
        };
        let began = Instant::now();
        let is_over = || began.elapsed() >= NOTES_ARE_SOUGHT_WITHIN;
        for (path, note) in in_time(&is_over, read).unwrap_or_default() {
            if self.take_back(note.keys) {
                self.known().brought_back.push(path);
            } else {
                forget(&path);
            }
        }
        self
    }

    /// `false` — брать нечего: файл с тех пор поменял всё это сам.
    fn take_back(&self, keys: Vec<Unsaved>) -> bool {
        let mut known = self.known();
        let (mut settings, mut memory) = (tree_of(&*known.settings), tree_of(&known.memory));
        let mut changes = Changes::new();
        for Unsaved { key, change, was } in keys {
            if at(&known.in_file, &key.0) != was.as_ref() {
                continue;
            }
            // Записку оставила и более новая программа: незнакомого и невозможного не берут.
            let is_about =
                |all: &[registry::Setting]| all.iter().any(|own| key.0.starts_with(&own.key.0));
            let with = |tree: &Value| {
                let mut tree = tree.clone();
                put(&mut tree, &key.0, change.value.clone());
                tree
            };
            if is_about(registry::settings()) {
                let wanted = with(&settings);
                if settings_of::<WorkspaceSettings>(&wanted).is_none() {
                    continue;
                }
                settings = wanted;
            } else if is_about(registry::memory()) {
                let wanted = with(&memory);
                if settings_of::<WindowMemory>(&wanted).is_none() {
                    continue;
                }
                memory = wanted;
            } else {
                continue;
            }
            changes.insert(key, change);
        }
        if changes.is_empty() {
            return false;
        }
        if let Some(memory) = settings_of(&memory) {
            known.memory = memory;
        }
        self.accept_tree(&mut known, &settings, Cause::kernel());
        known.owe(changes, self.0.pace);
        true
    }

    /// Вернулось ли что-то с прошлого запуска. Отвечает один раз: человеку об этом говорят словами.
    pub fn take_return(&self) -> bool {
        let mut known = self.known();
        let is_news = !known.brought_back.is_empty() && !known.is_return_told;
        known.is_return_told |= is_news;
        is_news
    }
}

/// Записка о том, чего в файле нет.
#[derive(Debug, Clone)]
pub(super) struct Aside {
    pub path: PathBuf,
    lives: Lifetime,
    note: Note,
}

/// Записка своё отслужила.
pub(super) fn forget(note: &Path) {
    if let Err(error) = fs::remove_file(note)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        say(format_args!("{} stays: {error}", note.display()));
    }
}
