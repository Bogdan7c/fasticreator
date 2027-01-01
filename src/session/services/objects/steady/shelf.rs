//! Полка замеров движения: что лежит на диске и что под рукой.
//!
//! Занимают её на мгновение, а не на весь замер: ждать очистке пришлось бы минуты. Поэтому помнят, какой по счёту полка была, когда за дело взялись. Очистили её посреди замера —
//! начатое до очистки на неё уже не ложится.
use crate::engine::{cache_gate::CacheGates, cache_kind::CacheKind};
use media_engine::{
    error::EngineError,
    steady::{Measured, Records, SeenFilmed, SteadyShelf},
};

pub(super) struct MotionShelf {
    pub place: SteadyShelf,
    pub gates: CacheGates,
    /// Последние замеры. Они одни на все работы: ползунок силы двигают много раз подряд.
    pub records: Records,
}

/// Готовый замер, если он есть, и какой полка была, когда его искали.
pub(super) struct Sought {
    pub measured: Option<Measured>,
    era: u64,
}

impl MotionShelf {
    pub fn find(
        &self,
        seen: &SeenFilmed,
        should_stop: &dyn Fn() -> bool,
    ) -> Result<Sought, EngineError> {
        self.at_shelf(should_stop, |era| Sought {
            measured: self.records.find(&self.place, seen),
            era,
        })
    }

    /// Кладёт замер, за который взялись после `sought`. Полку с тех пор очистили — не кладёт: сам он верен, а понадобится снова — смерят заново.
    pub fn keep(
        &self,
        sought: &Sought,
        (seen, measured): (&SeenFilmed, &Measured),
        should_stop: &dyn Fn() -> bool,
    ) -> Result<(), EngineError> {
        self.at_shelf(should_stop, |era| {
            if era == sought.era {
                self.records.keep(&self.place, seen, measured);
            }
        })
    }

    /// Очистили полку — и под рукой прежнего больше нет.
    fn at_shelf<T>(
        &self,
        should_stop: &dyn Fn() -> bool,
        act: impl FnOnce(u64) -> T,
    ) -> Result<T, EngineError> {
        let shelf = self.gates.write(CacheKind::CameraMotion, should_stop);
        let shelf = shelf.ok_or(EngineError::Cancelled)?;
        self.records.stand_by(shelf.era());
        Ok(act(shelf.era()))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{session::works::fake, test_support::TempDir};
    use media_engine::{
        steady::{Filmed, watch_camera},
        test_support::media,
        time::{MediaRange, MediaTime},
    };

    /// Замер начали, полку очистили, замер досчитан. На неё он не ложится и под рукой не остаётся, а следующий, начатый уже после, — на месте.
    #[test]
    fn what_began_before_a_clearing_does_not_come_after_it() {
        let folder = TempDir::new("motion-shelf");
        let shelf = MotionShelf {
            place: SteadyShelf {
                folder: folder.file("motion"),
                edges: folder.file("edges"),
                limit: u64::MAX,
            },
            gates: CacheGates::default(),
            records: Records::default(),
        };
        let filmed = Filmed {
            source: media(
                "motion-shelf.avi",
                "-f lavfi -i testsrc2=s=320x180:r=30:d=1 -pix_fmt yuv420p -c:v rawvideo",
            ),
            profile: None,
            span: MediaRange::new(MediaTime::ZERO, MediaTime::from_secs_f64(1.0)),
        };
        let (gpu, _neural) = fake::card();
        let goes_on = || false;
        let seen = SeenFilmed::of(&filmed).unwrap();
        let record = shelf.place.record_of(&filmed).unwrap();
        let is_known = || shelf.find(&seen, &goes_on).unwrap().measured.is_some();

        let sought = shelf.find(&seen, &goes_on).unwrap();
        assert!(sought.measured.is_none());
        let measured = watch_camera(&gpu, &seen, &mut |_| true).unwrap();
        shelf.gates.clears(&[CacheKind::CameraMotion], || ());
        shelf.keep(&sought, (&seen, &measured), &goes_on).unwrap();
        assert!(!record.exists(), "замер лёг на очищенную полку");
        assert!(!is_known(), "и остался под рукой");

        let sought = shelf.find(&seen, &goes_on).unwrap();
        shelf.keep(&sought, (&seen, &measured), &goes_on).unwrap();
        assert!(record.is_file() && is_known());
        // Очистили и готовое: на диске пусто, пусто и под рукой.
        shelf.gates.clears(&[CacheKind::CameraMotion], || {
            std::fs::remove_file(&record).unwrap();
        });
        assert!(!is_known());
    }
}
