//! Готовое, которое ждёт своего места.
//!
//! Служба пишет черновик рядом с местом и на этом кончает: само место ему даёт образец, когда ядро разрешило ([`publish`]). До этого мига работу
//! можно отменить, а вход у неё может устареть, и тогда черновик исчезает, как будто его не было. После — уже нельзя: имя у файла настоящее.
use kernel::{NotPublished, reasons};
use protocol::{Refusal, RefusalCode};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Что встанет на место. Брошенное убирает за собой само: что именно, знает тот, кто его писал.
pub trait Draft: Send {
    /// Готовит к переезду всё небыстрое. Работу в этот миг ещё можно отменить.
    fn settle(&mut self) -> Result<(), Refusal> {
        Ok(())
    }

    /// Занимает место. Зовёт только образец.
    fn publish(self: Box<Self>) -> Result<(), Refusal>;
}

/// Ставит готовое на место, если `begin` разрешит. Нет — черновики исчезают.
pub(super) fn publish(
    mut drafts: Vec<Box<dyn Draft>>,
    begin: impl FnOnce() -> Result<(), NotPublished>,
) -> Result<(), NotPublished> {
    let mut settled = drafts.iter_mut();
    settled
        .try_for_each(|draft| draft.settle())
        .map_err(NotPublished::Refused)?;
    begin()?;
    let mut drafts = drafts.into_iter();
    drafts
        .try_for_each(Draft::publish)
        .map_err(NotPublished::Refused)
}

/// Черновики одного запуска различают по счёту: зависший поток, который очнётся позже, чужого не тронет.
static LAST: AtomicU64 = AtomicU64::new(0);

/// Файл, который пишут рядом с его местом. Прежний, если он там был, заменяется целиком.
pub struct DraftFile {
    draft: PathBuf,
    place: PathBuf,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "первой понадобится службе, которая пишет файлы")
)]
impl DraftFile {
    /// Заводит пустой черновик в папке этого места. Расширение у него то же: по нему выбирают формат.
    pub fn beside(place: &Path) -> Result<Self, Refusal> {
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let mut name = format!(".draft-{}-{number}", std::process::id());
        if let Some(extension) = place.extension() {
            name = format!("{name}.{}", extension.to_string_lossy());
        }
        let own = Self {
            draft: place.with_file_name(name),
            place: place.to_owned(),
        };
        let folder = place.parent().unwrap_or(Path::new("."));
        let made = fs::create_dir_all(folder).and_then(|()| File::create_new(&own.draft));
        made.map_err(|error| not_written(&own.draft, &error))?;
        Ok(own)
    }

    /// Куда писать.
    pub fn path(&self) -> &Path {
        &self.draft
    }
}

impl Draft for DraftFile {
    /// Имя обещает, что внутри всё на месте, поэтому сначала данные доходят до диска.
    fn settle(&mut self) -> Result<(), Refusal> {
        let synced = File::open(&self.draft).and_then(|file| file.sync_all());
        synced.map_err(|error| not_written(&self.draft, &error))
    }

    fn publish(self: Box<Self>) -> Result<(), Refusal> {
        let moved = fs::rename(&self.draft, &self.place);
        moved.map_err(|error| not_written(&self.place, &error))
    }
}

impl Drop for DraftFile {
    fn drop(&mut self) {
        match fs::remove_file(&self.draft) {
            // Черновик занял своё место.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => eprintln!("Черновик {} не убран: {error}", self.draft.display()),
            Ok(()) => {}
        }
    }
}

/// Слова системы с путями остаются владельцу, а заказчику — вид беды.
fn not_written(place: &Path, error: &io::Error) -> Refusal {
    eprintln!("{} не записан: {error}", place.display());
    Refusal::new(RefusalCode::Failed)
        .because(reasons::RESULT_NOT_STORED)
        .with("why", error.kind().to_string())
}
