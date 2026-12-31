//! Что было со звуком графа: счётчики для владельца и записи для журнала.
//!
//! Счётчики — атомики, а журнал пишет в своё кольцо потока: ни тот, ни другой звука не задерживают. Кто не
//! успевает читать журнал, теряет старые записи, а не звук, и потери журнал считает сам.
use sound::Block;
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};
use trace::{FrameTrace, Label, Level, SubmissionId, Subsystem, Value};

static BLOCK: Label = Label::new(Subsystem::Sound, Level::Telemetry, "sound.graph.block")
    .with_values(&["first_frame", "waited", "ready"]);
static DEPARTED: Label =
    Label::new(Subsystem::Sound, Level::Telemetry, "sound.graph.departed").with_values(&["blocks"]);
static LATE: Label = Label::new(Subsystem::Sound, Level::Events, "sound.graph.late")
    .with_values(&["first_frame", "frames"]);
static COVERED: Label = Label::new(Subsystem::Sound, Level::Events, "sound.graph.covered")
    .with_values(&["first_frame", "frames"]);
static MISSED: Label = Label::new(Subsystem::Sound, Level::Events, "sound.graph.missed")
    .with_values(&["first_frame", "frames"]);
static CARD_FAILED: Label = Label::new(Subsystem::Sound, Level::Events, "sound.graph.card_failed");
static CARD_RETURNED: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.graph.card_returned");
static ROUGH: Label =
    Label::new(Subsystem::Sound, Level::Events, "sound.graph.rough").with_values(&["first_frame"]);
static EXACT: Label = Label::new(Subsystem::Sound, Level::Events, "sound.graph.exact")
    .with_values(&["first_frame", "after"]);
static CHASE_GIVEN_UP: Label = Label::new(
    Subsystem::Sound,
    Level::Events,
    "sound.graph.chase_given_up",
)
.with_values(&["first_frame"]);
static TOO_LOUD: Label = Label::new(Subsystem::Sound, Level::Events, "sound.graph.too_loud")
    .with_values(&["first_frame", "samples"]);

/// Заносит метки в общий список заранее: первая запись новой метки может подождать соседа, а звуку ждать нельзя.
pub(super) fn declare_labels() {
    trace::declare(&[
        &BLOCK,
        &DEPARTED,
        &LATE,
        &COVERED,
        &MISSED,
        &CARD_FAILED,
        &CARD_RETURNED,
        &ROUGH,
        &EXACT,
        &CHASE_GIVEN_UP,
        &TOO_LOUD,
    ]);
}

/// Счётчики графа с его подготовки. Растут, сколько бы раз звук ни пускали.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphReport {
    /// Сколько блоков отдала видеокарта.
    pub card_blocks: u64,
    /// Сколько блоков она не отдала к сроку. Срок бывает только у живого звука.
    pub late_blocks: u64,
    /// Сколько блоков посчитал процессорный эталон.
    pub reference_blocks: u64,
    /// Сколько блоков прозвучало по аварийной политике: ни видеокарта, ни эталон их не посчитали.
    pub missed_blocks: u64,
    /// Сколько блоков прозвучало без хвостов того, что играло до пуска: полный прогрев к сроку не успевал. Сами по себе они
    /// верны, а хвосты проступают, когда точный ход догонит.
    pub rough_blocks: u64,
    /// Сколько раз такой звук стал точным.
    pub exact_returns: u64,
    /// Сколько раз точный ход догнал короткий и сменил его. Остальные стали точными сами, со временем.
    pub handovers: u64,
    /// Сколько раз точный ход бросил погоню: видеокарта считает граф медленнее, чем он играет.
    pub chases_given_up: u64,
    /// Сколько снимков состояния сделано и сколько раз звук со снимка продолжили.
    pub snapshots_taken: u64,
    pub snapshots_recalled: u64,
    /// Видеокарта не дала памяти под снимок: дальше граф обходится без них.
    pub snapshots_refused: u64,
    /// Сколько уже отправленных блоков выбросили из-за прыжка или смены плана.
    pub stale_blocks: u64,
    /// Сколько отсчётов пришлось прижать к пределу громкости.
    pub clamped_samples: u64,
    /// Сколько раз видеокарта вернулась после перерыва.
    pub card_returns: u64,
    /// Сколько всего времени поток звука простоял в ожидании видеокарты.
    pub waited: Duration,
    /// Сколько всего времени поток звука отдал эталону живого звука.
    pub reference_time: Duration,
    /// Видеокарта пропала или узел на ней сломался, и граф её пока не зовёт.
    pub is_card_gone: bool,
}

#[derive(Debug, Default)]
pub(super) struct GraphMeter {
    card_blocks: AtomicU64,
    late_blocks: AtomicU64,
    reference_blocks: AtomicU64,
    missed_blocks: AtomicU64,
    rough_blocks: AtomicU64,
    exact_returns: AtomicU64,
    handovers: AtomicU64,
    chases_given_up: AtomicU64,
    snapshots_taken: AtomicU64,
    snapshots_recalled: AtomicU64,
    snapshots_refused: AtomicU64,
    stale_blocks: AtomicU64,
    clamped_samples: AtomicU64,
    card_returns: AtomicU64,
    waited_nanoseconds: AtomicU64,
    reference_nanoseconds: AtomicU64,
    is_card_gone: AtomicBool,
}

fn add(counter: &AtomicU64, count: u64) {
    counter.fetch_add(count, Ordering::Relaxed);
}

fn add_time(counter: &AtomicU64, time: Duration) {
    add(counter, u64::try_from(time.as_nanos()).unwrap_or(u64::MAX));
}

/// `trace` — внутри какого куска звука ждали этот блок и какая отправка его считала.
fn tell(label: &'static Label, block: &Block, trace: FrameTrace) {
    trace::event(label)
        .about(trace.work)
        .caused_by(trace.submission)
        .value(Value::audio_frames(block.first_frame))
        .value(Value::audio_frames(i64::from(block.frames)))
        .send();
}

/// Ушла общая отправка, и в ней едет столько блоков. `trace` — какой кусок звука тогда сводили.
pub(super) fn departed(submission: SubmissionId, trace: FrameTrace, blocks: usize) {
    trace::event(&DEPARTED)
        .about(submission)
        .about(trace.work)
        .value(Value::count(blocks as u64))
        .send();
}

impl GraphMeter {
    pub(super) fn report(&self) -> GraphReport {
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        GraphReport {
            card_blocks: read(&self.card_blocks),
            late_blocks: read(&self.late_blocks),
            reference_blocks: read(&self.reference_blocks),
            missed_blocks: read(&self.missed_blocks),
            rough_blocks: read(&self.rough_blocks),
            exact_returns: read(&self.exact_returns),
            handovers: read(&self.handovers),
            chases_given_up: read(&self.chases_given_up),
            snapshots_taken: read(&self.snapshots_taken),
            snapshots_recalled: read(&self.snapshots_recalled),
            snapshots_refused: read(&self.snapshots_refused),
            stale_blocks: read(&self.stale_blocks),
            clamped_samples: read(&self.clamped_samples),
            card_returns: read(&self.card_returns),
            waited: Duration::from_nanos(read(&self.waited_nanoseconds)),
            reference_time: Duration::from_nanos(read(&self.reference_nanoseconds)),
            is_card_gone: self.is_card_gone.load(Ordering::Relaxed),
        }
    }

    pub(super) fn waited(&self, waited: Duration) {
        add_time(&self.waited_nanoseconds, waited);
    }

    pub(super) fn reference_took(&self, time: Duration) {
        add_time(&self.reference_nanoseconds, time);
    }

    /// `ready` — сколько следующих блоков графа видеокарта к этому мигу уже досчитала. Спрашивают, только если это кому-то нужно.
    pub(super) fn card_answered(
        &self,
        block: &Block,
        trace: FrameTrace,
        waited: Duration,
        ready: impl FnOnce() -> Option<usize>,
    ) {
        add(&self.card_blocks, 1);
        if !trace::is_recorded(&BLOCK) {
            return;
        }
        let mut told = trace::event(&BLOCK);
        let told = told
            .about(trace.work)
            .caused_by(trace.submission)
            .value(Value::audio_frames(block.first_frame))
            .value(Value::duration(waited));
        let told = match ready() {
            Some(blocks) => told.value(Value::count(blocks as u64)),
            None => told,
        };
        told.send();
    }

    pub(super) fn card_was_late(&self, block: &Block, trace: FrameTrace) {
        add(&self.late_blocks, 1);
        tell(&LATE, block, trace);
    }

    pub(super) fn reference_answered(&self, block: &Block, trace: FrameTrace) {
        add(&self.reference_blocks, 1);
        tell(&COVERED, block, trace);
    }

    pub(super) fn nobody_answered(&self, block: &Block, trace: FrameTrace) {
        add(&self.missed_blocks, 1);
        tell(&MISSED, block, trace);
    }

    /// Блок прозвучал без старых хвостов. В журнал попадает только первый из них.
    pub(super) fn sounded_roughly(&self, block: &Block, is_first: bool) {
        add(&self.rough_blocks, 1);
        if is_first {
            let first_frame = Value::audio_frames(block.first_frame);
            trace::event(&ROUGH).value(first_frame).send();
        }
    }

    /// Звук снова точен. `after` — сколько отсчётов подряд он таким не был.
    pub(super) fn became_exact(&self, block: &Block, after: i64) {
        add(&self.exact_returns, 1);
        trace::event(&EXACT)
            .value(Value::audio_frames(block.first_frame))
            .value(Value::audio_frames(after))
            .send();
    }

    pub(super) fn handed_over(&self) {
        add(&self.handovers, 1);
    }

    pub(super) fn chase_given_up(&self, first_frame: i64) {
        add(&self.chases_given_up, 1);
        trace::event(&CHASE_GIVEN_UP)
            .value(Value::audio_frames(first_frame))
            .send();
    }

    pub(super) fn snapshot_taken(&self) {
        add(&self.snapshots_taken, 1);
    }

    pub(super) fn snapshot_recalled(&self) {
        add(&self.snapshots_recalled, 1);
    }

    pub(super) fn snapshot_refused(&self) {
        add(&self.snapshots_refused, 1);
    }

    pub(super) fn threw_away(&self, blocks: usize) {
        add(&self.stale_blocks, blocks as u64);
    }

    pub(super) fn clamped(&self, block: &Block, samples: usize) {
        add(&self.clamped_samples, samples as u64);
        trace::event(&TOO_LOUD)
            .value(Value::audio_frames(block.first_frame))
            .value(Value::count(samples as u64))
            .send();
    }

    pub(super) fn card_failed(&self) {
        self.is_card_gone.store(true, Ordering::Relaxed);
        trace::event(&CARD_FAILED).send();
    }

    pub(super) fn card_returned(&self) {
        add(&self.card_returns, 1);
        self.is_card_gone.store(false, Ordering::Relaxed);
        trace::event(&CARD_RETURNED).send();
    }
}
