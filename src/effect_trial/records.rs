//! Итоги проб на диске. Это кеш: его можно удалить, и пробы пройдут снова.
use super::Outcome;
use crate::atomic_file;
use effect_catalog::Fingerprint;
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, TryLockError},
    io::{Error, ErrorKind, Result},
    path::PathBuf,
};

/// Растёт, когда меняются правила пробы, защита шейдеров или вид записи: прежним итогам верить
/// уже нельзя.
const RULES_VERSION: u32 = 3;
const LOCK_FILE: &str = "lock";

/// Что известно об эффекте.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Record {
    /// Метка ставится до первого обращения к видеокарте.
    Started,
    Finished(Outcome),
}

/// Папка итогов одной видеокарты с одним драйвером.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Records {
    folder: PathBuf,
}

/// Пока он жив, другая проба на этой видеокарте не начнётся. Замок снимает и гибель процесса.
pub(super) struct TrialLock(#[expect(dead_code, reason = "замок держится, пока открыт файл")] File);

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

    fn path(&self, effect: Fingerprint) -> PathBuf {
        self.folder.join(format!("{effect}.json"))
    }

    /// `None`: пробы ещё не было.
    pub(super) fn read(&self, effect: Fingerprint) -> Result<Option<Record>> {
        let bytes = match std::fs::read(self.path(effect)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(Error::from)
    }

    /// Запись доходит до диска раньше, чем функция вернётся: после сбоя метка обязана остаться.
    pub(super) fn write(&self, effect: Fingerprint, record: &Record) -> Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let bytes = serde_json::to_vec(record)?;
        atomic_file::replace(&self.path(effect), &bytes).map(|_| ())
    }

    pub(super) fn forget(&self, effect: Fingerprint) -> Result<()> {
        match std::fs::remove_file(self.path(effect)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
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

    /// Идёт ли сейчас чья-нибудь проба.
    pub(super) fn is_busy(&self) -> Result<bool> {
        match self.lock_file()?.try_lock() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}
