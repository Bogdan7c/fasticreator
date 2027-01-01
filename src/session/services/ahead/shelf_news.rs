//! Общую полку пополнили. Делают это двое — помощник служб и экспорт, который достраивает недостающее сам, — а рисуют по ней и окно, и файл. Поэтому путь у новости один, кто бы её ни принёс.
use super::KnownAhead;
use crate::{
    cache_making::Shelved,
    engine::{
        ahead::{edges, footage::FootageJob},
        ports::Workshop,
        shelves::Shelves,
    },
    export::ExportDesk,
    session::{
        services::{
            media::cache::CacheShelf,
            objects::{masks::MaskMemory, steady::KnownSteady},
        },
        works::tools::{Afresh, Tools},
    },
};
use std::sync::Arc;

/// Все, кто ждал недостающего.
pub struct ShelfNews {
    known: KnownAhead,
    steady: KnownSteady,
    masks: MaskMemory,
    cache: CacheShelf,
    afresh: Afresh,
    workshop: Arc<dyn Workshop>,
}

impl ShelfNews {
    pub fn of(tools: &Tools) -> Self {
        Self {
            known: tools.ahead.known.clone(),
            steady: tools.objects.memory().steady().clone(),
            masks: tools.objects.memory().masks().clone(),
            cache: tools.media.memory.cache.clone(),
            afresh: tools.afresh.clone(),
            workshop: Arc::clone(&tools.workshop),
        }
    }

    /// Слушает и экспорт, пока жив ответ.
    pub fn of_exports(tools: &Tools, desk: &ExportDesk) -> Arc<Self> {
        let news = Arc::new(Self::of(tools));
        // Память служб сама держит очередь экспорта, и держать друг друга им нельзя.
        let own = Arc::downgrade(&news);
        desk.tells_of_shelved(move |shelved| {
            if let Some(own) = own.upgrade() {
                own.is_exported(shelved);
            }
        });
        news
    }

    fn is_exported(&self, shelved: &Shelved) {
        // За пределом кеша экспорт не следит.
        self.cache.has_grown();
        match self.workshop.shelves() {
            Ok(shelves) => {
                self.has_come(shelved, &shelves);
            }
            Err(refusal) => eprintln!("О готовом от экспорта не узнали: {refusal:?}"),
        }
    }

    /// Рассказывает о готовом всем, кто его ждёт. Ответ — лежит ли оно на самом деле. Ходит на диск.
    pub(super) fn has_come(&self, shelved: &Shelved, kept: &Shelves) -> bool {
        let is_there = match shelved {
            Shelved::Objects => {
                self.masks.has_more();
                true
            }
            Shelved::Edges(part) => {
                // Пришло всё, чего не хватало, — путь камеры считают заново: с краями картинку приближают меньше.
                self.steady.edges_arrived(part);
                edges::is_ready(part)
            }
            Shelved::Clean(part) => {
                self.footage_has_come(&FootageJob::Clean(part.clone()), kept);
                kept.clean.has(part)
            }
            Shelved::Detail(part) => {
                self.footage_has_come(&FootageJob::Detail(part.clone()), kept);
                kept.detail.has(part)
            }
            Shelved::Smooth(part) => {
                self.footage_has_come(&FootageJob::Smooth(part.clone()), kept);
                kept.smooth.has_part(part)
            }
        };
        if is_there {
            self.known.has_arrived();
        }
        self.afresh.ask_again();
        is_there
    }

    fn footage_has_come(&self, job: &FootageJob, kept: &Shelves) {
        self.known.footage.arrived(job, kept);
        // Кадры рисуют по этим файлам.
        self.known.frames.sources_arrived();
    }
}
