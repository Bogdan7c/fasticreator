//! Физика на бумаге: файл по всем правилам, но без расчёта. Проверкам уборки, переезда и служб лента ни к чему, а видеокарта у них занята другим.
use super::{
    kept::{TapeOrder, write_draft},
    recording::KeptFile,
    shelf::{EXTENSION, KeptShelf},
    shelved::MontagePhysics,
};
use crate::model::{knowledge::Knowledge, project::Project};
use std::{
    io,
    path::{Path, PathBuf},
};

/// Физика монтажа, какой её записали бы.
pub struct PaperPhysics {
    physics: MontagePhysics,
    document: MontagePhysics,
}

impl PaperPhysics {
    /// `None` — здесь никто не падает.
    pub fn of(project: &Project, knowledge: &Knowledge) -> Option<Self> {
        Some(Self {
            physics: MontagePhysics::of(project, knowledge)?,
            document: MontagePhysics::of_document(project)?,
        })
    }

    /// Куда она легла бы. Собранных тел на бумаге нет, и вторая часть имени у всех одна.
    pub fn place_on(&self, shelf: &KeptShelf) -> Option<PathBuf> {
        let name = format!("{:016x}-{:016x}", self.physics.print().swap_bytes(), 0);
        let folder = shelf.beside_project.as_ref()?;
        Some(folder.join(name).with_extension(EXTENSION))
    }

    pub fn write(&self, draft: &Path) -> io::Result<()> {
        let order = TapeOrder::on_paper(&self.physics, self.document.document_print(), draft);
        let reel = vec![0; order.reel_bytes()];
        write_draft(&order, [reel], &|| ())
    }

    /// Файл на этой полке, если он есть и ему ещё верят.
    pub fn kept_on(&self, shelf: &KeptShelf) -> Option<KeptFile> {
        let path = self.place_on(shelf)?;
        let is_sound = !shelf.health.is_spoiled(&path);
        let tape = is_sound.then(|| shelf.open(&path).ok())??;
        Some(KeptFile(tape))
    }
}
