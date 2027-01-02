//! Какие миры понадобятся плану: он называет их сам, а считать их здесь никто не берётся.
//!
//! Обойти вложенные монтажи можно было бы и по документу, но тогда о том, что куда вложено, знали бы двое: план и этот обход.
use crate::{
    model::{
        ids::ClipId,
        knowledge::{Knowledge, Told},
        mask::MaskVector,
        physics::{Bodies, Readiness, Ride, Rings, Strike},
        project::Project,
        time::{Time, TimeRange},
    },
    plan::{PlaybackPlan, SnapshotError, World, WorldMaker},
};
use std::{
    any::Any,
    sync::{Arc, Mutex, PoisonError},
};

/// Миры открытого монтажа и всего, что в него вложено, как угодно глубоко.
pub(super) fn worlds_of(
    project: &Project,
    knowledge: &Knowledge,
) -> Result<Vec<World>, SnapshotError> {
    let listed = Arc::new(Listed::default());
    PlaybackPlan::snapshot_with(project, knowledge, Some(listed.clone()))?;
    let mut worlds = listed.0.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(std::mem::take(&mut worlds))
}

#[derive(Default)]
struct Listed(Mutex<Vec<World>>);

impl WorldMaker for Listed {
    fn bodies_of(&self, world: World) -> Arc<dyn Bodies> {
        let mut worlds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        worlds.push(world);
        Arc::new(NotCounted)
    }
}

/// Тела, которых не считают: о каждом ответ ещё не готов.
struct NotCounted;

impl Bodies for NotCounted {
    fn ride_at(&self, _: ClipId, _: Time) -> Told<Ride> {
        Told::NotReady
    }

    fn rings_at(&self, _: ClipId, _: Time) -> Told<Rings> {
        Told::NotReady
    }

    fn ends_at(&self, _: ClipId, _: Time) -> Told<[Option<MaskVector>; 2]> {
        Told::NotReady
    }

    fn way_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Vec<MaskVector>>> {
        Told::NotReady
    }

    fn rides_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Ride>> {
        Told::NotReady
    }

    fn unhurried(&self) -> Arc<dyn Bodies> {
        Arc::new(Self)
    }

    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn readiness(&self) -> Option<Readiness> {
        None
    }

    fn is_ready_until(&self, _: Time) -> bool {
        false
    }

    fn strikes_of(&self, _: ClipId, _: TimeRange) -> Vec<Strike> {
        Vec::new()
    }
}
