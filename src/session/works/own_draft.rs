//! Черновик, который знает, что он свой.
//!
//! Имя у него своё, но под этим именем к концу работы мог оказаться и чужой файл: его положил человек, другая программа или сам диск, которого переключили. Убрать
//! его значило бы стереть чужое. Поэтому черновик помнит, которым файлом он был заведён ([`FileIdentity`]), и убирают его, только если это до сих пор он. Не узнать —
//! файл остаётся: лишний лучше пропавшего.
use super::{draft_book::remove, tools::FileLook};
use document::file_identity::FileIdentity;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

/// Бросили — файла нет, если он всё ещё свой.
pub(super) struct OwnDraft {
    path: PathBuf,
    /// Каким файлом он заведён. `None` — система о нём не сказала.
    created: Option<FileIdentity>,
    body: Body,
}

/// По чему ещё узнают свой файл, кроме номера: номер ушедшего диск отдаёт следующему.
enum Body {
    /// Пока файл открыт, его номера не займёт никто.
    Open(File),
    /// Каким его дописали. Открытым дальше не держат: готовых файлов у одной работы бывают и тысячи.
    Written(FileLook),
}

impl OwnDraft {
    /// Заводит пустой файл. Лежит там что-нибудь — ошибка.
    pub fn create(path: PathBuf) -> io::Result<Self> {
        let file = File::create_new(&path)?;
        Ok(Self {
            path,
            created: FileIdentity::of(&file),
            body: Body::Open(file),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub const fn created(&self) -> Option<&FileIdentity> {
        self.created.as_ref()
    }

    /// Лежит ли под этим именем до сих пор свой файл. `false` — чужой, никакого или не узнать.
    pub fn is_ours(&self) -> bool {
        let Some((created, now)) = self.created.zip(FileIdentity::at(&self.path)) else {
            return false;
        };
        let is_known = match &self.body {
            Body::Open(_) => true,
            Body::Written(look) => created.is_surely(&now) || look.is_same(),
        };
        is_known && created == now
    }

    /// Дописан, и вот каким.
    pub fn written(&mut self, look: FileLook) {
        self.body = Body::Written(look);
    }

    /// Не писали ли в него с тех пор, как он дописан, и он ли это вообще.
    pub fn is_as_written(&self) -> bool {
        match &self.body {
            Body::Open(_) => false,
            Body::Written(look) => look.is_same(),
        }
    }

    /// Открывает его и сверяет, он ли это: между взглядом на имя и этим мигом файл могли подменить.
    pub fn open(&self) -> io::Result<File> {
        let file = File::open(&self.path)?;
        if self.created.is_some() && FileIdentity::of(&file) == self.created {
            return Ok(file);
        }
        let why = "на месте черновика уже другой файл";
        Err(io::Error::new(io::ErrorKind::InvalidData, why))
    }

    /// Снова держит его открытым: каким он встал на место, узнают у него самого, а не у того, что лежит там мгновением позже.
    pub fn hold(&mut self, file: File) {
        self.body = Body::Open(file);
    }

    /// Каким он лежит теперь на своём новом месте. Зовут после [`hold`](Self::hold) и переезда.
    pub fn look_at(&self, place: PathBuf) -> FileLook {
        match &self.body {
            Body::Open(file) => FileLook::of(place, file),
            Body::Written(_) => FileLook::at(place),
        }
    }

    /// Убирает его, если он ещё здесь и ещё свой. После переезда здесь обычно пусто, но диск, который переезжать без замены не умеет, оставляет и второе имя.
    pub fn remove(&self) {
        if self.is_ours() {
            remove(&self.path);
        } else if self.path.symlink_metadata().is_ok() {
            eprintln!("{} оставлен: это уже не наш черновик", self.path.display());
        }
    }
}

impl Drop for OwnDraft {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Убирает черновик упавшего запуска. Открытым его с тех пор никто не держал, поэтому одного номера мало: нужен и миг, когда файл появился.
pub(super) fn sweep_away(draft: &Path, created: Option<&FileIdentity>) {
    let now = FileIdentity::at(draft);
    if created
        .zip(now)
        .is_some_and(|(created, now)| created.is_surely(&now))
    {
        remove(draft);
    }
}
