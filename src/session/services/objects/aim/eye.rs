//! Кто смотрит на кадр.
//!
//! Служба спрашивает об одном кадре и ждёт сама: считает тот же код движка, что и подсветка под рукой, и в той же очереди нейросетей.
use super::super::masks::Hire;
use crate::engine::ports::Kit;
use media_engine::{
    cutouts::{Answer, Hint, SceneOrder, things_at},
    error::EngineError,
    faces::{Face, FaceOrder, faces_in},
    facets::{FacetOrder, Facets, facets_at},
    looking::Watching,
};
use std::sync::Arc;

/// Смотрит на один кадр. Кадр остаётся в видеопамяти, обратно приходят рамки и очертания.
pub trait SpotEye {
    /// Самые уверенные первыми.
    fn faces(
        &mut self,
        order: &FaceOrder,
        is_wanted: Watching<'_>,
    ) -> Result<Vec<Face>, EngineError>;

    fn things(
        &mut self,
        order: &SceneOrder,
        hint: Hint,
        is_wanted: Watching<'_>,
    ) -> Result<Answer, EngineError>;

    /// `at` — в долях ширины картинки от её середины.
    fn surfaces(
        &mut self,
        order: &FacetOrder,
        at: [f64; 2],
        is_wanted: Watching<'_>,
    ) -> Result<Facets, EngineError>;
}

pub type EyeMeans = Hire<Box<dyn SpotEye>>;

/// Настоящий.
pub(in super::super) fn on_card() -> EyeMeans {
    Arc::new(|underway| Ok(Box::new(OnCard(underway.kit()?))))
}

struct OnCard(Kit);

impl SpotEye for OnCard {
    fn faces(
        &mut self,
        order: &FaceOrder,
        is_wanted: Watching<'_>,
    ) -> Result<Vec<Face>, EngineError> {
        faces_in(&self.0.gpu, &self.0.neural, order, is_wanted)
    }

    fn things(
        &mut self,
        order: &SceneOrder,
        hint: Hint,
        is_wanted: Watching<'_>,
    ) -> Result<Answer, EngineError> {
        things_at(&self.0.gpu, &self.0.neural, order, hint, is_wanted)
    }

    fn surfaces(
        &mut self,
        order: &FacetOrder,
        at: [f64; 2],
        is_wanted: Watching<'_>,
    ) -> Result<Facets, EngineError> {
        facets_at(&self.0.gpu, &self.0.neural, order, at, is_wanted)
    }
}
