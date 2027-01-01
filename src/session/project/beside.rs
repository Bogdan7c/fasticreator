//! Место рядом с файлом проекта: чьё оно и на что ссылается сам проект.
//!
//! Кладут туда посчитанную физику службы, а хозяин папки — тот, кто держит право писать проект. Поэтому и отвечает за неё тот же, кто знает, где проект живёт.
use super::{home::ProjectHome, not_ours};
use crate::{
    engine::solids::folder_beside,
    project_file::NotStored,
    session::services::ahead::physics::{
        known::KnownPhysics,
        place::{Documents, Hold, Homestead},
    },
};
use kernel::{Host, WeakHost, reasons};
use protocol::{Refusal, RefusalCode, VariantId};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

/// Это место глазами служб физики.
pub struct Beside {
    home: ProjectHome,
    /// Порт живёт внутри сессии, поэтому держать её сам не может.
    host: OnceLock<WeakHost>,
}

impl Beside {
    pub fn of(home: ProjectHome) -> Arc<Self> {
        Arc::new(Self {
            home,
            host: OnceLock::new(),
        })
    }

    /// С этого мига службам видно работу проекта, а `known` слышит, куда он переезжает и когда его записали.
    pub fn serve(&self, host: &Host, known: &KnownPhysics) {
        let is_first = self.host.set(host.weak()).is_ok();
        debug_assert!(is_first, "сессия у места одна");
        self.home.is_followed_by(known.clone());
    }
}

impl Homestead for Beside {
    fn hold(&self) -> Result<Hold, Refusal> {
        loop {
            let Some(own) = self.home.own_place() else {
                let refusal = Refusal::new(RefusalCode::Unavailable);
                return Err(refusal.because(reasons::PROJECT_NOT_NAMED));
            };
            let right = own.file.right().map_err(|why| refused(&why))?;
            // Замок берут, ничего не держа: проект за это время могли сохранить в другом месте.
            let is_still_here = self.home.own_place().is_some_and(|now| now.is(&own));
            if is_still_here {
                let (folder, is_exclusive) = (folder_beside(&own.path), right.is_exclusive());
                return Ok(Hold::new(folder, own.turn, is_exclusive, right));
            }
        }
    }

    fn documents(&self) -> Option<Documents> {
        let host = self.host.get()?.upgrade()?;
        let (project, in_file, now) = self.home.everything(&host);
        let wholes = in_file.into_iter().chain([now]);
        let variants = wholes.flat_map(|whole| {
            let grown = whole.variants.list.into_iter();
            let grown = grown.map(|own| (VariantId(own.id), own.document));
            std::iter::once((VariantId::MAIN, whole.document)).chain(grown)
        });
        Some(Documents {
            project,
            variants: variants.collect(),
            past: host.undoable_work(),
        })
    }

    fn has_arrived(&self, from: &Path) {
        self.home.brought_from(|file| folder_beside(file) == from);
    }
}

/// Права нет: файл держит другое окно, или диск не дал замка.
fn refused(why: &NotStored) -> Refusal {
    why.trouble().map_or_else(
        || Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_WRITTEN),
        not_ours,
    )
}
