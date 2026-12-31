//! По какому признаку узнать, что готовый расчёт сделан именно для этого файла.
use crate::error::{EngineError, Result};
use std::{fs, path::Path, time::SystemTime};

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
    pub(crate) fn of_file(source: &Path) -> Result<Self> {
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
