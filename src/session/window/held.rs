//! Микрофон, включённый по просьбе программы. Остановить его она вправе в любой миг, и ни кадра, ни очереди просьб окна для этого не ждут: свёрнутое окно кадров не рисует, а слушать
//! человека после слова «стоп» нельзя.
//!
//! Чья сейчас запись и открыт ли микрофон, знает окно. Сюда оно кладёт не слова об этом, а сами признаки: знак остановки спрашивает поток микрофона, индикатор горит у устройства.
use media_engine::recording::MicrophoneSign;
use protocol::{
    ClientId, OperationId,
    window::{VoiceRecordingEnd, VoiceRecordingStage, VoiceRecordingState},
};
use std::{
    fmt,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Ответ самого устройства или его записи. Спрашивать можно из любого потока.
pub type Ask<Answer> = Arc<dyn Fn() -> Answer + Send + Sync>;

/// Что говорит о записи её устройство, какой бы кадр окно ни нарисовало последним.
#[derive(Clone)]
pub struct DeviceSigns {
    /// Что с микрофоном на самом деле.
    pub light: Ask<MicrophoneSign>,
    /// Сказано ли что-нибудь после отсчёта.
    pub speech: Ask<bool>,
}

/// Как часто смотреть, закрылось ли устройство.
const LOOKS_EVERY: Duration = Duration::from_millis(5);

/// Программа просила закончить. Копия — тот же знак, и назад его не берут.
#[derive(Clone, Debug, Default)]
pub struct StopSign(Arc<AtomicBool>);

impl StopSign {
    pub fn is_up(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    fn raise(&self) {
        // Один порядок с индикатором на всех: поток микрофона сперва зажигает его, а потом смотрит на знак, здесь наоборот, и хотя бы один другого увидит.
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Что известно об устройстве записи.
enum Device {
    /// До микрофона дело не дошло. Дойдёт — его поток сперва посмотрит на знак остановки.
    Untouched,
    /// Поток микрофона уже запускают, а индикатора у окна ещё нет: открыто ли устройство, сказать нечем.
    Starting,
    Lit(Ask<MicrophoneSign>),
}

/// Запись одной программы. Держит её окно, вместе с самой записью: отпустило — останавливать больше нечего.
pub struct HeldVoice {
    /// Просьба, с которой она началась.
    asked: OperationId,
    /// От той ли программы пришёл этот клиент: соединений у неё бывает и несколько.
    is_own: Box<dyn Fn(ClientId) -> bool + Send + Sync>,
    stop: StopSign,
    /// Срок вышел, и программе отказали: начать запись окно уже не вправе, даже если ещё об этом не знает.
    is_refused: AtomicBool,
    device: Mutex<Device>,
}

impl fmt::Debug for HeldVoice {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut told = out.debug_struct("HeldVoice");
        told.field("stop", &self.stop).finish_non_exhaustive()
    }
}

impl HeldVoice {
    pub fn by(
        asked: OperationId,
        is_own: impl Fn(ClientId) -> bool + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            asked,
            is_own: Box::new(is_own),
            stop: StopSign::default(),
            is_refused: AtomicBool::new(false),
            device: Mutex::new(Device::Untouched),
        })
    }

    /// Чем поток микрофона узнаёт об остановке сам.
    pub fn stop_sign(&self) -> StopSign {
        self.stop.clone()
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.is_up()
    }

    /// Говорят до того, как запустить поток микрофона.
    pub fn is_starting(&self) {
        self.device_is(Device::Starting);
    }

    pub fn listens(&self, signs: DeviceSigns) {
        self.device_is(Device::Lit(signs.light));
    }

    fn device_is(&self, device: Device) {
        *self.device.lock().unwrap_or_else(PoisonError::into_inner) = device;
    }

    /// Точно ли закрыт микрофон. Неизвестно — значит, нет.
    fn is_shut(&self) -> bool {
        let device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        match &*device {
            Device::Untouched => true,
            Device::Starting => false,
            Device::Lit(sign) => !sign().is_lit(),
        }
    }

    /// Ждёт, пока устройство закроется. `false` — за это время оно так и не отпустило.
    fn falls_silent_within(&self, within: Duration) -> bool {
        let until = Instant::now() + within;
        while !self.is_shut() {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(LOOKS_EVERY);
        }
        true
    }
}

/// Чем кончилась просьба остановить.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stopped {
    /// Микрофон закрыт. Дубль окно поставит с ближайшим кадром.
    Yes,
    /// Велели, а устройство всё ещё слушает.
    StillListening,
    /// Записи этой программы нет. Чужую не трогают.
    NotOwn,
}

#[derive(Default)]
pub(super) struct VoiceBoard {
    held: Mutex<Weak<HeldVoice>>,
    /// Устройства записей, чьими бы они ни были, последняя — в конце. Прежнее система могла так и не отпустить, и пока она молчит, о нём помнят.
    signs: Mutex<Vec<DeviceSigns>>,
}

impl VoiceBoard {
    pub fn hold(&self, held: &Arc<HeldVoice>) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(held);
    }

    pub fn listens(&self, signs: DeviceSigns) {
        let mut known = self.signs.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|own| (own.light)().is_lit());
        known.push(signs);
    }

    fn held(&self) -> Option<Arc<HeldVoice>> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.upgrade()
    }

    /// Поднимает знак остановки над записью этой программы. `None` — её записи нет.
    pub fn raise(&self, client: ClientId) -> Option<Arc<HeldVoice>> {
        // Чей это клиент, спрашивают у ядра, и уже без замка.
        let held = self.held().filter(|held| (held.is_own)(client))?;
        held.stop.raise();
        Some(held)
    }

    pub fn stop(&self, client: ClientId, within: Duration) -> Stopped {
        let Some(held) = self.raise(client) else {
            return Stopped::NotOwn;
        };
        if held.falls_silent_within(within) {
            Stopped::Yes
        } else {
            Stopped::StillListening
        }
    }

    /// Этой просьбе отказали, не дождавшись окна. Отказать могли и другой, пока идёт запись прежней: прежней это не касается.
    pub fn is_refused(&self, asked: &OperationId) {
        if let Some(held) = self.held().filter(|held| held.asked == *asked) {
            held.is_refused.store(true, Ordering::Release);
        }
    }

    /// Окно рассказывает, что занято записью, а её уже отказались ждать: кадра, чтобы узнать об этом, у него не было.
    pub fn is_over_unseen(&self) -> bool {
        let held = self.held();
        held.is_some_and(|held| held.is_refused.load(Ordering::Acquire))
    }

    /// Рассказ окна стареет вместе с его кадром. Что известно точнее, берут у самого устройства.
    pub fn correct(&self, told: &mut VoiceRecordingState) {
        let signs = {
            let known = self.signs.lock().unwrap_or_else(PoisonError::into_inner);
            known.clone()
        };
        let mut has_speech = false;
        if let Some(latest) = signs.last() {
            let light = MicrophoneSign::of_all(signs.iter().map(|own| (own.light)()));
            told.is_microphone_open = light.is_lit();
            told.microphone_does_not_answer = light == MicrophoneSign::DoesNotAnswer;
            has_speech = (latest.speech)();
        }
        if self.is_over_unseen() {
            *told = VoiceRecordingState {
                is_microphone_open: told.is_microphone_open,
                microphone_does_not_answer: told.microphone_does_not_answer,
                last: told.last.take(),
                ..VoiceRecordingState::default()
            };
            return;
        }
        let is_early = matches!(
            told.stage,
            VoiceRecordingStage::Preparing | VoiceRecordingStage::Counting
        );
        if is_early && has_speech {
            // Отсчёт кончился и без кадра.
            told.stage = VoiceRecordingStage::Recording;
            told.starts_in = None;
        }
        if !self.held().is_some_and(|held| held.is_stopped()) {
            return;
        }
        match told.stage {
            VoiceRecordingStage::Idle | VoiceRecordingStage::Saving => {}
            // Сказано ещё ничего не было: остановленное на отсчёте отменяется, и решать окну здесь нечего.
            VoiceRecordingStage::Preparing | VoiceRecordingStage::Counting => {
                *told = VoiceRecordingState {
                    is_microphone_open: told.is_microphone_open,
                    microphone_does_not_answer: told.microphone_does_not_answer,
                    last: Some(VoiceRecordingEnd::Cancelled),
                    ..VoiceRecordingState::default()
                };
            }
            // Слушать перестали, а где встал дубль, скажет окно.
            VoiceRecordingStage::Recording => told.stage = VoiceRecordingStage::Saving,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: ClientId = ClientId(1);
    const OTHER: ClientId = ClientId(2);
    const SOON: Duration = Duration::from_millis(40);

    fn operation(name: &str) -> OperationId {
        OperationId::new(name).unwrap()
    }

    fn lit(is_on: &Arc<AtomicBool>) -> DeviceSigns {
        let is_on = Arc::clone(is_on);
        DeviceSigns {
            light: Arc::new(move || match is_on.load(Ordering::SeqCst) {
                true => MicrophoneSign::On,
                false => MicrophoneSign::Off,
            }),
            speech: Arc::new(|| false),
        }
    }

    /// Остановить можно своё и только пока оно живо. Ответ «остановлено» значит, что устройство и правда закрыто.
    #[test]
    fn only_a_living_recording_of_its_own_is_stopped() {
        let board = VoiceBoard::default();
        assert_eq!(board.stop(OWN, SOON), Stopped::NotOwn, "записи нет");
        let held = HeldVoice::by(operation("one"), |client| client == OWN);
        board.hold(&held);
        assert_eq!(board.stop(OTHER, SOON), Stopped::NotOwn);
        assert!(!held.is_stopped());
        // Поток уже запускают, а индикатора ещё нет. «Закрыто» об этом не говорят.
        held.is_starting();
        assert_eq!(board.stop(OWN, SOON), Stopped::StillListening);
        let is_on = Arc::new(AtomicBool::new(true));
        held.listens(lit(&is_on));
        assert_eq!(board.stop(OWN, SOON), Stopped::StillListening);
        assert!(held.is_stopped());
        is_on.store(false, Ordering::SeqCst);
        assert_eq!(board.stop(OWN, SOON), Stopped::Yes);
        drop(held);
        assert_eq!(board.stop(OWN, SOON), Stopped::NotOwn, "запись кончилась");
    }

    /// Кадров нет, и рассказ окна стоит на «идёт запись». Читающему говорят то, что есть.
    #[test]
    fn a_stale_story_is_corrected_by_the_device() {
        let board = VoiceBoard::default();
        let held = HeldVoice::by(operation("one"), |_| true);
        board.hold(&held);
        let is_on = Arc::new(AtomicBool::new(true));
        board.listens(lit(&is_on));
        let story = VoiceRecordingState {
            stage: VoiceRecordingStage::Recording,
            is_microphone_open: true,
            ..VoiceRecordingState::default()
        };
        let mut told = story.clone();
        board.correct(&mut told);
        assert_eq!(told, story);
        // Второй просьбе той же программы отказали: окно занято её же записью. Запись от этого не кончилась.
        board.is_refused(&operation("two"));
        board.correct(&mut told);
        assert_eq!(told, story);
        is_on.store(false, Ordering::SeqCst);
        assert_eq!(board.stop(OWN, SOON), Stopped::Yes);
        board.correct(&mut told);
        assert_eq!(told.stage, VoiceRecordingStage::Saving);
        assert!(!told.is_microphone_open);
        for stage in [
            VoiceRecordingStage::Preparing,
            VoiceRecordingStage::Counting,
        ] {
            let mut early = VoiceRecordingState {
                stage,
                starts_in: Some(2),
                ..story.clone()
            };
            board.correct(&mut early);
            let cancelled = VoiceRecordingState {
                last: Some(VoiceRecordingEnd::Cancelled),
                ..VoiceRecordingState::default()
            };
            assert_eq!(early, cancelled, "{stage:?}");
        }
        let mut idle = VoiceRecordingState::default();
        board.correct(&mut idle);
        assert_eq!(idle, VoiceRecordingState::default());
        // После отсчёта уже говорили, а кадра с его концом не было: такую запись не отменяют, а сохраняют.
        board.listens(DeviceSigns {
            speech: Arc::new(|| true),
            ..lit(&is_on)
        });
        let mut unseen = VoiceRecordingState {
            stage: VoiceRecordingStage::Preparing,
            ..story
        };
        board.correct(&mut unseen);
        assert_eq!(unseen.stage, VoiceRecordingStage::Saving);
        assert_eq!(unseen.last, None);
    }

    /// Прежнее устройство система так и не отпустила, а рядом пишут новую запись. Кончилась она — о прежнем всё ещё помнят, пока система не ответит.
    #[test]
    fn a_device_that_never_answered_is_not_forgotten_behind_a_newer_one() {
        let board = VoiceBoard::default();
        let tells = |sign: &Arc<Mutex<MicrophoneSign>>| {
            let sign = Arc::clone(sign);
            DeviceSigns {
                light: Arc::new(move || *sign.lock().unwrap()),
                speech: Arc::new(|| false),
            }
        };
        let [former, newer] = [MicrophoneSign::On; 2].map(|sign| Arc::new(Mutex::new(sign)));
        board.listens(tells(&former));
        *former.lock().unwrap() = MicrophoneSign::DoesNotAnswer;
        let told = || {
            let mut told = VoiceRecordingState::default();
            board.correct(&mut told);
            (told.is_microphone_open, told.microphone_does_not_answer)
        };
        assert_eq!(told(), (true, true));
        board.listens(tells(&newer));
        assert_eq!(told(), (true, false), "слушает новая");
        *newer.lock().unwrap() = MicrophoneSign::Off;
        assert_eq!(told(), (true, true), "новая кончилась, прежняя молчит");
        *former.lock().unwrap() = MicrophoneSign::Off;
        assert_eq!(told(), (false, false));
    }
}
