//! Физика для проверок документа: на вопрос о любом теле отвечает одно и то же.
use super::{
    ids::ClipId,
    knowledge::Told,
    mask::MaskVector,
    physics::{Bodies, Readiness, Ride, Rings, Strike},
    time::{Time, TimeRange},
};
use std::{
    any::Any,
    sync::{Arc, Mutex, PoisonError},
};

/// Куда уехало любое тело в любой момент.
pub struct TellsRide(pub Told<Ride>);

/// Любая верёвка провисла по этим точкам кадра.
pub struct Hangs(pub Rings);

impl Bodies for Hangs {
    fn ride_at(&self, _: ClipId, _: Time) -> Told<Ride> {
        Told::Exact(None)
    }

    fn rings_at(&self, _: ClipId, _: Time) -> Told<Rings> {
        Told::Exact(Some(self.0.clone()))
    }

    fn ends_at(&self, _: ClipId, _: Time) -> Told<[Option<MaskVector>; 2]> {
        Told::Exact(None)
    }

    fn way_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Vec<MaskVector>>> {
        Told::Exact(None)
    }

    fn rides_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Ride>> {
        Told::Exact(None)
    }

    fn unhurried(&self) -> Arc<dyn Bodies> {
        Arc::new(Self(self.0.clone()))
    }

    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn readiness(&self) -> Option<Readiness> {
        None
    }

    fn is_ready_until(&self, _: Time) -> bool {
        true
    }

    fn strikes_of(&self, _: ClipId, _: TimeRange) -> Vec<Strike> {
        Vec::new()
    }
}

impl Bodies for TellsRide {
    fn ride_at(&self, _: ClipId, _: Time) -> Told<Ride> {
        self.0.clone()
    }

    fn rings_at(&self, _: ClipId, _: Time) -> Told<Rings> {
        Told::NotReady
    }

    fn ends_at(&self, _: ClipId, _: Time) -> Told<[Option<MaskVector>; 2]> {
        Told::Exact(None)
    }

    fn way_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Vec<MaskVector>>> {
        Told::Exact(None)
    }

    fn rides_of(&self, _: ClipId, _: &[Time]) -> Told<Vec<Ride>> {
        Told::NotReady
    }

    fn unhurried(&self) -> Arc<dyn Bodies> {
        Arc::new(Self(self.0.clone()))
    }

    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn readiness(&self) -> Option<Readiness> {
        None
    }

    /// Кто о месте тел не знает, тот и не досчитал.
    fn is_ready_until(&self, _: Time) -> bool {
        !matches!(self.0, Told::NotReady)
    }

    fn strikes_of(&self, _: ClipId, _: TimeRange) -> Vec<Strike> {
        Vec::new()
    }
}

/// Расчёт, который ещё идёт: сегодня тело в одном месте, а досчитают — окажется в другом.
pub struct StillCounted(Mutex<Told<Ride>>);

impl StillCounted {
    pub const fn new(ride: Told<Ride>) -> Self {
        Self(Mutex::new(ride))
    }

    /// Дошёл новый ответ.
    pub fn tell(&self, ride: Told<Ride>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = ride;
    }

    fn now(&self) -> TellsRide {
        let told = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        TellsRide(told.clone())
    }
}

impl Bodies for StillCounted {
    fn ride_at(&self, clip: ClipId, at: Time) -> Told<Ride> {
        self.now().ride_at(clip, at)
    }

    fn rings_at(&self, clip: ClipId, at: Time) -> Told<Rings> {
        self.now().rings_at(clip, at)
    }

    fn ends_at(&self, link: ClipId, at: Time) -> Told<[Option<MaskVector>; 2]> {
        self.now().ends_at(link, at)
    }

    fn way_of(&self, clip: ClipId, moments: &[Time]) -> Told<Vec<Vec<MaskVector>>> {
        self.now().way_of(clip, moments)
    }

    fn rides_of(&self, clip: ClipId, moments: &[Time]) -> Told<Vec<Ride>> {
        self.now().rides_of(clip, moments)
    }

    fn unhurried(&self) -> Arc<dyn Bodies> {
        self.now().unhurried()
    }

    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn readiness(&self) -> Option<Readiness> {
        None
    }

    fn is_ready_until(&self, at: Time) -> bool {
        self.now().is_ready_until(at)
    }

    fn strikes_of(&self, _: ClipId, _: TimeRange) -> Vec<Strike> {
        Vec::new()
    }
}
