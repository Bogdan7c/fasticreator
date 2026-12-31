//! Итоги проб на диске. Это кеш: его можно удалить, и пробы пройдут снова.
use super::Outcome;
use crate::atomic_file;
use effect_catalog::Fingerprint;
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, TryLockError},
    io::{Error, ErrorKind, Result},
    path::PathBuf,
    time::{Duration, Instant},
};

/// Растёт, когда меняются правила пробы, защита шейдеров или вид записи: прежним итогам верить
/// уже нельзя.
const RULES_VERSION: u32 = 5;
const LOCK_FILE: &str = "lock";
/// Сколько ждать замка, чтобы убрать метку остановленной пробы. Убитый помощник отпускает его сразу, и дольше ждут только чужую пробу.
const LOCK_IS_FREED_WITHIN: Duration = Duration::from_millis(500);
const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(5);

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

    /// Пробу остановили на полпути, и её помощника уже нет. Метка от неё значила бы, что эффект сорвал работу, а он ни при чём. Под замком другого помощника её не
    /// трогают: он мог начать ту же пробу заново, и метка уже его.
    pub(super) fn forget_mark(&self, effect: Fingerprint) -> Result<()> {
        let file = self.lock_file()?;
        let deadline = Instant::now() + LOCK_IS_FREED_WITHIN;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(LOCK_CHECK_INTERVAL);
                }
                Err(TryLockError::WouldBlock) => return Ok(()),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        match self.read(effect)? {
            Some(Record::Started) => self.forget(effect),
            Some(Record::Finished(_)) | None => Ok(()),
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
