//! Приметы файла: который это файл, какого он размера и когда менялся. По ним, не читая содержимого, узнают, что с прошлого взгляда
//! его кто-то записал.
use std::{
    fs::{self, Metadata},
    path::Path,
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    size: u64,
    modified: Option<SystemTime>,
    /// Устройство, номер файла на нём и время, которого программы не подделывают.
    #[cfg(unix)]
    place: (u64, u64, i64, i64),
}

impl FileStamp {
    pub fn of(file: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Self {
            size: file.len(),
            // Диск времени может и не знать: тогда судят по остальному.
            modified: file.modified().ok(),
            #[cfg(unix)]
            place: (file.dev(), file.ino(), file.ctime(), file.ctime_nsec()),
        }
    }

    /// Те же приметы одной строкой: ими меняются тот, кто файл видел, и тот, кто за него возьмётся. Разбирать её незачем, только сравнить.
    pub fn written_out(&self) -> String {
        let since = |time: SystemTime| time.duration_since(SystemTime::UNIX_EPOCH);
        let modified = self.modified.and_then(|time| since(time).ok());
        let own = format!("{}/{:?}", self.size, modified.map(|own| own.as_nanos()));
        #[cfg(unix)]
        let own = format!("{own}/{:?}", self.place);
        own
    }

    /// На каком устройстве лежит файл. `None` — система этого не говорит.
    pub const fn device(&self) -> Option<u64> {
        #[cfg(unix)]
        return Some(self.place.0);
        #[cfg(not(unix))]
        None
    }

    /// Приметы того, что лежит там сейчас. `None` — файла нет или диск о нём не говорит.
    pub fn at(path: &Path) -> Option<Self> {
        fs::metadata(path).ok().as_ref().map(Self::of)
    }
}
