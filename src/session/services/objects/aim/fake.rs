//! Взгляд на кадр по воле проверки: отвечают те же подставные, что и под рукой окна, поэтому о точке они говорят одно и то же.
use super::eye::{EyeMeans, SpotEye};
use crate::engine::{
    face_finding::fake::FakeFaceFinding, object_finding::fake::FakeObjectFinding,
    surface_finding::fake::FakeSurfaceFinding,
};
use media_engine::{
    cutouts::{Answer, Hint, SceneOrder},
    error::EngineError,
    faces::{Face, FaceOrder},
    facets::{FacetOrder, Facets},
    looking::Watching,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Копия — о том же самом: одна у службы, другая у проверки.
#[derive(Clone, Default)]
pub struct FakeSight {
    pub faces: FakeFaceFinding,
    pub things: FakeObjectFinding,
    pub surfaces: FakeSurfaceFinding,
    looks: Arc<AtomicUsize>,
}

impl FakeSight {
    /// Отвечает то же, что эти трое.
    pub fn of(
        faces: &FakeFaceFinding,
        things: &FakeObjectFinding,
        surfaces: &FakeSurfaceFinding,
    ) -> Self {
        Self {
            faces: faces.clone(),
            things: things.clone(),
            surfaces: surfaces.clone(),
            looks: Arc::default(),
        }
    }

    /// Сколько раз служба смотрела на кадр сама.
    pub fn looks(&self) -> usize {
        self.looks.load(Ordering::SeqCst)
    }

    pub fn means(&self) -> EyeMeans {
        let sight = self.clone();
        Arc::new(move |_| {
            sight.looks.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(sight.clone()))
        })
    }
}

/// Ждёт, пока кадр разглядят. Не нужен больше — уходит.
fn seen<T>(answer: impl Fn() -> Option<T>, is_wanted: Watching<'_>) -> Result<T, EngineError> {
    loop {
        if let Some(answer) = answer() {
            return Ok(answer);
        }
        if !is_wanted(0.4) {
            return Err(EngineError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl SpotEye for FakeSight {
    fn faces(&mut self, _: &FaceOrder, is_wanted: Watching<'_>) -> Result<Vec<Face>, EngineError> {
        seen(|| self.faces.faces_now(), is_wanted)
    }

    fn things(
        &mut self,
        _: &SceneOrder,
        hint: Hint,
        is_wanted: Watching<'_>,
    ) -> Result<Answer, EngineError> {
        seen(|| self.things.answer_now(hint), is_wanted)
    }

    fn surfaces(
        &mut self,
        _: &FacetOrder,
        _: [f64; 2],
        is_wanted: Watching<'_>,
    ) -> Result<Facets, EngineError> {
        seen(|| self.surfaces.facets_now(), is_wanted)
    }
}
