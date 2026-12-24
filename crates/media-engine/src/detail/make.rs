//! Улучшает кусок файла и пишет его в ролик.
//!
//! ВНИМАНИЕ: только в отдельном свежем процессе, один кусок на процесс: здесь работает кодер видеокарты, см.
//! [`crate::films`].
use super::{DetailLook, DetailPart, DetailShelf};
use crate::{
    denoise::{CleanShelf, Developer, NoiseCleaning, print_part},
    error::{EngineError, Result},
    films::{Film, FilmRecipe, FilmWriter, OpenFilm},
    render::{FootageFrame, FrameRenderer, PACKING, fitted},
    timeline::{PixelSize, Retouch},
};
use gpu::{Gpu, Texture};
use neural::{
    Neural, Urgency,
    detail::{Detailer, Levels, Order},
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// Дольше исправная видеокарта один кадр не считает, даже самой тяжёлой сетью.
const PATIENCE: Duration = Duration::from_secs(300);
/// Как часто проверять, не отменили ли работу: тяжёлый кадр идёт десятки секунд.
const GLANCE: Duration = Duration::from_millis(50);

/// Улучшает кусок файла и кладёт его на полку. Вторая полка — чистый материал, если его просили.
pub fn make_detailed(
    gpu: &Gpu,
    neural: &Neural,
    shelves: (&DetailShelf, &CleanShelf),
    part: &DetailPart,
    recipe: &FilmRecipe,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let open = |path: &Path, size, rate| -> Result<Box<dyn Film>> {
        let writer = FilmWriter::create_by(gpu.clone(), path, size, recipe, rate)?;
        Ok(Box::new(writer))
    };
    detail_part(gpu, neural, shelves, part, &open, cancel, progress)
}

/// То же, но чем писать ролик, решает `open`: проверкам кодер видеокарты недоступен.
pub(super) fn detail_part(
    gpu: &Gpu,
    neural: &Neural,
    (shelf, clean): (&DetailShelf, &CleanShelf),
    part: &DetailPart,
    open: OpenFilm<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let look = part.look.limited();
    let noise = look.clean.map(|mark| NoiseCleaning::marked(clean, mark));
    let mut artist = Artist {
        gpu,
        neural,
        file: &part.source,
        look,
        retouch: Retouch {
            noise,
            detail: None,
        },
        cancel,
        detailer: None,
    };
    let work = (&mut artist as &mut dyn Developer, look.calm);
    print_part(gpu, (shelf, part), work, open, cancel, progress)
}

/// Тот, кто дорисовывает детали. Сеть собирается под размер первого кадра.
struct Artist<'a> {
    gpu: &'a Gpu,
    neural: &'a Neural,
    file: &'a Path,
    look: DetailLook,
    /// По чему рисовать: по чистому, если его просили.
    retouch: Retouch,
    cancel: &'a AtomicBool,
    detailer: Option<(PixelSize, Detailer)>,
}

impl Developer for Artist<'_> {
    fn size(&self, original: PixelSize) -> PixelSize {
        self.look.target(original)
    }

    fn develop(
        &mut self,
        renderer: &mut FrameRenderer,
        frame: &FootageFrame,
        target: PixelSize,
    ) -> Result<Texture> {
        let (own, detailer) = match &self.detailer {
            Some((own, detailer)) => (*own, detailer),
            None => {
                let original = frame.original.map_or(target, |original| original.size());
                // Крупнее готового кадра исходник сети не нужен: лишнее всё равно уменьшится.
                let own = fitted(original, target.width.max(target.height));
                let (gain, shift) = PACKING;
                let order = Order {
                    network: self.look.network(original),
                    size: own.into(),
                    target: target.into(),
                    levels: Levels {
                        gain: gain as f32,
                        shift: shift as f32,
                    },
                };
                let detailer = Detailer::open(self.neural.clone(), order)?;
                let (own, detailer) = self.detailer.insert((own, detailer));
                (*own, &*detailer)
            }
        };
        let picture = renderer.packed_retouched(self.file, frame, &self.retouch, own)?;
        let ticket = detailer.enlarge(Urgency::Background, &picture)?;
        let start = Instant::now();
        let detailed = loop {
            if let Some(ready) = ticket.wait(GLANCE) {
                break ready?;
            }
            if self.cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            if start.elapsed() > PATIENCE {
                return Err(EngineError::InvalidRequest(
                    "видеокарта не успела улучшить кадр".into(),
                ));
            }
        };
        self.gpu.wait(detailed.ready, PATIENCE)?;
        Ok(detailed.picture)
    }
}
