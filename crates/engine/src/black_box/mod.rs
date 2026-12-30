//! Чёрный ящик в программе — единственный владелец рекордера: заводит журнал [`trace`], следит за бедами,
//! отдаёт состояние и список происшествий, пишет отчёты и останавливается вместе с окном.
//!
//! Настройки приходят параметром: файлов настроек этот модуль не читает. Не завёлся — редактор работает
//! дальше, а причину показывает [`BlackBox::broken`].

pub mod captures;
mod desk;
mod errand;
mod evidence;
mod incident;
mod signals;
#[cfg(test)]
mod tests;
mod witness;

pub use captures::{CaptureStatus, CaptureWish, Captures};
pub use desk::ReportRefusal;
pub use errand::Errand;
pub use incident::{Cause, Happening, Incident, IncidentState, Step};
pub use recorder::{DiskState, FragmentId, Settings, Status};
pub use witness::{JournalQuestion, NoAnswer, ToldIncident, When, Witness, subject_of};

use desk::{Answer, Desk, Job};
use evidence::{ProgramFacts, Report};
use incident::Told;
use recorder::{
    Correction, FlightRecorder, Folders, FragmentInfo, FragmentState, PinRefused, Ports, Settled,
};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};
use trace::{JobId, Limits, Recorder, Window};

/// Что вышло из просьбы сохранить отчёт.
pub type ReportNews = Result<PathBuf, ReportRefusal>;

/// Почему чёрный ящик не завёлся.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Broken {
    /// Отведённой памяти не хватает даже на один поток.
    MemoryTooSmall,
    /// Журнал процесса уже завёл кто-то другой.
    JournalTaken,
    /// Система не дала поток.
    System(String),
}

pub struct BlackBox {
    live: Option<Live>,
    /// Почему не завёлся.
    broken: Option<Broken>,
    /// Настройки, применённые в последний раз.
    settings: Settings,
    corrections: Vec<Correction>,
    /// Кольца, с которыми заведён журнал: другие появятся только со следующим запуском.
    rings: Limits,
    facts: ProgramFacts,
}

struct Live {
    flight: Arc<FlightRecorder>,
    journal: Recorder,
    desk: Desk,
    /// Разобранные происшествия. `None` — разбор заказан или невозможен.
    told: HashMap<FragmentId, Option<Told>>,
    is_saving: bool,
    captures: Captures,
}

impl BlackBox {
    /// Без рекордера: так собирается программа в проверках, которым журнал не нужен.
    pub fn absent(settings: Settings) -> Self {
        Self {
            live: None,
            broken: None,
            rings: settings.rings(),
            settings,
            corrections: Vec::new(),
            facts: ProgramFacts::default(),
        }
    }

    /// Заводит журнал всей программы. Зовут один раз и раньше всех, кто в него пишет.
    pub fn start(settings: Settings) -> Self {
        let mut black_box = Self::absent(settings);
        match Recorder::new(black_box.settings.rings()) {
            Ok(journal) => match trace::install(journal.clone()) {
                Ok(()) => black_box.watch(journal),
                Err(_) => black_box.fail(Broken::JournalTaken),
            },
            Err(_) => black_box.fail(Broken::MemoryTooSmall),
        }
        black_box
    }

    /// Следит за уже заведённым журналом и не делает его общим: проверки не мешают друг другу.
    #[cfg(any(test, feature = "test-support"))]
    pub fn on(journal: Recorder, settings: Settings) -> Self {
        let mut black_box = Self::absent(settings);
        black_box.watch(journal);
        black_box
    }

    fn watch(&mut self, journal: Recorder) {
        let ports = Ports {
            storages: Arc::new(Folders),
            signals: signals::table(),
        };
        let started = FlightRecorder::start(journal.clone(), self.settings.clone(), ports)
            .and_then(|(flight, corrections)| {
                let flight = Arc::new(flight);
                let desk = Desk::open(flight.clone())?;
                Ok((flight, desk, corrections))
            });
        match started {
            Ok((flight, desk, corrections)) => {
                self.corrections = corrections;
                let settings = flight.settings().captures.clone();
                self.live = Some(Live {
                    captures: Captures::over(&flight, journal.clone(), settings),
                    flight,
                    journal,
                    desk,
                    told: HashMap::new(),
                    is_saving: false,
                });
            }
            Err(error) => self.fail(Broken::System(error.to_string())),
        }
    }

    fn fail(&mut self, reason: Broken) {
        eprintln!("black box: не завёлся: {reason:?}");
        self.broken = Some(reason);
    }

    /// Почему ничего не запоминается, хотя должно бы.
    pub fn broken(&self) -> Option<&Broken> {
        self.broken.as_ref()
    }

    /// Числа настроек, которые рекордеру пришлось прижать к пределу.
    pub fn corrections(&self) -> &[Correction] {
        &self.corrections
    }

    /// Изменения, которые вступят только после перезапуска.
    pub fn waits_for_restart(&self) -> bool {
        self.live.is_some() && self.settings.rings() != self.rings
    }

    /// Новые настройки на ходу. Те же самые не трогают рекордер.
    pub fn apply(&mut self, settings: Settings) {
        if settings == self.settings {
            return;
        }
        if let Some(live) = &self.live {
            self.corrections = live.flight.apply(settings.clone()).corrections;
            live.captures.apply(&live.flight.settings().captures);
        }
        self.settings = settings;
    }

    /// Видеокарта и драйвер для отчётов.
    pub fn describe_card(&mut self, card: String) {
        self.facts.card = Some(card);
    }

    pub fn status(&self) -> Option<Status> {
        self.live.as_ref().map(|live| live.flight.status())
    }

    /// Глубокий захват. У чёрного ящика, который не завёлся, он ничего не снимает.
    pub fn captures(&self) -> Captures {
        let live = self.live.as_ref();
        live.map(|live| live.captures.clone()).unwrap_or_default()
    }

    /// Происшествия, новые сверху. Неразобранные заказывает фоновому потоку; до ответа о них известен только
    /// вид.
    pub fn incidents(&mut self, status: &Status) -> Vec<Incident> {
        let Some(live) = &mut self.live else {
            return Vec::new();
        };
        live.told
            .retain(|id, _| status.fragments.iter().any(|fragment| fragment.id == *id));
        let unread: Vec<_> = status
            .fragments
            .iter()
            .filter(|fragment| state_of(fragment) == IncidentState::Ready)
            .filter(|fragment| !live.told.contains_key(&fragment.id))
            .map(|fragment| (fragment.id, fragment.fired))
            .collect();
        if !unread.is_empty() {
            live.told.extend(unread.iter().map(|(id, _)| (*id, None)));
            live.desk.ask(Job::Read(unread));
        }
        let now = live.journal.now();
        let mut fragments: Vec<&FragmentInfo> = status.fragments.iter().collect();
        fragments.sort_by_key(|fragment| std::cmp::Reverse((fragment.fired.at, fragment.id)));
        fragments
            .into_iter()
            .map(|fragment| {
                let told = live.told.get(&fragment.id).copied().flatten();
                let told = told.unwrap_or_else(|| Told::only(fragment.fired.kind));
                Incident {
                    id: fragment.id,
                    ago: now.since(fragment.fired.at).unwrap_or_default(),
                    repeats: fragment.repeats,
                    state: state_of(fragment),
                    happening: told.happening,
                    cause: told.cause,
                    has_gaps: told.has_gaps,
                }
            })
            .collect()
    }

    /// Закрепляет прошедшие `length` по просьбе человека. Без рекордера — [`PinRefused::RecordingIsOff`].
    pub fn keep_last(&mut self, length: Duration) -> Result<(), PinRefused> {
        let Some(live) = &self.live else {
            return Err(PinRefused::RecordingIsOff);
        };
        let window = Window {
            before: length,
            after: Duration::ZERO,
        };
        live.flight.pin(window).map(|_| ())
    }

    pub fn forget(&mut self, id: FragmentId) {
        if let Some(live) = &self.live {
            live.flight.release(id);
        }
    }

    /// Пишет отчёт о происшествии в новую папку `target`; `story` — рассказ о нём для человека. Ответ приходит из
    /// [`poll`](Self::poll).
    pub fn save_report(&mut self, id: FragmentId, target: PathBuf, story: String) {
        let report = Report {
            facts: self.facts.clone(),
            story,
        };
        if let Some(live) = &mut self.live {
            live.is_saving = live.desk.ask(Job::Save { id, target, report });
        }
    }

    pub fn is_saving(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.is_saving)
    }

    /// Забирает готовое у фонового потока; отдаёт итог записи отчёта, если он пришёл.
    pub fn poll(&mut self) -> Option<ReportNews> {
        let live = self.live.as_mut()?;
        let mut news = None;
        while let Ok(answer) = live.desk.answers.try_recv() {
            match answer {
                Answer::Read(read) => live.told.extend(read),
                Answer::Saved(saved) => {
                    live.is_saving = false;
                    news = Some(saved);
                }
            }
        }
        news
    }

    /// Экспорт идёт в своём процессе со своим журналом: в общий список его провал заносит редактор.
    pub fn note_failed_export(&self) {
        trace::event(&media_engine::journal::EXPORT_FAILED)
            .about(JobId::fresh())
            .send();
    }

    /// Дописывает начатое и останавливает рекордер. Ждёт диск не дольше `pace.close_within`.
    pub fn stop(&mut self) {
        let Some(mut live) = self.live.take() else {
            return;
        };
        let patience = self.settings.pace.close_within;
        live.captures.close();
        live.desk.close(patience);
        let settled = match Arc::try_unwrap(live.flight) {
            Ok(flight) => flight.stop(),
            // Фоновый поток не отпустил рекордер: дописываем то, что можем.
            Err(flight) => flight.flush(patience),
        };
        if settled != Settled::Everything {
            eprintln!("black box: журнал на диске мог остаться недописанным: {settled:?}");
        }
    }
}

impl Drop for BlackBox {
    fn drop(&mut self) {
        self.stop();
    }
}

fn state_of(fragment: &FragmentInfo) -> IncidentState {
    match (fragment.state, fragment.in_memory) {
        (FragmentState::Collecting, _) => IncidentState::StillRecording,
        (FragmentState::Ready, Some(_)) => IncidentState::Ready,
        (FragmentState::Ready, None) => IncidentState::OnDiskOnly,
    }
}
