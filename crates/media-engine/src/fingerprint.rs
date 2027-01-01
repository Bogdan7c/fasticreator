//! По какому признаку узнать, что готовый расчёт сделан именно для этого файла.
use crate::error::{EngineError, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Файл, каким он был, когда из него начали считать.
///
/// Правило для всего, что ложится в кеш по отпечатку: приметы снимают раньше, чем файл открывают, имя готовому дают по ним же, а кладут его, только если файл всё ещё прежний. Иначе
/// посчитанное по старому содержимому нашлось бы по новому: файл под тем же именем могли заменить, пока работала нейросеть.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenFile {
    path: PathBuf,
    number: u64,
}

impl SeenFile {
    /// Ходит на диск.
    pub fn of(path: &Path) -> Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            number: Fingerprint::of_file(path)?.number(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Начало имени того, что посчитали по этому файлу.
    pub(crate) const fn print(&self) -> Fingerprint {
        Fingerprint(self.number)
    }

    pub(crate) const fn number(&self) -> u64 {
        self.number
    }

    /// Тот ли это ещё файл. Прочитанное до этого вопроса тогда целиком о нём. Ходит на диск.
    pub(crate) fn check(&self) -> Result<()> {
        if Self::of(&self.path)? == *self {
            Ok(())
        } else {
            Err(EngineError::SourceChanged(self.path.clone()))
        }
    }

    /// Файл, которого на диске нет: проверкам важно только, прежний он или уже другой.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pretend(path: &Path, version: u64) -> Self {
        Self {
            path: path.to_owned(),
            number: version,
        }
    }
}

/// Отпечаток FNV-1a. Стандартный хеш не годится: он вправе смениться с новой версией Rust.
pub(crate) struct Fingerprint(u64);

impl Default for Fingerprint {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fingerprint {
    /// Отпечаток пути, размера и времени изменения файла. Это правило всех кешей программы: ролик, который подменили другим того же размера и с тем же временем, по нему не
    /// отличить. Читать ради этого весь файл каждый раз дороже самой беды.
    fn of_file(source: &Path) -> Result<Self> {
        let about = fs::metadata(source).map_err(|error| EngineError::open(source, error))?;
        let changed = about
            .modified()
            .ok()
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .unwrap_or_default();
        let mut mark = Self::default();
        mark.add(source.as_os_str().as_encoded_bytes());
        mark.add(&about.len().to_le_bytes());
        mark.add(&changed.as_nanos().to_le_bytes());
        Ok(mark)
    }

    pub(crate) const fn number(&self) -> u64 {
        self.0
    }

    /// Имя папки с этим отпечатком.
    pub(crate) fn name(&self) -> String {
        format!("{:016x}", self.0)
    }

    pub(crate) fn add(&mut self, bytes: &[u8]) {
        // Длина отделяет соседние части друг от друга.
        for byte in (bytes.len() as u64).to_le_bytes().iter().chain(bytes) {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}
