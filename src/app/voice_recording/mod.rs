//! Запись голоса: от нажатия до дубля на монтаже.
//!
//! Микрофон включается до отсчёта, поэтому первое слово не теряется, даже если его сказали чуть
//! раньше нуля. Здесь живёт одна идущая запись; документ и проигрыватель меняет приложение.
mod placement;
#[cfg(test)]
pub(super) mod tests;

pub(super) use crate::engine::recorder::is_take;
pub(super) use placement::Heard;

use super::voice_takes::TakeTurn;
use crate::engine::recorder::VoiceRun;
use crate::model::project::TakePlace;
use crate::model::settings::FrameRate;
use crate::model::time::Time;
use crate::session::{door::Hurry, window::HeldVoice};
use crate::state::client_view::Seat;
use crate::state::last_choice::ChoiceTurn;
use crate::state::voice::{MicrophoneSound, PEAKS_PER_SECOND, VoiceStage, VoiceView};
use kernel::{Host, ProjectTurn, Warrant};
use media_engine::{
    error::EngineError,
    recording::{Cutoff, LostSound, MicrophoneSign, RecordingPhase, Take, TakePart},
    time::MediaTime,
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// Сколько монтаж должен проиграть, чтобы часы карты успокоились. Привязка дальше не меняется.
const SETTLING: Duration = Duration::from_secs(1);
/// Тише этого у включённого микрофона не бывает: он всегда слышит хотя бы комнату.
const DEAD_SILENCE: f32 = 0.000_3;
/// Сколько секунд такой тишины считать неисправностью.
const DEAD_SILENCE_SECONDS: usize = 2;
/// На столько секунд звук монтажа может разойтись с привязкой, пока это незаметно на слух.
const STUTTER_SECONDS: f64 = 0.06;

/// Кто включил микрофон. Программа останавливает только своё, а человек — любое.
#[derive(Debug, Clone)]
pub(super) enum StartedBy {
    Person,
    /// Программа. Уйти и вернуться она вправе: запись всё ещё её, потому что узнают её по коннектору (`held`). А идёт запись, пока держится
    /// разрешение, на котором о ней просили.
    Program {
        /// Её имя: оно на плашке до самого конца записи.
        name: Arc<str>,
        allowed: Warrant,
        /// Пока запись жива, об отзыве из другого окна узнают за секунду, даже если новость о нём потерялась.
        #[expect(dead_code, reason = "держат ради того, чтобы оно было живо")]
        watched: Hurry,
        /// Этим программа останавливает запись сама, без кадра окна.
        held: Arc<HeldVoice>,
        /// До этого мига верно, что человек видел, кто включает микрофон.
        opens_by: Instant,
    },
}

impl StartedBy {
    /// Просила ли программа закончить. Человек заканчивает запись сам, кнопкой.
    pub(super) fn is_stopped(&self) -> bool {
        matches!(self, Self::Program { held, .. } if held.is_stopped())
    }

    /// Чем поток микрофона сам узнаёт, что слушать больше нельзя: программа просила закончить, право её отобрали или вышел срок. Кадра окна он не ждёт. Запись человека никто не обрывает.
    pub(super) fn cutoff(&self, host: &Host) -> Cutoff {
        let Self::Program {
            allowed,
            held,
            opens_by,
            ..
        } = self
        else {
            return Cutoff::never();
        };
        let (host, allowed, stop) = (host.clone(), allowed.clone(), held.stop_sign());
        // Вопрос ядру, а не только к пометке на разрешении: срок вышел — заметить это должен кто-то, кроме просьб.
        let is_due = move || stop.is_up() || host.lapse_of(&allowed).is_some();
        Cutoff::when(is_due).opens_by(*opens_by)
    }

    /// Разрешение программы. У записи человека его нет: своё у него не отбирают.
    pub(super) const fn warrant(&self) -> Option<&Warrant> {
        match self {
            Self::Person => None,
            Self::Program { allowed, .. } => Some(allowed),
        }
    }
}

/// Проигрывание, под которое говорят.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Accompaniment {
    /// Монтаж играет.
    Montage,
    /// Играть нечего: монтаж пуст или плейхед в самом конце.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Opening,
    Counting {
        ends_at: f64,
    },
    Rolling {
        since: f64,
        accompaniment: Accompaniment,
    },
    Finishing,
}

/// Что приложение должно сделать после очередного шага.
#[derive(Debug, PartialEq)]
pub(super) enum VoiceStep {
    /// Отсчёт кончился: пора играть монтаж.
    Go,
    Done(Take),
    Failed(EngineError),
}

/// Чем кончилась запись, которой не дали следующего кадра.
pub(super) enum LastWord {
    Take(Take),
    Failed(EngineError),
    /// Диск не отвечает; файл допишется, когда сможет.
    StillSaving,
}

/// С чего запись начинается. Адрес берут сразу: пока человек говорит, открыть могут и другое.
pub(super) struct VoiceStart {
    /// Которая это запись по счёту.
    pub turn: TakeTurn,
    pub project: ProjectTurn,
    /// Ветка и монтаж, под который говорят.
    pub seat: Seat,
    /// Место на нём.
    pub at: Time,
    pub started_by: StartedBy,
    /// На каком ходу выбора просили.
    pub asked: ChoiceTurn,
    pub countdown: Duration,
}

pub(super) struct VoiceRecording {
    run: Box<dyn VoiceRun>,
    stage: Stage,
    turn: TakeTurn,
    project: ProjectTurn,
    seat: Seat,
    start: Time,
    started_by: StartedBy,
    /// Сколько секунд отсчитывать.
    countdown: f64,
    /// На каком ходу выбора просили дубль: сперва это начало записи, а потом нажатие «стоп».
    asked: ChoiceTurn,
    /// Привязка места монтажа к часам.
    heard: Option<Heard>,
    /// Кадр, в котором кончился отсчёт, если микрофон к тому мигу ещё ничего не передал.
    called_unheard: Option<Instant>,
    /// Когда монтаж впервые стал слышен.
    heard_since: Option<Instant>,
    has_stuttered: bool,
    /// Когда пришёл последний столбик волны, по времени окна.
    fresh_at: f64,
    is_cancelled: bool,
    /// Дописанного файла больше не ждут: так решил человек, закрывая окно.
    is_given_up: bool,
    /// Прозвучавшее на отсчёте тоже оставляют файлом: отсчёта никто не отменял, программу закончила система.
    keeps_countdown: bool,
    /// Чем она кончилась, уже сказано. Держат её, пока устройство не отпустит микрофон: иначе знак погас бы раньше.
    is_only_a_light: bool,
}

impl VoiceRecording {
    pub(super) fn new(run: Box<dyn VoiceRun>, begun: VoiceStart) -> Self {
        Self {
            run,
            turn: begun.turn,
            project: begun.project,
            seat: begun.seat,
            started_by: begun.started_by,
            asked: begun.asked,
            countdown: begun.countdown.as_secs_f64(),
            stage: Stage::Opening,
            start: begun.at,
            heard: None,
            called_unheard: None,
            heard_since: None,
            has_stuttered: false,
            fresh_at: 0.0,
            is_cancelled: false,
            is_given_up: false,
            keeps_countdown: false,
            is_only_a_light: false,
        }
    }

    pub(super) fn view(&self) -> VoiceView {
        let program = match &self.started_by {
            StartedBy::Person => None,
            StartedBy::Program { name, .. } => Some(Arc::clone(name)),
        };
        VoiceView::preparing(self.start, program)
    }

    pub(super) const fn turn(&self) -> TakeTurn {
        self.turn
    }

    pub(super) const fn project(&self) -> ProjectTurn {
        self.project
    }

    pub(super) const fn seat(&self) -> Seat {
        self.seat
    }

    pub(super) fn is_microphone_open(&self) -> bool {
        self.microphone().is_lit()
    }

    /// Что с её устройством.
    pub(super) fn microphone(&self) -> MicrophoneSign {
        self.run.microphone()
    }

    /// Знак того же устройства для чужих потоков.
    pub(super) fn light(&self) -> Arc<dyn Fn() -> MicrophoneSign + Send + Sync> {
        self.run.light()
    }

    pub(super) fn phase(&self) -> RecordingPhase {
        self.run.phase()
    }

    pub(super) fn lost(&self) -> LostSound {
        self.run.lost()
    }

    pub(super) const fn started_by(&self) -> &StartedBy {
        &self.started_by
    }

    fn is_rolling(&self) -> bool {
        matches!(self.stage, Stage::Rolling { .. })
    }

    /// Говорят ли уже: до этого запись можно только отменить. Отсчёт окно показывает кадрами, а кончается он и без них, по часам микрофона: свёрнутое окно этого мига не увидит.
    pub(super) fn is_speaking(&self) -> bool {
        self.is_rolling() || (!self.is_finishing() && self.run.has_speech())
    }

    /// Есть ли что беречь.
    pub(super) fn has_speech(&self) -> bool {
        self.run.has_speech()
    }

    /// То же для чужих потоков.
    pub(super) fn speech(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        self.run.speech()
    }

    /// Сказанное, которого ещё нет на диске: кончится программа — не станет и его. `None` — всё записано или беречь нечего.
    pub(super) fn unsaved(&self) -> Option<MediaTime> {
        self.run.unsaved()
    }

    /// Не кончено ли с ней. Кончено — это когда дубль поставили или о её конце сказали: готовый файл, о котором никто не знает, человеку не поможет.
    pub(super) fn is_unfinished(&self) -> bool {
        match self.run.phase() {
            RecordingPhase::Opening | RecordingPhase::Recording => self.run.unsaved().is_some(),
            RecordingPhase::Finished(_) | RecordingPhase::Failed(_) => {
                !self.is_kept_for_its_light()
            }
        }
    }

    /// Дубль готов, а места ему ещё не нашли.
    pub(super) fn awaits_its_place(&self) -> bool {
        let is_ready = matches!(self.run.phase(), RecordingPhase::Finished(_));
        is_ready && !self.is_kept_for_its_light()
    }

    /// Ждать ли её, закрывая окно.
    pub(super) fn holds_closing(&self) -> bool {
        !self.is_given_up && self.is_unfinished()
    }

    /// Человек закрывает окно, зная, что сказанное ещё не записано.
    pub(super) const fn is_given_up(&mut self) {
        self.is_given_up = true;
    }

    /// Закрывать он передумал.
    pub(super) const fn is_taken_back(&mut self) {
        self.is_given_up = false;
    }

    /// Программу заканчивает система. Отсчёта человек не отменял, и на нём уже могли говорить.
    pub(super) const fn keeps_its_countdown(&mut self) {
        self.keeps_countdown = true;
    }

    /// Оставить ли файлом и то, что прозвучало на отсчёте.
    pub(super) const fn has_countdown_to_keep(&self) -> bool {
        self.keeps_countdown
    }

    /// Ждать от неё больше нечего: отменена без единого сказанного слова или всё о ней сказано, и устройство отпустило.
    pub(super) fn is_gone(&self) -> bool {
        let is_going = matches!(
            self.run.phase(),
            RecordingPhase::Opening | RecordingPhase::Recording
        );
        self.is_kept_for_its_light() && !is_going && !self.is_microphone_open()
    }

    /// Дубля из неё не будет и говорить о ней нечего: держат её только ради знака микрофона.
    pub(super) fn is_kept_for_its_light(&self) -> bool {
        self.is_only_a_light || (self.is_cancelled && !self.run.has_speech())
    }

    /// О её конце сказали.
    pub(super) const fn is_told_about(&mut self) {
        self.is_only_a_light = true;
    }

    pub(super) fn hurries(&self, disk_answers_within: Duration, until: Instant) {
        self.run.hurries(disk_answers_within, until);
    }

    /// На сколько кадр опоздал к концу отсчёта. Отсчёт кончается по часам микрофона, а кадр приходит, когда придёт: человек за это время уже говорит.
    pub(super) fn lateness(&self) -> Duration {
        let since = self.run.speech_since();
        let late = since.and_then(|since| Instant::now().checked_duration_since(since));
        late.unwrap_or_default()
    }

    pub(super) fn is_finishing(&self) -> bool {
        self.stage == Stage::Finishing
    }

    /// Монтаж уже звучал во время этой записи: до того пауза означает лишь разгон.
    pub(super) fn has_played(&self) -> bool {
        self.heard_since.is_some()
    }

    /// Монтаж должен играть, пока идёт запись.
    pub(super) fn needs_playback(&self) -> bool {
        let montage = Accompaniment::Montage;
        matches!(self.stage, Stage::Rolling { accompaniment, .. } if accompaniment == montage)
    }

    /// Отсчёт кончился, монтаж пущен либо играть нечего.
    pub(super) fn roll(&mut self, accompaniment: Accompaniment, now: f64) {
        self.stage = Stage::Rolling {
            since: now - self.lateness().as_secs_f64(),
            accompaniment,
        };
        if self.run.speech_since().is_none() {
            self.called_unheard = Some(Instant::now());
        }
    }

    /// Когда человеку можно было говорить. Отвечает сам микрофон, своими часами, а кадр окна приходит, когда придёт. Бывает, что кадр пришёл раньше первого звука: тогда верят тому, кто раньше,
    /// чтобы ничего не спрятать под край клипа.
    fn speaks_since(&self) -> Option<Instant> {
        let by_microphone = self.run.speech_since();
        by_microphone.into_iter().chain(self.called_unheard).min()
    }

    /// Сколько ещё отсчитывать. Счёт ведёт микрофон, от своего первого звука; пока он молчит — окно.
    fn left_to_count(&self, ends_at: f64, now: f64) -> f64 {
        self.run.speech_since().map_or(ends_at - now, |since| {
            since
                .saturating_duration_since(Instant::now())
                .as_secs_f64()
        })
    }

    /// Проигрыватель сообщает, какое место монтажа слышно.
    pub(super) fn hear(&mut self, heard: Heard) {
        if !self.needs_playback() {
            return;
        }
        let first = *self.heard_since.get_or_insert(heard.at);
        if heard.at.saturating_duration_since(first) <= SETTLING {
            self.heard = Some(heard);
        } else if self
            .heard
            .is_some_and(|anchor| anchor.drift(heard) > STUTTER_SECONDS)
        {
            self.has_stuttered = true;
        }
    }

    /// Просит закончить и сохранить сказанное.
    pub(super) fn finish(&mut self, asked: ChoiceTurn) {
        // «Стоп» нажимают один раз, а дописывают файл потом.
        if !self.is_finishing() {
            self.asked = asked;
        }
        self.run.finish();
        self.stage = Stage::Finishing;
    }

    pub(super) const fn asked(&self) -> ChoiceTurn {
        self.asked
    }

    /// Человек отменил запись: она уходит вместе с файлом, если сказать ничего не успели. Держать её после этого надо, пока она не [кончится](Self::is_gone).
    pub(super) fn abandon(&mut self) {
        self.is_cancelled = true;
        self.run.abandon();
    }

    /// Файлы со сказанным, из которых дубля не вышло.
    pub(super) fn left(&self) -> Vec<PathBuf> {
        self.run.left()
    }

    /// Монтаж доиграл: дальше говорят в тишине, и остановка проигрывателя уже ничего не значит.
    pub(super) fn outlive_montage(&mut self) {
        if let Stage::Rolling { accompaniment, .. } = &mut self.stage {
            *accompaniment = Accompaniment::Nothing;
        }
    }

    /// Звук монтажа сбивался, и сказанное после сбоя могло сдвинуться.
    pub(super) fn has_stuttered(&self) -> bool {
        self.has_stuttered
    }

    /// Обычный шаг кадра. `now` — время окна в секундах, `view` — то, что покажут панели.
    pub(super) fn advance(&mut self, now: f64, view: &mut VoiceView) -> Option<VoiceStep> {
        let fresh = self.run.peaks_after(view.peaks.len());
        if !fresh.is_empty() || !self.is_rolling() {
            self.fresh_at = now;
        }
        view.peaks.extend(fresh);
        view.lost = self.run.lost();
        // Запись могла кончиться и сама. Дубль порой ждёт, пока рука отпустит ползунок, но «идёт запись» при закрытом микрофоне было бы неправдой.
        if !self.is_microphone_open() && (self.is_speaking() || self.is_finishing()) {
            view.stage = VoiceStage::Saving;
        }
        match self.run.phase() {
            RecordingPhase::Finished(take) => return Some(VoiceStep::Done(take)),
            RecordingPhase::Failed(error) => return Some(VoiceStep::Failed(error)),
            _ if !self.is_microphone_open() => return None,
            RecordingPhase::Recording if self.stage == Stage::Opening => {
                self.stage = Stage::Counting {
                    ends_at: now + self.countdown,
                };
            }
            RecordingPhase::Opening | RecordingPhase::Recording => {}
        }
        let mut step = None;
        view.stage = match self.stage {
            Stage::Opening => VoiceStage::Preparing,
            Stage::Counting { ends_at } if self.left_to_count(ends_at, now) <= 0.0 => {
                let spoken = self.lateness().as_secs_f64();
                let spoken = (spoken * f64::from(PEAKS_PER_SECOND)) as usize;
                view.hidden_peaks = view.peaks.len().saturating_sub(spoken);
                step = Some(VoiceStep::Go);
                VoiceStage::Recording(MicrophoneSound::Heard)
            }
            Stage::Counting { ends_at } => {
                let left = self.left_to_count(ends_at, now).min(self.countdown);
                VoiceStage::Counting(left.ceil() as u32)
            }
            Stage::Rolling { since, .. } => {
                view.elapsed = Time::try_from_secs_f64(now - since).unwrap_or(view.elapsed);
                let is_stuck = now - self.fresh_at >= DEAD_SILENCE_SECONDS as f64;
                VoiceStage::Recording(if is_stuck || is_dead_silent(&view.peaks) {
                    MicrophoneSound::Missing
                } else {
                    MicrophoneSound::Heard
                })
            }
            Stage::Finishing => VoiceStage::Saving,
        };
        step
    }

    /// Места файлов дубля, по порядку. Пусто — после начала ничего не сказано.
    pub(super) fn places(&self, take: &Take, rate: FrameRate) -> Vec<(TakePart, TakePlace)> {
        // Слышен был монтаж — дубль встаёт под то, что слышали. Не было его, или он зазвучал уже после всего сказанного, — туда, где кончился отсчёт по часам микрофона. Кадр окна здесь ничего не
        // решает: он приходит, когда придёт.
        let by_start = self.speaks_since().map(|at| Heard {
            position: self.start,
            at,
        });
        let anchors = self.heard.into_iter().chain(by_start);
        let places = anchors.map(|heard| placement::places(self.start, heard, take, rate));
        let mut found = places.filter(|places| !places.is_empty());
        found.next().unwrap_or_default()
    }

    /// Останавливает запись и ждёт её файл до срока. Нужно там, где следующего кадра уже не будет.
    pub(super) fn finish_now(&mut self, asked: ChoiceTurn, until: Instant) -> LastWord {
        self.finish(asked);
        loop {
            match self.run.phase() {
                RecordingPhase::Finished(take) => return LastWord::Take(take),
                RecordingPhase::Failed(error) => return LastWord::Failed(error),
                _ if Instant::now() > until => return LastWord::StillSaving,
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        }
    }
}

/// Последние секунды — полная тишина.
fn is_dead_silent(peaks: &[f32]) -> bool {
    let enough = DEAD_SILENCE_SECONDS * PEAKS_PER_SECOND as usize;
    let latest = peaks.len().checked_sub(enough).map(|from| &peaks[from..]);
    latest.is_some_and(|latest| latest.iter().all(|peak| *peak < DEAD_SILENCE))
}
