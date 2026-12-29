//! Можно ли сейчас занимать видеокарту и видеоблок: один ответ на всю программу.
//!
//! Окно лишь говорит, что показывает и на что смотрит человек ([`Attention::watch`]). Правила живут здесь, поэтому фоновой службе для них не
//! нужны ни окно, ни его кадры:
//!
//! - показ важнее фона: пока он идёт или глаза ждут кадра, тяжёлое стоит;
//! - готовое впрок считают, когда рука давно спокойна;
//! - экспорт досчитывает недостающее сам, и второй кодер рядом с ним ни к чему.
//!
//! У программы без окна никто не смотрит, и фону можно всё, кроме одного: мешать экспорту.
use crate::{
    export::ExportDesk,
    model::{ids::MaskId, time::Time},
};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Что из тяжёлого можно начинать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heavy {
    Nothing,
    /// Только то, о чём попросили прямо сейчас: пробы форматов и проверка по исходникам.
    Asked,
    Everything,
}

/// Окно в этот миг.
#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    /// Который час у окна. По его часам и меряют, давно ли правили.
    pub at: Duration,
    /// Номер того, что показано. Другой номер — человек или программа только что правили.
    pub version: u64,
    /// Под рукой недотянутая правка: документ о ней ещё не знает.
    pub is_in_hand: bool,
    pub is_playing: bool,
    /// Глаза ждут кадра, который ещё рисуют.
    pub awaits_frame: bool,
    pub looked_at: LookedAt,
}

/// На что смотрит человек: это и считают первым.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookedAt {
    /// Маска, которую правят.
    pub mask: Option<MaskId>,
    /// Момент монтажа под плейхедом.
    pub moment: Time,
}

#[derive(Clone)]
pub struct Attention(Arc<Watched>);

struct Watched {
    exports: ExportDesk,
    seen: Mutex<Option<Seen>>,
}

struct Seen {
    sight: Sight,
    /// Когда об этом сказали: между кадрами часы окна идут дальше.
    told_at: Instant,
    /// С какого времени никто ничего не трогал.
    calm_since: Duration,
}

impl Seen {
    /// Сколько уже спокойно. Пока правка под рукой, покоя нет, сколько бы её ни держали.
    fn calm_for(&self) -> Duration {
        if self.sight.is_in_hand {
            return Duration::ZERO;
        }
        let now = self.sight.at + self.told_at.elapsed();
        now.saturating_sub(self.calm_since)
    }

    const fn eyes_wait(&self) -> bool {
        self.sight.is_playing || self.sight.awaits_frame
    }
}

impl Attention {
    pub fn new(exports: ExportDesk) -> Self {
        Self(Arc::new(Watched {
            exports,
            seen: Mutex::default(),
        }))
    }

    fn seen(&self) -> MutexGuard<'_, Option<Seen>> {
        self.0.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Окно рассказывает, что в нём происходит. Правил у него нет.
    pub fn watch(&self, sight: Sight) {
        let mut seen = self.seen();
        let calm_since = match &*seen {
            Some(seen) if seen.sight.version == sight.version && !sight.is_in_hand => {
                seen.calm_since
            }
            _ => sight.at,
        };
        *seen = Some(Seen {
            sight,
            told_at: Instant::now(),
            calm_since,
        });
    }

    /// Пишется ли видео. Писать в плёнку может кто-то один.
    pub fn is_exporting(&self) -> bool {
        self.0.exports.queue().has_work()
    }

    /// Рисуют ли той же видеокартой то, чего ждут глаза: начатое тяжёлое замирает.
    pub fn eyes_wait(&self) -> bool {
        self.seen().as_ref().is_some_and(Seen::eyes_wait)
    }

    /// Что можно начинать, если рукой считать спокойную дольше `pause`.
    pub fn heavy(&self, pause: Duration) -> Heavy {
        if self.is_exporting() || self.eyes_wait() {
            Heavy::Nothing
        } else if self.calm_in(pause).is_none() {
            Heavy::Everything
        } else {
            Heavy::Asked
        }
    }

    /// Через сколько станет спокойно, если больше ничего не тронут. `None` — уже спокойно.
    pub fn calm_in(&self, pause: Duration) -> Option<Duration> {
        let seen = self.seen();
        let left = pause.saturating_sub(seen.as_ref()?.calm_for());
        (!left.is_zero()).then_some(left)
    }

    pub fn looked_at(&self) -> LookedAt {
        let seen = self.seen();
        seen.as_ref()
            .map(|seen| seen.sight.looked_at.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::shelves::Shelves,
        export::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, fake::FakeRunner},
        model::time::TimeRange,
        session::works::fake::spoken_film,
        test_support::TempDir,
    };

    const PAUSE: Duration = Duration::from_secs(2);

    fn attention() -> Attention {
        Attention::new(ExportDesk::new(Box::new(FakeRunner::default()), 1))
    }

    /// Окно, в котором ничего не происходит.
    fn still(at: u64) -> Sight {
        Sight {
            at: Duration::from_secs(at),
            version: 1,
            is_in_hand: false,
            is_playing: false,
            awaits_frame: false,
            looked_at: LookedAt::default(),
        }
    }

    /// Без окна никто не смотрит: фону можно всё.
    #[test]
    fn without_a_window_everything_is_allowed() {
        let attention = attention();
        assert_eq!(attention.heavy(PAUSE), Heavy::Everything);
        assert_eq!(attention.calm_in(PAUSE), None);
        assert!(!attention.eyes_wait());
    }

    /// Готовое впрок ждёт покоя, а прошенное прямо сейчас — нет. Покой ломает и новая версия, и рука, которая ещё не отпустила.
    #[test]
    fn work_ahead_waits_for_a_calm_hand() {
        let attention = attention();
        attention.watch(still(10));
        assert_eq!(attention.heavy(PAUSE), Heavy::Asked);
        attention.watch(still(12));
        assert_eq!(attention.heavy(PAUSE), Heavy::Everything);
        attention.watch(Sight {
            version: 2,
            ..still(13)
        });
        assert_eq!(attention.heavy(PAUSE), Heavy::Asked);
        let left = attention.calm_in(PAUSE).unwrap();
        assert!(left > Duration::from_secs(1) && left <= PAUSE, "{left:?}");
        for at in [14, 20] {
            attention.watch(Sight {
                version: 2,
                is_in_hand: true,
                ..still(at)
            });
        }
        assert_eq!(attention.heavy(PAUSE), Heavy::Asked, "рука держит");
        // Замерла, и окно не рисуют: это ещё не покой.
        let short = Duration::from_millis(5);
        std::thread::sleep(short);
        assert_eq!(attention.heavy(short), Heavy::Asked, "рука замерла");
        attention.watch(Sight {
            version: 2,
            ..still(21)
        });
        assert_eq!(attention.heavy(PAUSE), Heavy::Asked, "только отпустила");
    }

    /// Покой наступает и тогда, когда окно больше не рисуют.
    #[test]
    fn calm_comes_without_frames() {
        let attention = attention();
        attention.watch(still(10));
        let short = Duration::from_millis(20);
        assert_eq!(attention.heavy(short), Heavy::Asked);
        std::thread::sleep(short);
        assert_eq!(attention.heavy(short), Heavy::Everything);
    }

    #[test]
    fn eyes_come_first() {
        for (is_playing, awaits_frame) in [(true, false), (false, true)] {
            let attention = attention();
            attention.watch(still(10));
            attention.watch(Sight {
                is_playing,
                awaits_frame,
                ..still(20)
            });
            assert!(attention.eyes_wait());
            assert_eq!(attention.heavy(PAUSE), Heavy::Nothing);
        }
    }

    /// Пока пишется видео, второго кодера рядом нет — есть окно или нет.
    #[test]
    fn an_export_has_the_card_for_itself() {
        let desk = ExportDesk::new(Box::new(FakeRunner::default()), 1);
        let attention = Attention::new(desk.clone());
        let (project, _, _) = spoken_film();
        let folder = TempDir::new("attention");
        let settings = project.settings();
        let request = ExportRequest {
            output: folder.file("film.mp4"),
            publishing: Default::default(),
            range: TimeRange::new(Time::ZERO, project.content_duration()).unwrap(),
            frame_size: settings.frame_size(),
            frame_rate: settings.frame_rate(),
            format: ExportFormat::ALL[0],
            quality: ExportQuality::Standard,
            audio: ExportAudio::Include,
            spare: Default::default(),
            row: None,
            frame: None,
        };
        let shelves = Shelves::within("/nonexistent");
        let submitted = desk
            .queue()
            .submit(request, &project, Default::default(), &shelves);
        submitted.unwrap();
        assert!(attention.is_exporting());
        assert_eq!(attention.heavy(PAUSE), Heavy::Nothing);
    }
}
