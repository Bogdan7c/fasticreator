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
//! | `walk` | Файл в обе стороны от кадра, где показали предмет |
//! | `marks` | Что велят мазки правки и как они едут за картинкой |
//! | `drift`, `moves` | Куда всё сдвинулось между соседними кадрами |
//! | `making` | Два слоя вместе: чего не хватает, то и считается |
//! | `seen` | Что маска показывает на одном кадре: с этого начинают правку |
//! | `scout` | Что лежит под мышью на одном кадре |
//! | `outline` | Гладкая линия вокруг клеток |
//! | `coverage` | Нарисованный силуэт: какая доля каждой точки занята |
//! | `worker` | Работа в фоне и та же работа сразу, для экспорта |
mod coverage;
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
#[cfg(test)]
mod tests;
mod tidy;
mod walk;
mod worker;

pub use coverage::CoverageReader;
pub(crate) use film::{Cover, OpenFilm};
pub use making::MakingOrder;
pub(crate) use moves::{MOST as LONGEST_MOVE, table as moves_table};
pub use neural::follow::{Clue, Hint, MOST_CLUES, Reading, Side, Silhouette};
pub use outline::{Coverage, Loops, outline_of, outline_of_coverage};
pub use scout::{Answer, Candidate, ObjectScout, ObjectView, SceneOrder};
pub use seen::{SeenShape, edge_at, is_cut_out, pack_shape, shape_at, unpack_shape};
pub use tidy::tidied;
pub use worker::{CutoutMaker, CutoutProgress, make_now, missing};

use crate::{
    error::Result,
    fingerprint::Fingerprint,
    timeline::{Cutout, Start},
};
use std::path::PathBuf;

/// Растёт, когда та же подсказка должна дать другую форму.
const SHAPE_VERSION: u32 = 3;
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
    pub(crate) fn of(cutout: &Cutout) -> Result<Self> {
        let mut mark = Fingerprint::of_file(&cutout.source)?;
        mark.add(&SHAPE_VERSION.to_le_bytes());
        mark.add(format!("{:?}", cutout.profile).as_bytes());
        mark.add(&cutout.at.ticks().to_le_bytes());
        match &cutout.start {
            Start::Hint(hint) => mark.add(format!("{hint:?}").as_bytes()),
            Start::Fixed(fixed) => {
                mark.add(&fixed.side.to_le_bytes());
                mark.add(&fixed.shares);
                mark.add(format!("{:?}", fixed.marks).as_bytes());
            }
        }
        mark.add(cutout.follower.as_os_str().as_encoded_bytes());
        let folder = cutout.shelf.folder();
        let rough = folder.join(mark.name());
        let fine = cutout.edge.as_ref().map(|edge| {
            mark.add(&EDGE_VERSION.to_le_bytes());
            mark.add(edge.model.as_os_str().as_encoded_bytes());
            mark.add(format!("{:?}", edge.band).as_bytes());
            mark.add(&edge.detail.to_le_bytes());
            folder.join(mark.name())
        });
        mark.add(b"moves");
        mark.add(&MOVES_VERSION.to_le_bytes());
        let moves = folder.join(mark.name());
        Ok(Self { rough, fine, moves })
    }
}
