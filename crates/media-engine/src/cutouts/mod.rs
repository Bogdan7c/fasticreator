//! Предмет, вырезанный во всём клипе: насколько каждая точка каждого кадра ему принадлежит.
//!
//! Работа идёт в два слоя, и у каждого своя плёнка на диске. Трекер даёт грубую форму, а сеть мягкого края
//! уточняет её полосу. Поэтому смена края не требует следить за предметом заново, а прерванная работа
//! продолжается с готовых кадров.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `film` | Кадры маски на диске; дописываются, пока их уже смотрят |
//! | `scouts` | Кто смотрит на кадр: трекер и сеть края |
//! | `walk` | Файл в обе стороны от нужного кадра |
//! | `beside` | Соседние кадры файла, без которых крайний показанный не нарисовать |
//! | `marks` | Что велят мазки правки и как они едут за картинкой |
//! | `drift`, `moves` | Куда всё сдвинулось между соседними кадрами |
//! | `making` | Два слоя вместе: чего не хватает, то и считается |
//! | `seen` | Что маска показывает на одном кадре: с этого начинают правку |
//! | `scout` | Что лежит под мышью на одном кадре |
//! | `outline` | Гладкая линия вокруг клеток |
//! | `coverage` | Нарисованный силуэт: какая доля каждой точки занята |
//! | `cutting` | Вся маска от начала до конца: по просьбе службы и сразу все, для экспорта |
mod beside;
mod coverage;
mod cutting;
#[cfg(test)]
mod damage_tests;
mod drift;
mod film;
mod making;
mod marks;
mod moves;
mod outline;
mod scout;
mod scouts;
mod seen;
#[cfg(test)]
mod shown_tests;
#[cfg(any(test, feature = "test-support"))]
mod staged;
#[cfg(test)]
mod tests;
mod tidy;
mod walk;

pub use coverage::CoverageReader;
pub use cutting::{Manner, NotMade, cut_out, make_now, missing};
pub(crate) use film::{Cover, OpenFilm};
pub use making::{Check, MakingOrder};
pub(crate) use moves::{MOST as LONGEST_MOVE, table as moves_table};
pub use neural::Urgency;
pub use neural::follow::{Clue, Hint, MOST_CLUES, Reading, Side, Silhouette};
pub use outline::{Coverage, Loops, OUTLINE_TOLERANCE, outline_of, outline_of_coverage};
pub use scout::{Answer, Candidate, ObjectScout, ObjectView, SceneOrder, things_at};
pub use seen::{SeenShape, edge_at, is_cut_out, pack_shape, shape_at, unpack_shape};
#[cfg(any(test, feature = "test-support"))]
pub use staged::put_film;
pub use tidy::tidied;

use crate::{error::Result, fingerprint::SeenFile, timeline::Cutout};
use std::path::PathBuf;

/// Растёт, когда та же подсказка должна дать другую форму или плёнка пишется иначе. Прежние плёнки тогда просто не находятся: их считают заново, а место они со временем
/// освобождают.
const SHAPE_VERSION: u32 = 4;
/// Растёт, когда та же форма должна дать другой край.
const EDGE_VERSION: u32 = 1;

/// Где лежат плёнки одного предмета.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Films {
    pub(crate) rough: PathBuf,
    /// `None` — мягкий край не заказан.
    pub(crate) fine: Option<PathBuf>,
    /// Куда край сдвигается между соседними кадрами: спутник лучшей из плёнок.
    pub(crate) moves: PathBuf,
}

/// Растёт, когда сдвиги меряются или хранятся иначе.
const MOVES_VERSION: u32 = 1;

impl Films {
    /// Имена зависят от исходника, подсказки и сетей: после любой перемены прежняя плёнка перестаёт находиться
    /// и со временем удаляется.
    ///
    /// Здесь — плёнки того файла, что лежит на месте сейчас. Ходит на диск.
    pub(crate) fn of(cutout: &Cutout) -> Result<Self> {
        Ok(Self::seen(&SeenFile::of(&cutout.source)?, cutout))
    }

    /// Плёнки файла, каким его видели раньше.
    fn seen(file: &SeenFile, cutout: &Cutout) -> Self {
        let mut mark = file.print();
        mark.add(&SHAPE_VERSION.to_le_bytes());
        cutout.add_shape(&mut mark);
        let folder = cutout.shelf.folder();
        let rough = folder.join(mark.name());
        let fine = cutout.edge.is_some().then(|| {
            mark.add(&EDGE_VERSION.to_le_bytes());
            cutout.add_edge(&mut mark);
            folder.join(mark.name())
        });
        mark.add(b"moves");
        mark.add(&MOVES_VERSION.to_le_bytes());
        let moves = folder.join(mark.name());
        Self { rough, fine, moves }
    }
}
