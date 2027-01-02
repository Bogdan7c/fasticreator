//! Чёрный ящик в программе — единственный владелец рекордера: заводит журнал [`trace`], следит за бедами,
//! отдаёт состояние и список происшествий, пишет отчёты и останавливается вместе с окном.
//!
//! Настройки приходят параметром: файлов настроек этот модуль не читает. Не завёлся — редактор работает
//! дальше, а причину показывает [`BlackBox::broken`].

pub mod captures;
pub mod checking;
mod desk;
mod errand;
mod evidence;
mod incident;
mod inputs;
mod journey;
mod papers;
mod report;
mod signals;
mod taken_from;
#[cfg(test)]
mod tests;
mod witness;
pub mod words;

pub use captures::{
    CaptureStatus, CaptureWish, Captures, FrameClient, Refusal as CaptureRefusal, Screen, Shows,
    Whose,
};
pub use desk::ReportRefusal;
pub use errand::Errand;
pub use incident::{Cause, Happening, Incident, IncidentState, Step};
pub use journey::{ARRIVALS, Journey, JourneyEnd, JourneyLink, Opened};
pub use papers::{CardFacts, SettingFact};
pub use recorder::{DiskState, FragmentId, Kin, Settings, Status};
pub use report::ReportDraft;
pub use taken_from::{NamedClip, TakenFrom};
pub use witness::{JournalQuestion, NoAnswer, ToldIncident, When, Witness, subject_of};

use desk::{Answer, Desk, Job};
use incident::Told;
use kernel::Host;
use media_engine::playback::Wake;
use papers::Papers;
use recorder::{
    Correction, FlightRecorder, Folders, FragmentInfo, FragmentState, PinRefused, Ports, Settled,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc::TryRecvError},
    time::Duration,
};
use trace::{JobId, Limits, Recorder, Window};

/// Почему отчёта не будет, если поток, который их пишет, упал.
const LOST_DESK: &str = "the recorder has stopped. Restart the editor to get it back";

/// Что вышло из просьб об отчёте.
#[derive(Debug)]
pub enum ReportNews {
    /// Состав готов: теперь выбирает человек.
    Prepared(Box<ReportDraft>),
    Saved(PathBuf),
    /// Отчёт не собрался или не записался. Во втором случае черновик вернулся: выбирать заново не придётся.
    Refused(ReportRefusal, Option<Box<ReportDraft>>),
}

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
    /// Что лежало перед программой в миг каждой беды.
    papers: Papers,
}

struct Live {
    flight: Arc<FlightRecorder>,
    journal: Recorder,
    desk: Desk,
    /// Разобранные происшествия. `None` — разбор заказан или невозможен.
    told: HashMap<FragmentId, Option<Told>>,
    /// Происшествие, которое человек раскрыл. Оно одно: страница читается сверху вниз.
    opened: Option<(FragmentId, Opened)>,
    /// Отчёт готовят или пишут.
    is_busy: bool,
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
            papers: Papers::default(),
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
                let desk = Desk::open(flight.clone(), self.papers.clone())?;
                Ok((flight, desk, corrections))
            });
        match started {
            Ok((flight, desk, corrections)) => {
                self.corrections = corrections;
                let settings = flight.settings().captures.clone();
                let captures = Captures::over(&flight, journal.clone(), settings);
                self.follow_troubles(&flight, &journal, &captures);
                self.live = Some(Live {
                    captures,
                    flight,
                    journal,
                    desk,
                    told: HashMap::new(),
                    opened: None,
                    is_busy: false,
                });
            }
            Err(error) => self.fail(Broken::System(error.to_string())),
        }
    }

    /// О каждом закреплённом происшествии узнают двое: бумаги берут проект его мига, а захват решает, снимать ли. Зовут их под замком
    /// рекордера, поэтому всё взятое уходит ему: отпустит он это уже без замка.
    fn follow_troubles(&self, flight: &FlightRecorder, journal: &Recorder, captures: &Captures) {
        let (papers, captures) = (self.papers.clone(), captures.downgrade());
        let journal = journal.clone();
        flight.tell_pinned(move |pinned, is_alive| {
            let ago = journal.now().since(pinned.fired.at).unwrap_or_default();
            let leftovers = papers.keep(pinned.fragment, ago, is_alive);
            let captures = captures.upgrade();
            captures.trouble(pinned);
            (leftovers, captures)
        });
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
    pub fn describe_card(&self, card: &gpu::Gpu) {
        self.papers.know_card(card.into());
    }

    /// Настройки, от которых зависит расчёт. Зовут при каждой их перемене: в отчёт попадут те, что были в миг беды.
    pub fn describe_settings(&self, settings: Vec<SettingFact>) {
        self.papers.know_settings(settings);
    }

    /// Чей проект брать в миг беды. Держать сессию чёрный ящик не станет.
    pub fn watch_project(&self, host: &Host) {
        self.papers.watch_project(host.weak());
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
        let is_kept = |id: FragmentId| status.fragments.iter().any(|fragment| fragment.id == id);
        live.told.retain(|id, _| is_kept(*id));
        live.opened.take_if(|(id, _)| !is_kept(*id));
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
                    is_unmarked: status.disk.unmarked.contains(&fragment.id),
                }
            })
            .collect()
    }

    /// Закрепляет прошедшие `length` по просьбе человека. Без рекордера — [`PinRefused::RecordingIsOff`].
    pub fn keep_last(&self, length: Duration) -> Result<FragmentId, PinRefused> {
        let live = self.live.as_ref().ok_or(PinRefused::RecordingIsOff)?;
        live.flight.pin(Window {
            before: length,
            after: Duration::ZERO,
        })
    }

    pub fn forget(&mut self, id: FragmentId) {
        if let Some(live) = &self.live {
            live.flight.release(id);
            self.papers.forget(id);
        }
    }

    /// Отпускает момент, сбережённый в прошлый запуск: имя — из [`DiskStatus::kept_before`](recorder::DiskStatus::kept_before).
    pub fn forget_kept_before(&self, name: &str) {
        if let Some(live) = &self.live {
            live.flight.forget_kept_before(name);
        }
    }

    /// Раскрывает происшествие: его путь разбирают в фоне, а готовое отдаёт [`opened`](Self::opened).
    pub fn open_incident(&mut self, id: FragmentId) {
        let Some(live) = &mut self.live else {
            return;
        };
        let status = live.flight.status();
        let known = status.fragments.iter().find(|fragment| fragment.id == id);
        let is_asked = known.is_some_and(|own| live.desk.ask(Job::Open(id, own.fired)));
        let now = if is_asked {
            Opened::Reading
        } else {
            Opened::Gone
        };
        live.opened = Some((id, now));
    }

    pub fn close_incident(&mut self) {
        if let Some(live) = &mut self.live {
            live.opened = None;
        }
    }

    pub fn opened(&self) -> Option<&(FragmentId, Opened)> {
        self.live.as_ref()?.opened.as_ref()
    }

    /// Стирает прошлые файлы журнала, кроме нынешнего и тех, где лежат сбережённые происшествия. `false` — на диск не пишут, и стирать
    /// некому.
    pub fn clear_disk(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.flight.clear_disk())
    }

    /// Идёт ли запись дороже обычной: подробности каждого кадра, кадры наготове или съёмка по просьбе. О ней человеку говорят и вне
    /// страницы.
    pub fn is_recording_deeply(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| self.settings.is_deep() || live.captures.is_taking())
    }

    /// Собирает черновик отчёта; `story` — рассказ о происшествии для человека. Готовый приходит из [`poll`](Self::poll).
    pub fn prepare_report(&mut self, id: FragmentId, story: String) {
        self.ask(Job::Prepare { id, story });
    }

    /// Пишет выбранное в новую папку `target`. Ответ приходит из [`poll`](Self::poll).
    pub fn save_report(&mut self, draft: Box<ReportDraft>, target: PathBuf) {
        self.ask(Job::Save { draft, target });
    }

    fn ask(&mut self, job: Job) {
        if let Some(live) = &mut self.live {
            // Поток мог и упасть. Просьба всё равно принята, и отказ на неё принесёт `poll`: сам поток о себе уже не скажет.
            live.is_busy = true;
            if !live.desk.ask(job) {
                live.desk.tells_it_is_gone();
            }
        }
    }

    /// Кого будить, когда происшествие разобрали, а отчёт собрали или записали: [`poll`](Self::poll) зовут только тогда.
    pub fn wakes(&self, wake: Wake) {
        if let Some(live) = &self.live {
            live.desk.wakes(wake);
        }
    }

    /// Готовят ли сейчас отчёт или пишут его.
    pub fn is_busy_with_report(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.is_busy)
    }

    /// Забирает готовое у фонового потока; отдаёт ответ об отчёте, если он пришёл.
    pub fn poll(&mut self) -> Option<ReportNews> {
        let live = self.live.as_mut()?;
        let mut news = None;
        loop {
            let answer = match live.desk.answers.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => return news,
                // Потока больше нет, и ответа не будет: того, кто ждёт отчёта, нельзя оставить ждать.
                Err(TryRecvError::Disconnected) => {
                    let is_awaited = std::mem::take(&mut live.is_busy);
                    let fell = || ReportRefusal::Failed(LOST_DESK.into());
                    return news.or_else(|| is_awaited.then(|| ReportNews::Refused(fell(), None)));
                }
            };
            let about_report = match answer {
                Answer::Read(read) => {
                    live.told.extend(read);
                    continue;
                }
                Answer::Opened(id, told) => {
                    // Пока разбирали, человек мог закрыть его или открыть другое.
                    if let Some((_, known)) = live.opened.as_mut().filter(|(own, _)| *own == id) {
                        *known = told;
                    }
                    continue;
                }
                Answer::Prepared(Ok(draft)) => ReportNews::Prepared(draft),
                Answer::Prepared(Err(refusal)) => ReportNews::Refused(refusal, None),
                Answer::Saved(Ok(path)) => ReportNews::Saved(path),
                Answer::Saved(Err((refusal, draft))) => ReportNews::Refused(refusal, Some(draft)),
            };
            live.is_busy = false;
            news = Some(about_report);
        }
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
