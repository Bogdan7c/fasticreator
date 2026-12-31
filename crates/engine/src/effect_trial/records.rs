//! Итоги проб на диске. Это кеш: его можно удалить, и пробы пройдут снова.
//!
//! Замков два, и они о разном. Один — право решать об эффекте ([`Claim`]): оно у одного окна на все программы, и держат его от прочитанной записи до новой.
//! Второй — очередь к видеокарте ([`TrialLock`]): его держит помощник, пока рисует, а редактора к тому мигу может уже не быть.
use super::Outcome;
use crate::atomic_file;
use document::file_lock::{FileLock, NoLock};
use effect_catalog::Fingerprint;
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, TryLockError},
    hash::{BuildHasher, RandomState},
    io::{ErrorKind, Result},
    path::PathBuf,
};

/// Растёт, когда меняются правила пробы, защита шейдеров или вид записи: прежним итогам верить
/// уже нельзя. До шестой версии сорванной могла назваться и удавшаяся проба.
const RULES_VERSION: u32 = 6;
const LOCK_FILE: &str = "lock";

/// Одна попытка проверить эффект. По ней свою метку отличают от чужой: снять можно только свою.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Attempt(u64);

impl Attempt {
    pub(super) fn new() -> Self {
        // Случайность стандартной библиотеки: секрета здесь нет, а двух одинаковых попыток не бывает.
        Self(RandomState::new().hash_one(std::process::id()))
    }
}

/// Что известно об эффекте.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Record {
    /// Метка ставится до первого обращения к видеокарте.
    Started(Attempt),
    Finished(Outcome),
}

/// Папка итогов одной видеокарты с одним драйвером.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Records {
    folder: PathBuf,
}

/// Пока он жив, другая проба на этой видеокарте не начнётся. Замок снимает и гибель процесса.
pub(super) struct TrialLock(#[expect(dead_code, reason = "замок держится, пока открыт файл")] File);

/// Право решать об эффекте. Прочитанное без него ничего не решает: к мигу записи оно могло устареть.
pub(super) struct Claim<'a> {
    records: &'a Records,
    effect: Fingerprint,
    #[expect(dead_code, reason = "право держится, пока жив замок")]
    lock: FileLock,
}

impl Claim<'_> {
    pub(super) fn read(&self) -> Result<Option<Record>> {
        self.records.read(self.effect)
    }

    /// Чем кончилась проба, помощник которой сказать об этом уже не может.
    pub(super) fn finish(&self, outcome: Outcome) -> Result<Outcome> {
        let record = Record::Finished(outcome.clone());
        self.records.write(self.effect, &record)?;
        Ok(outcome)
    }

    /// Попытку остановили, и её помощника больше нет. Метка от неё значила бы, что эффект сорвал работу, а он ни при чём. Чужую метку и готовый итог не трогает.
    /// Видеокарты не ждёт: чья бы проба на ней ни шла, эту метку никто, кроме нас, не меняет.
    pub(super) fn withdraw(&self, attempt: Attempt) -> Result<()> {
        match self.read()? {
            Some(Record::Started(own)) if own == attempt => self.forget(),
            _ => Ok(()),
        }
    }

    pub(super) fn forget(&self) -> Result<()> {
        match std::fs::remove_file(self.records.path(self.effect)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

impl Records {
    /// `card` — название видеокарты и версия драйвера.
    pub(super) fn new(root: PathBuf, card: &str) -> Self {
        let safe = |letter: char| {
            if letter.is_ascii_alphanumeric() {
                letter
            } else {
                '-'
            }
        };
        let card: String = card.chars().map(safe).collect();
        Self {
            folder: root.join(format!("v{RULES_VERSION}-{card}")),
        }
    }

    pub(super) fn path(&self, effect: Fingerprint) -> PathBuf {
        self.folder.join(format!("{effect}.json"))
    }

    /// `None`: пробы ещё не было.
    pub(super) fn read(&self, effect: Fingerprint) -> Result<Option<Record>> {
        let bytes = match std::fs::read(self.path(effect)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            // Испорченный итог не повод отказать эффекту: проба пройдёт заново и ляжет поверх.
            eprintln!("effect: итог пробы не разобран: {error}");
            None
        }))
    }

    /// Запись доходит до диска раньше, чем функция вернётся: после сбоя метка обязана остаться. Пишет помощник под замком видеокарты или окно, у которого есть право.
    pub(super) fn write(&self, effect: Fingerprint, record: &Record) -> Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let bytes = serde_json::to_vec(record)?;
        atomic_file::replace(&self.path(effect), &bytes).map(|_| ())
    }

    /// `None` — право у другого окна: оно решает об этом эффекте прямо сейчас. Никого не ждёт.
    pub(super) fn claim(&self, effect: Fingerprint) -> Result<Option<Claim<'_>>> {
        std::fs::create_dir_all(&self.folder)?;
        match FileLock::take(&self.path(effect)) {
            Ok(lock) => Ok(Some(Claim {
                records: self,
                effect,
                lock,
            })),
            Err(NoLock::Taken) => Ok(None),
            Err(NoLock::Unreadable) => Err(ErrorKind::PermissionDenied.into()),
            Err(NoLock::Unavailable(error)) => Err(error),
        }
    }

    fn lock_file(&self) -> Result<File> {
        std::fs::create_dir_all(&self.folder)?;
        File::create(self.folder.join(LOCK_FILE))
    }

    /// Ждёт, пока закончится чужая проба.
    pub(super) fn lock(&self) -> Result<TrialLock> {
        let file = self.lock_file()?;
        file.lock()?;
        Ok(TrialLock(file))
    }

    /// `None` — на видеокарте идёт чья-то проба.
    pub(super) fn try_lock(&self) -> Result<Option<TrialLock>> {
        let file = self.lock_file()?;
        match file.try_lock() {
            Ok(()) => Ok(Some(TrialLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}
