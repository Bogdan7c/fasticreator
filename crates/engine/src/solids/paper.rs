//! Физика на бумаге: файл по всем правилам, но без расчёта. Проверкам уборки, переезда и служб лента ни к чему, а видеокарта у них занята другим.
use super::{
    kept::{TapeOrder, write_draft},
    recording::KeptFile,
    shelf::{EXTENSION, KeptShelf},
    shelved::{DocumentPrint, MontagePhysics},
    standing::CountedOn,
};
use crate::model::{knowledge::Knowledge, project::Project};
use std::{
    io,
    path::{Path, PathBuf},
};

/// Физика монтажа, какой её записали бы.
pub struct PaperPhysics {
    physics: MontagePhysics,
    document: DocumentPrint,
    /// Какими вышли силуэты: документ о них молчит, а падение от них другое.
    outlines: u64,
}

impl PaperPhysics {
    /// `None` — здесь никто не падает.
    pub fn of(project: &Project, knowledge: &Knowledge) -> Option<Self> {
        Some(Self {
            physics: MontagePhysics::of(project, knowledge)?,
            document: MontagePhysics::of_document(project)?.document_print(),
            outlines: 0,
        })
    }

    /// Она же, но отпечаток по одному документу у неё вот этот.
    #[must_use]
    pub fn named(self, document: DocumentPrint) -> Self {
        Self { document, ..self }
    }

    /// Она же, но предметы вырезаны иначе.
    #[must_use]
    pub fn outlined(self, outlines: u64) -> Self {
        Self { outlines, ..self }
    }

    fn fall(&self) -> u64 {
        self.physics.fall_on_paper() ^ self.outlines
    }

    /// Куда она легла бы. Собранных тел на бумаге нет, и вторая часть имени говорит об одном падении.
    pub fn place_on(&self, shelf: &KeptShelf) -> Option<PathBuf> {
        let [name, fall] = [self.physics.print(), self.fall()];
        let name = format!("{:016x}-{fall:016x}", name.swap_bytes());
        let folder = shelf.beside_project.as_ref()?;
        Some(folder.join(name).with_extension(EXTENSION))
    }

    pub fn write(&self, draft: &Path) -> io::Result<()> {
        let order = TapeOrder::on_paper(&self.physics, self.document, draft);
        let order = order.outlined(self.fall());
        write_draft(&order, order.reels_on_paper(), &|| ())
    }

    /// Забирает написанное с его места.
    pub fn take(path: &Path) -> io::Result<Vec<u8>> {
        let whole = std::fs::read(path)?;
        std::fs::remove_file(path)?;
        Ok(whole)
    }

    /// Файл с этим падением, которому ещё верят: записанный по этому же документу, а нет его — с другим видом тех же предметов.
    pub fn kept_on(&self, shelf: &KeptShelf) -> io::Result<Option<KeptFile>> {
        let files = shelf.files()?.into_iter();
        let files = files.filter(|path| !shelf.health.is_spoiled(path));
        let tapes = files.filter_map(|path| shelf.open(&path).ok());
        let mut tapes: Vec<_> = tapes.filter(|tape| tape.is_on_paper(self.fall())).collect();
        tapes.sort_by_key(|tape| !self.physics.names(tape));
        let tape = tapes.into_iter().next();
        Ok(tape.map(|tape| {
            let is_named_right = self.physics.names(&tape);
            KeptFile::on_paper(tape, is_named_right)
        }))
    }

    /// Лежит ли здесь испорченный файл с этим именем. Другого компьютера на бумаге нет.
    pub fn damage_on(&self, shelf: &KeptShelf) -> Option<CountedOn> {
        let damaged = shelf.spoiled_for(&self.physics);
        let is_damaged = damaged.is_ok_and(|damaged| !damaged.is_empty());
        is_damaged.then_some(CountedOn::ThisComputer)
    }
}
