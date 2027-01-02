//! Можно ли сейчас занимать видеокарту и видеоблок: один ответ на всю программу.
//!
//! Окно лишь говорит, что показывает и на что смотрит человек ([`Attention::watch`]). Правила живут здесь, поэтому фоновой службе для них не
//! нужны ни окно, ни его кадры:
//!
//! - показ важнее фона: пока он идёт или глаза ждут кадра, тяжёлое стоит;
//! - готовое впрок считают, когда рука давно спокойна;
//! - экспорт досчитывает недостающее сам, и второй кодер рядом с ним ни к чему.
//!
//! У программы без окна никто не смотрит, и фону можно всё, кроме одного: мешать экспорту. Почти так же и со свёрнутым окном: кадров оно не
//! рисует, рассказывать перестаёт, и сказанное раньше стареет. Показ, который в нём слышно, всё ещё показ, и о нём спрашивают не окно, а сам
//! проигрыватель.
//!
//! Служба, которой нужна видеокарта, правил не читает, а спит, пока не станет можно: [`Underway::wait_until_free`]. Будит её
//! [`Attention::watch`], а о заказе экспорта звонит сама его очередь — раньше, чем запустят помощника.
//!
//! [`Underway::wait_until_free`]: super::underway::Underway::wait_until_free
use crate::{
    engine::coder::Coder,
    export::ExportDesk,
    media::Reading,
    model::{ear::SoundKey, ids::MaskId, media::MediaContentKey, time::Time},
};
use kernel::Waker;
use std::{
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant},
};

/// Сколько верить тому, что рассказало окно. Не настройка: пока оно на экране и играет, ждёт кадра или его трогают, оно рассказывает о себе
/// по многу раз в секунду. Замолчало дольше — его свернули.
const TRUSTED_FOR: Duration = Duration::from_secs(2);
/// Как часто смотреть самим. О доигравшем свёрнутом показе не звонит никто, а о конце экспорта звонят, и второй взгляд на него почти ничего не стоит.
const LOOKS_EVERY: Duration = Duration::from_millis(500);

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

/// Какой звук нужен окну прямо сейчас. По документу этого не узнать: карточки прокручивают, а движение под звук сперва лишь примеряют мышью. Без окна список
/// пуст.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundsSought {
    /// Чьи волны на экране, в порядке показа.
    pub waves: Vec<MediaContentKey>,
    /// Файлы, без громкости которых не построить кривых монтажа.
    pub loudness: Vec<MediaContentKey>,
    /// Под что клип шёл бы, если его движение под мышью примут.
    pub tried: Vec<SoundKey>,
}

/// Слышен ли показ прямо сейчас. Спрашивают из любого потока.
pub type Sounding = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
pub struct Attention(Arc<Watched>);

struct Watched {
    exports: ExportDesk,
    /// Сколько верить тому, что рассказало окно.
    trusted_for: Duration,
    seen: Mutex<Option<Seen>>,
    sounds: Mutex<Arc<SoundsSought>>,
    sounding: OnceLock<Sounding>,
    reading: OnceLock<Reading>,
    /// Когда спросить службы снова, даже если никто не позовёт.
    next_look: Mutex<Option<Instant>>,
    /// Кто ждёт видеокарту прямо сейчас.
    waiting: Mutex<Waiting>,
}

#[derive(Default)]
struct Waiting {
    last: u64,
    wakers: Vec<(u64, Waker)>,
}

/// Работу будят, когда видеокарта освободилась, пока она держит это.
pub(super) struct Woken<'a> {
    attention: &'a Attention,
    number: u64,
}

impl Drop for Woken<'_> {
    fn drop(&mut self) {
        let mut waiting = self.attention.waiting();
        waiting.wakers.retain(|(own, _)| *own != self.number);
    }
}

struct Seen {
    sight: Sight,
    /// Когда об этом сказали: между кадрами часы окна идут дальше.
    told_at: Instant,
    /// С какого времени никто ничего не трогал.
    calm_since: Duration,
}

impl Seen {
    /// Сколько ещё верить сказанному. `None` — окно давно молчит: на него никто не смотрит и рукой в нём не ведёт.
    fn trusted_for(&self, trust: Duration) -> Option<Duration> {
        let left = trust.saturating_sub(self.told_at.elapsed());
        (!left.is_zero()).then_some(left)
    }

    /// Сколько уже спокойно. Пока правка под рукой, покоя нет.
    fn calm_for(&self, trust: Duration) -> Duration {
        let silent = self.told_at.elapsed();
        if self.sight.is_in_hand {
            // Рука была там, когда окно замолчало, и дальше отсчёт идёт от этого мига.
            return self.trusted_for(trust).map_or(silent, |_| Duration::ZERO);
        }
        (self.sight.at + silent).saturating_sub(self.calm_since)
    }

    /// Ждали ли глаза чего-нибудь, когда окно рассказывало о себе.
    const fn waited(&self) -> bool {
        self.sight.is_playing || self.sight.awaits_frame
    }
}

impl Attention {
    pub fn new(exports: ExportDesk) -> Self {
        Self::trusting(exports, TRUSTED_FOR)
    }

    /// То же, но окну верят столько.
    pub(super) fn trusting(exports: ExportDesk, trusted_for: Duration) -> Self {
        let watched = Arc::new(Watched {
            exports,
            trusted_for,
            seen: Mutex::default(),
            sounds: Mutex::default(),
            sounding: OnceLock::new(),
            reading: OnceLock::new(),
            next_look: Mutex::default(),
            waiting: Mutex::default(),
        });
        // Очередь держит внимание, а не владеет им: иначе они держали бы друг друга.
        let own = Arc::downgrade(&watched);
        watched.exports.followed_by(move || {
            if let Some(own) = own.upgrade() {
                Self(own).stir();
            }
        });
        Self(watched)
    }

    /// Очередь видео, по которой судят, свободна ли видеокарта.
    pub fn exports(&self) -> &ExportDesk {
        &self.0.exports
    }

    /// Чей показ слушать, пока окно молчит. Проигрыватель у программы один.
    pub fn listens_to(&self, sounding: Sounding) {
        let is_first = self.0.sounding.set(sounding).is_ok();
        debug_assert!(is_first, "показ у программы один");
    }

    /// Кто читает файлы ради миниатюр и лент: дочитывает он их и тогда, когда окно свёрнуто.
    pub fn knows_reading(&self, reading: Reading) {
        let is_first = self.0.reading.set(reading).is_ok();
        debug_assert!(is_first, "читает файлы для окна кто-то один");
    }

    /// Читают ли их сейчас. `None` — спросить некого.
    pub fn is_reading(&self) -> Option<bool> {
        self.0.reading.get().map(Reading::is_going_on)
    }

    /// Сколько ещё верить тому, что рассказало окно. `None` — оно молчит: его свернули, или рисовать ему нечего.
    pub(in crate::session) fn heard_for(&self) -> Option<Duration> {
        let seen = self.seen();
        seen.as_ref()?.trusted_for(self.0.trusted_for)
    }

    /// Сколько верят сказанному.
    pub(in crate::session) fn trust(&self) -> Duration {
        self.0.trusted_for
    }

    /// Службе есть что решать и без новостей, но не раньше чем через столько. Зовут это, пока её спрашивают.
    pub(in crate::session) fn looks_again_in(&self, pause: Duration) {
        let at = Instant::now() + pause;
        let mut next = self.next_look();
        *next = Some(next.map_or(at, |next| next.min(at)));
    }

    /// Сколько можно спать, если никто не позовёт. Просьбу при этом забывают: понадобится — попросят снова.
    pub(super) fn sleeps_for(&self, at_most: Duration) -> Duration {
        let next = self.next_look().take();
        next.map_or(at_most, |next| {
            at_most.min(next.saturating_duration_since(Instant::now()))
        })
    }

    fn next_look(&self) -> MutexGuard<'_, Option<Instant>> {
        let next = self.0.next_look.lock();
        next.unwrap_or_else(PoisonError::into_inner)
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.0
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Кого будить, когда видеокарта освободилась: только тех, кто её ждёт.
    pub(super) fn wakes(&self, waker: Waker) -> Woken<'_> {
        let mut waiting = self.waiting();
        waiting.last += 1;
        let number = waiting.last;
        waiting.wakers.push((number, waker));
        Woken {
            attention: self,
            number,
        }
    }

    fn seen(&self) -> MutexGuard<'_, Option<Seen>> {
        self.0.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Окно рассказывает, что в нём происходит. Правил у него нет.
    pub fn watch(&self, sight: Sight) {
        let is_worth_telling = {
            let mut seen = self.seen();
            let calm_since = match &*seen {
                Some(seen) if seen.sight.version == sight.version && !sight.is_in_hand => {
                    seen.calm_since
                }
                _ => sight.at,
            };
            let own = Seen {
                sight,
                told_at: Instant::now(),
                calm_since,
            };
            let is_held = |own: &Seen| own.waited() || own.sight.is_in_hand;
            let is_free = !is_held(&own);
            let mask = own.sight.looked_at.mask;
            let before = seen.replace(own);
            // Взялись за другую маску: первой считают её.
            let has_turned = before
                .as_ref()
                .is_none_or(|own| own.sight.looked_at.mask != mask);
            has_turned || is_free && before.as_ref().is_some_and(is_held)
        };
        // Каждый кадр будить незачем: покой уснувший отсчитает сам.
        if is_worth_telling {
            self.stir();
        }
    }

    /// Будит всех, кто ждёт видеокарту или решает, чего службам не хватает. Зовут это и очередь экспорта, и память службы, когда узнала то, чего нет в документе:
    /// спросят её заново.
    pub fn stir(&self) {
        let waiting = self.waiting();
        waiting.wakers.iter().for_each(|(_, waker)| waker.wake());
    }

    /// Окно называет звук, который ему нужен. Зовут это в каждом кадре, поэтому пока на экране всё то же, окно отдаёт прежний список, и сравнивать его не с чем. А
    /// будят, только когда нужным стало другое.
    pub fn seeks_sounds(&self, sought: &Arc<SoundsSought>) {
        {
            let mut known = self.sounds();
            if Arc::ptr_eq(&known, sought) {
                return;
            }
            let before = std::mem::replace(&mut *known, Arc::clone(sought));
            if before == *sought {
                return;
            }
        }
        self.stir();
    }

    pub fn sounds_sought(&self) -> Arc<SoundsSought> {
        Arc::clone(&self.sounds())
    }

    fn sounds(&self) -> MutexGuard<'_, Arc<SoundsSought>> {
        self.0.sounds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Пишется ли видео. Писать в плёнку может кто-то один.
    pub fn is_exporting(&self) -> bool {
        self.0.exports.queue().has_work()
    }

    /// Просит кодер: [`ExportDesk::borrow_coder`].
    pub fn borrow_coder(&self) -> Option<Coder> {
        self.0.exports.borrow_coder()
    }

    /// Рисуют ли той же видеокартой то, чего ждут глаза: начатое тяжёлое замирает. Замолчавшее окно не ждёт ничего, но пока показ в нём
    /// слышно, он идёт.
    pub fn eyes_wait(&self) -> bool {
        self.eyes_wait_for().is_some()
    }

    /// Сколько это самое большее продлится, если окно больше ничего не скажет. `None` — уже не ждут.
    pub(super) fn eyes_wait_for(&self) -> Option<Duration> {
        let (trusted, waited) = {
            let seen = self.seen();
            let seen = seen.as_ref()?;
            (seen.trusted_for(self.0.trusted_for), seen.waited())
        };
        match trusted {
            Some(left) => waited.then_some(left),
            None => {
                let sounding = self.0.sounding.get();
                let is_heard = sounding.is_some_and(|sounding| sounding());
                is_heard.then_some(LOOKS_EVERY)
            }
        }
    }

    /// Через сколько спросить ещё раз, можно ли занять видеокарту надолго. `None` — уже можно.
    pub(super) fn ask_again_in(&self, pause: Duration) -> Option<Duration> {
        if self.is_exporting() {
            return Some(LOOKS_EVERY);
        }
        self.eyes_wait_for().or_else(|| self.calm_in(pause))
    }

    /// Через сколько станет спокойно, если больше ничего не тронут. `None` — уже спокойно.
    pub fn calm_in(&self, pause: Duration) -> Option<Duration> {
        let seen = self.seen();
        let left = pause.saturating_sub(seen.as_ref()?.calm_for(self.0.trusted_for));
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

    use std::sync::atomic::{AtomicBool, Ordering};

    const PAUSE: Duration = Duration::from_secs(2);

    /// Что из тяжёлого можно начинать.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Heavy {
        Nothing,
        /// Только то, о чём попросили прямо сейчас: покоя ещё нет.
        Asked,
        Everything,
    }

    impl Attention {
        /// Что можно начинать, если рукой считать спокойную дольше `pause`.
        fn heavy(&self, pause: Duration) -> Heavy {
            if self.is_exporting() || self.eyes_wait() {
                Heavy::Nothing
            } else if self.calm_in(pause).is_none() {
                Heavy::Everything
            } else {
                Heavy::Asked
            }
        }
    }

    fn attention() -> Attention {
        Attention::new(ExportDesk::alone(Box::new(FakeRunner::default()), 1))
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

    /// Свёрнутое окно кадров не рисует и о том, что ждать перестало, не скажет. Помнят ему это недолго, и руку тоже: дальше покой считают с
    /// мига, когда оно замолчало.
    #[test]
    fn a_silent_window_is_not_waited_for_long() {
        let trust = Duration::from_millis(60);
        let desk = ExportDesk::alone(Box::new(FakeRunner::default()), 1);
        let attention = Attention::trusting(desk, trust);
        for (is_playing, awaits_frame, is_in_hand) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            attention.watch(Sight {
                is_playing,
                awaits_frame,
                is_in_hand,
                ..still(10)
            });
            let calm = Duration::from_millis(1);
            std::thread::sleep(calm * 5);
            assert_ne!(attention.heavy(calm), Heavy::Everything, "окно ещё на виду");
            std::thread::sleep(trust);
            assert!(!attention.eyes_wait());
            assert_eq!(attention.heavy(calm), Heavy::Everything);
        }
    }

    /// Показ в свёрнутом окне слышно: он идёт, и видеокарта занята им.
    #[test]
    fn a_show_that_is_heard_goes_on_without_frames() {
        let desk = ExportDesk::alone(Box::new(FakeRunner::default()), 1);
        let attention = Attention::trusting(desk, Duration::from_millis(1));
        let is_heard = Arc::new(AtomicBool::new(true));
        let sounding = Arc::clone(&is_heard);
        attention.listens_to(Arc::new(move || sounding.load(Ordering::SeqCst)));
        attention.watch(Sight {
            is_playing: true,
            ..still(10)
        });
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(attention.heavy(Duration::ZERO), Heavy::Nothing);
        is_heard.store(false, Ordering::SeqCst);
        assert_eq!(attention.heavy(Duration::ZERO), Heavy::Everything);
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

    /// Записывает в очередь настоящий заказ.
    fn order_a_film(desk: &ExportDesk) {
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
        let submitted = desk.submit(request, &project, Default::default(), &shelves);
        submitted.unwrap();
    }

    /// Пока пишется видео, второго кодера рядом нет — есть окно или нет.
    #[test]
    fn an_export_has_the_card_for_itself() {
        let desk = ExportDesk::alone(Box::new(FakeRunner::default()), 1);
        let attention = Attention::new(desk.clone());
        order_a_film(&desk);
        assert!(attention.is_exporting());
        assert_eq!(attention.heavy(PAUSE), Heavy::Nothing);
    }
}
