//! Работа рядом со звуком: чужие вычисления на видеокарте, расчёт физики, нейросеть, запись видео отдельной программой. Каждый сосед
//! живёт в своём потоке, пока сцена играет, и отвечает, сколько дел успел.
use crate::toil::{Toil, Toiler};
use document::model::project::Project;
use engine::{
    export::{ExportPhase, ExportQueue, ExportRequest, ExportRunner, HELPER_LEAVES_WITHIN},
    shelves::Shelves,
    sound_graphs::SoundChoices,
    test_support::{TempDir, film},
};
use media_engine::{
    Gpu, Neural,
    cleaning::clean_now,
    films::FilmStyle,
    time::MediaTime,
    timeline::{Timeline, VoiceCleaning, VoiceFile, VoiceShelf},
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

/// Кто работает рядом.
pub enum Neighbour {
    /// Вычисления на видеокарте в чужой полосе.
    Toil(Toil),
    /// Расчёт твёрдых тел: одна и та же куча падает снова и снова, каждый раз чуть упругее, поэтому готовое не годится.
    Physics(fn(usize) -> Project),
    /// Настоящая сеть чистки голоса: минута шумного файла за раз.
    Network(Box<Timeline>),
    /// Настоящий помощник пишет видео: отдельный процесс, каким его запускает и редактор. Внутри замера кодировать нельзя: кодер в
    /// процессе с открытыми декодерами вешает видеоблок.
    Export(Box<Order>),
}

/// Что и чем писать.
pub struct Order {
    pub project: Project,
    pub request: ExportRequest,
    pub runner: Box<dyn ExportRunner>,
    pub prepared: FilmStyle,
}

/// Что сосед успел. Начатое и брошенное дело тоже занимало видеокарту, поэтому счёт бывает дробным.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub who: &'static str,
    pub amount: f64,
}

impl Neighbour {
    /// Работает, пока не скажут хватит.
    pub fn work(self, gpu: &Gpu, enough: &AtomicBool) -> Result<Done, String> {
        match self {
            Self::Toil(toil) => {
                let times = Toiler::new(gpu).keep_busy(toil, enough);
                Ok(Done {
                    who: toil.told(),
                    amount: times as f64,
                })
            }
            Self::Physics(project) => fall_again(gpu, project, enough),
            Self::Network(voices) => clean_again(gpu, &voices, enough),
            Self::Export(order) => write_again(*order, enough),
        }
    }
}

fn fall_again(
    gpu: &Gpu,
    project: fn(usize) -> Project,
    enough: &AtomicBool,
) -> Result<Done, String> {
    let folder = TempDir::new("sound-proof-physics");
    let mut times = 0;
    while !enough.load(Ordering::Relaxed) {
        let shelves = Shelves::within(folder.path());
        film(gpu, project(times), shelves, SoundChoices::default())?;
        times += 1;
    }
    Ok(Done {
        who: "расчётов физики",
        amount: times as f64,
    })
}

fn clean_again(gpu: &Gpu, voices: &Timeline, enough: &AtomicBool) -> Result<Done, String> {
    let neural = Neural::start(gpu.clone(), || {}).map_err(|error| error.to_string())?;
    let mut amount = 0.0;
    while !enough.load(Ordering::Relaxed) {
        // Готовая минута лежала бы на диске, и второй раз сеть её не считала бы.
        let folder = TempDir::new("sound-proof-voices");
        let mut voices = voices.clone();
        for clip in &mut voices.audio_clips {
            clip.cleaning = clip.cleaning.take().map(|cleaning| VoiceCleaning {
                voice: VoiceFile {
                    shelf: VoiceShelf::new(folder.path().to_owned()),
                    ..cleaning.voice
                },
                ..cleaning
            });
        }
        let needs = voices.voices_to_clean(MediaTime::ZERO);
        let mut share = 0.0;
        match clean_now(&neural, &needs, enough, &mut |done| share = done) {
            Ok(()) => amount += 1.0,
            // Оборвали на полпути: сцена кончилась.
            Err(_) if enough.load(Ordering::Relaxed) => amount += f64::from(share),
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(Done {
        who: "минут голоса очистила сеть",
        amount,
    })
}

/// Как часто спрашивать помощника о делах.
const ASKING: Duration = Duration::from_millis(50);

fn write_again(order: Order, enough: &AtomicBool) -> Result<Done, String> {
    let Order {
        project,
        request,
        runner,
        prepared,
    } = order;
    let shelves = Shelves::of_system(engine::shelves::FootageLooks::usual());
    let mut queue = ExportQueue::new(runner, 1);
    let mut amount = 0.0;
    let mut outcome = Ok(());
    while !enough.load(Ordering::Relaxed) && outcome.is_ok() {
        if !queue.has_work() {
            let refused = queue.submit(request.clone(), &project, prepared, &shelves);
            outcome = refused.map(drop).map_err(|error| format!("{error:?}"));
        }
        queue.poll();
        let over = queue.jobs().iter().find(|job| match job.phase() {
            ExportPhase::Succeeded | ExportPhase::Failed(_) => true,
            ExportPhase::Queued
            | ExportPhase::Running { .. }
            | ExportPhase::Cancelling
            | ExportPhase::Cancelled => false,
        });
        if let Some((id, phase)) = over.map(|job| (job.id(), job.phase().clone())) {
            match phase {
                ExportPhase::Failed(failure) => outcome = Err(format!("{failure:?}")),
                _ => amount += 1.0,
            }
            // Законченную задачу очередь помнит, а следующую ставим новую.
            queue.forget(id);
        }
        thread::sleep(ASKING);
    }
    // Недописанный файл помощник тоже кодировал.
    let running = queue.jobs().iter().map(|job| match job.phase() {
        ExportPhase::Running { progress } => f64::from(*progress),
        _ => 0.0,
    });
    amount += running.sum::<f64>();
    // Помощник обязан уйти раньше нас: он держит видеоблок.
    queue.stop_all(HELPER_LEAVES_WITHIN);
    outcome.map(|()| Done {
        who: "файлов записал помощник",
        amount,
    })
}
