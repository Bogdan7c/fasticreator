//! Поток микрофона: забирает звук у карты и отдаёт в запас. Ни системы, ни диска здесь не ждут: в систему ходит отдельный поток ([`serve_device`]), поэтому, как бы она ни зависла, сказанное
//! дописывается, а запись кончается в срок.
//!
//! Сказанное начинается с первого отсчёта, который принял вызов карты ([`Gauge::heard`]), а не с ответа системы «открыто»: иные драйверы слушают уже во время открытия.
use super::{
    PEAKS_PER_SECOND, Shared, cancelled,
    feed::{Feed, Gap, Gauge, Heard},
    stock::Stock,
};
use crate::error::{EngineError, Result};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::Ordering,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

/// Как часто забирать звук у карты.
const DRAIN_INTERVAL: Duration = Duration::from_millis(10);

/// Последний кусок сказанного лежит ещё у самой карты, и отдаёт она его, пока закрывается. Столько его ждут; система не отпускает дольше — дописывают то, что есть. Не настройка: здоровая карта
/// закрывается за время своего куска, а зависшая не отдаст ничего. Вместе с [`DRAIN_INTERVAL`] это меньше 100 мс, которые голосу отпускает черта отзыва (`docs/core/contracts.md`).
const LAST_WORD_WITHIN: Duration = Duration::from_millis(80);

/// Готовит приёмник звука, когда у источника уже известна частота.
pub(super) struct FeedMaker {
    shared: Arc<Shared>,
    pub gauge: Arc<Gauge>,
    pub heard: Sender<Heard>,
}

impl FeedMaker {
    /// Сейчас попросят систему открыть устройство: что-то могло измениться, пока о нём узнавали.
    pub(super) fn may_open(&self) -> Result<()> {
        self.shared.may_open()
    }

    /// Открыть устройство — это иногда и секунды ожидания. Прежде чем оно начнёт слушать, спрашивают ещё раз, и это последний шаг: дальше устройство открыто.
    pub(super) fn may_listen(&self) -> Result<()> {
        listens(&self.shared)
    }

    pub(super) fn feed(&self, sample_rate: u32, channels: u16) -> Feed {
        let (feed, heard) = Feed::new(self.gauge.clone(), sample_rate, channels);
        // Поток микрофона живёт дольше этого и никуда не денется.
        let _ = self.heard.send(heard);
        feed
    }
}

fn listens(shared: &Shared) -> Result<()> {
    if shared.device.is_open() {
        // Оно уже слышит, и согласие на это не просрочено. Остановить его могли и сейчас.
        return if shared.must_close() {
            Err(cancelled())
        } else {
            Ok(())
        };
    }
    shared.may_open()?;
    if shared.device.lets_in() {
        Ok(())
    } else {
        Err(EngineError::MicrophoneSilent)
    }
}

/// Открытый микрофон глазами потока записи.
pub(super) struct Opened {
    pub sample_rate: u32,
    pub stock: Arc<Stock>,
}

/// Что говорит поток устройства.
enum Told {
    /// Система пустила слушать.
    Open,
    /// Устройства нет: система отказала, или слушать стало нельзя.
    Refused(EngineError),
    /// Закрыто, и звука от него больше не будет.
    Gone,
}

/// Ходит в систему: открывает устройство, держит его и закрывает. Каждый из этих шагов вправе не кончиться никогда, и ждать здесь, кроме самого этого потока, некому.
fn serve_device<Source>(
    maker: FeedMaker,
    open: impl FnOnce(FeedMaker) -> Result<(Source, u32)>,
    tell: &Sender<Told>,
    close: &Receiver<()>,
) {
    let shared = Arc::clone(&maker.shared);
    // Дошло сюда не сразу: файл заводил диск. Отменили, запретили или согласие за это время устарело — устройства не открывают вовсе.
    let opened = shared.may_open().and_then(|()| open(maker));
    let opened = opened.and_then(|(source, _)| listens(&shared).map(|()| source));
    match opened {
        Ok(source) => {
            let _ = tell.send(Told::Open);
            // Закрывают и тогда, когда просить об этом уже некому.
            let _ = close.recv();
            drop(source);
            let _ = tell.send(Told::Gone);
        }
        Err(error) => {
            let _ = tell.send(Told::Refused(error));
        }
    }
}

/// Устройство глазами потока микрофона.
struct AtDevice {
    told: Receiver<Told>,
    /// Не станет этого — устройство закроют.
    close: Option<Sender<()>>,
    /// Закрыто: система сказала об этом сама, или потока, который её спрашивал, больше нет.
    is_gone: bool,
}

impl AtDevice {
    /// Ждёт новости об устройстве. `None` — за это время ничего не сказали.
    fn news(&mut self, within: Duration) -> Option<Told> {
        let told = match self.told.recv_timeout(within) {
            Ok(told) => told,
            Err(RecvTimeoutError::Timeout) => return None,
            // Поток упал, и устройство ушло вместе с ним.
            Err(RecvTimeoutError::Disconnected) => Told::Refused(broke()),
        };
        self.is_gone = matches!(told, Told::Gone | Told::Refused(_));
        Some(told)
    }

    fn is_asked_to_close(&mut self) {
        self.close = None;
    }
}

fn broke() -> EngineError {
    EngineError::Microphone("запись оборвалась".into())
}

/// Ведёт микрофон от просьбы открыть до закрытого устройства. `ready` получает ответ с первым звуком или с первым словом системы.
pub(super) fn listen<Source>(
    shared: &Arc<Shared>,
    (stock_for, device_answers_within): (Duration, Duration),
    open: impl FnOnce(FeedMaker) -> Result<(Source, u32)> + Send + 'static,
    ready: &Sender<Result<Opened>>,
) {
    let (sender, receiver) = mpsc::channel();
    let maker = FeedMaker {
        shared: Arc::clone(shared),
        gauge: Arc::clone(&shared.gauge),
        heard: sender,
    };
    let ((tell, told), (close, closes)) = (mpsc::channel(), mpsc::channel());
    // Сперва индикатор, потом вопрос: кто просит остановить, делает наоборот, и хотя бы один из двоих другого увидит.
    let light = Light::on(shared);
    let spawned = std::thread::Builder::new()
        .name("fasticreator-microphone-device".into())
        .spawn(move || serve_device(maker, open, &tell, &closes));
    let mut device = AtDevice {
        told,
        close: Some(close),
        is_gone: false,
    };
    let begun = match spawned {
        Ok(_) => begins(shared, &mut device, device_answers_within),
        Err(error) => {
            device.is_gone = true;
            Err(EngineError::Microphone(error.to_string()))
        }
    };
    // Приёмник отдают раньше, чем просят открыть: есть звук или «открыто» — есть и он.
    let heard = begun.and_then(|()| {
        let heard = receiver.try_recv().ok().zip(shared.gauge.sample_rate());
        heard.ok_or_else(|| EngineError::Microphone("источник не дал звука".into()))
    });
    match heard {
        Ok(heard) => records(shared, heard, stock_for, &mut device, ready),
        Err(error) => {
            shared.gauge.closes();
            if device.is_gone {
                drop(light);
                let _ = ready.send(Err(error));
                return;
            }
            shared.device.is_heard_out();
            // Записи уже нет, а чем занято устройство, узнают ещё не скоро.
            let _ = ready.send(Err(error));
        }
    }
    device.is_asked_to_close();
    let until = Instant::now().checked_add(device_answers_within);
    while !device.is_gone {
        let left = until.map_or(Duration::MAX, |at| {
            at.saturating_duration_since(Instant::now())
        });
        if device.news(left).is_none() {
            break;
        }
    }
    if !device.is_gone {
        shared.device.is_stuck();
        (shared.wake)();
        // Дальше ждать можно сколько угодно: от этого потока больше никто ничего не ждёт, а знак погаснет вместе с устройством.
        while !device.is_gone {
            device.news(Duration::MAX);
        }
    }
    // Микрофон закрыт на самом деле, а не «велели закрыть». И всё услышанное уже посчитано: погас знак — о том, сказано ли что-нибудь, больше не передумают.
    drop(light);
}

/// Ждёт первого звука или слова системы. Ошибка — записи не будет: отказали, остановили или не дождались, и за это время не прозвучало ничего.
fn begins(shared: &Shared, device: &mut AtDevice, within: Duration) -> Result<()> {
    let asked = Instant::now();
    // Разрешение программы стареет раньше: позже этого мига устройство всё равно не включат.
    let opens_by = shared.cutoff.opens_by.into_iter();
    let latest = asked.checked_add(within).into_iter().chain(opens_by).min();
    // Пустили в последний миг, а на просьбе слушать система повисла: ждут ещё раз столько же.
    let is_past = |extra: Duration| {
        let latest = latest.and_then(|latest| latest.checked_add(extra));
        latest.is_some_and(|latest| Instant::now() >= latest)
    };
    loop {
        let told = device.news(DRAIN_INTERVAL);
        if shared.gauge.heard() > 0 {
            // Ответила система или нет, устройство уже слышит. Дальше всё идёт так же, как посреди записи.
            shared.device.lets_in();
            notes(shared, told);
            return Ok(());
        }
        let why = match told {
            Some(Told::Open) => return Ok(()),
            Some(Told::Refused(error)) => error,
            Some(Told::Gone) => broke(),
            None if shared.must_close() => cancelled(),
            None if is_past(Duration::ZERO) && shared.device.is_given_up() => {
                let why = shared.may_open().err();
                why.unwrap_or(EngineError::MicrophoneSilent)
            }
            None if is_past(within) => {
                shared.device.is_stuck();
                EngineError::MicrophoneSilent
            }
            None => continue,
        };
        // Последнее слово: прозвучать первый отсчёт мог и в этот самый миг.
        if shared.gauge.closes() == 0 {
            return Err(why);
        }
        notes(shared, Some(Told::Refused(why)));
        return Ok(());
    }
}

/// Запоминает, почему запись кончается раньше просьбы. О том, кого и просили закончить, говорить нечего.
fn notes(shared: &Shared, told: Option<Told>) {
    if let Some(Told::Refused(error)) = told
        && !shared.must_close()
    {
        shared.gauge.note_failure(error);
    }
}

/// Забирает звук, пока слушают, и отдаёт запасу всё до последнего принятого отсчёта. Закрытого устройства не ждёт.
fn records(
    shared: &Shared,
    (heard, sample_rate): (Heard, u32),
    stock_for: Duration,
    device: &mut AtDevice,
    ready: &Sender<Result<Opened>>,
) {
    let gauge = &shared.gauge;
    let limit = stock_for.as_secs_f64() * f64::from(sample_rate);
    let stock = Arc::new(Stock::new(limit as usize));
    let closing = Closing(&stock, gauge);
    let _ = shared.stock.set(stock.clone());
    // Поток записи ждёт этого ответа и без него не уходит.
    let _ = ready.send(Ok(Opened {
        sample_rate,
        stock: stock.clone(),
    }));
    let mut intake = Intake {
        heard,
        taken: 0,
        passed: 0,
        gap: None,
        bars: Bars::new(sample_rate),
    };
    while gauge.failure().is_none() && !shared.must_close() && !device.is_gone {
        let told = device.news(DRAIN_INTERVAL);
        notes(shared, told);
        intake.take(&stock, shared);
    }
    if shared.cutoff.is_due() {
        // Оборвали со стороны — то же, что отменили: сказанного это не трогает, а голос, записанный на одном отсчёте, на диске не остаётся, даже если окну ещё долго не до него.
        shared.is_cancelled.store(true, Ordering::SeqCst);
    }
    device.is_asked_to_close();
    let until = Instant::now() + LAST_WORD_WITHIN;
    while !device.is_gone && Instant::now() < until {
        device.news(DRAIN_INTERVAL);
        intake.take(&stock, shared);
    }
    let said = gauge.closes();
    // Принятое вызов карты кладёт сейчас же, но из своего потока. Закрытому класть уже нечего.
    let until = Instant::now() + LAST_WORD_WITHIN;
    while !device.is_gone && intake.passed < said && Instant::now() < until {
        std::thread::yield_now();
        intake.take(&stock, shared);
    }
    intake.take(&stock, shared);
    // Чего карта не довезла в самом конце, о том сказать уже нечем: это видно по счёту.
    intake.lose(gauge.heard().saturating_sub(intake.passed), &stock, shared);
    shared.device.is_heard_out();
    drop(closing);
}

/// Горит, пока устройство не отпустили. Гаснет и тогда, когда поток упал: просить систему больше некому, и устройство уходит следом.
struct Light<'a>(&'a Shared);

impl<'a> Light<'a> {
    fn on(shared: &'a Shared) -> Self {
        shared.device.is_asked();
        Self(shared)
    }
}

impl Drop for Light<'_> {
    fn drop(&mut self) {
        self.0.device.is_shut();
        (self.0.wake)();
    }
}

/// Говорит запасу, что звука больше не будет, чем бы поток ни кончился: иначе файл ждал бы его вечно.
struct Closing<'a>(&'a Stock, &'a Gauge);

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        self.0.close(self.1.failure());
    }
}

struct Intake {
    heard: Heard,
    /// Сколько отсчётов уже забрали.
    taken: u64,
    /// То же вместе с тишиной на месте пропавших: сколько записи уже отдано запасу.
    passed: u64,
    /// Следующая дыра, до которой ещё не дошли.
    gap: Option<Gap>,
    bars: Bars,
}

impl Intake {
    fn take(&mut self, stock: &Stock, shared: &Shared) {
        // Сперва спрашивают, сколько звука, и только потом о дырах: о дыре карта говорит раньше, чем кладёт звук за ней.
        let mut ready = self.heard.sound.slots();
        loop {
            self.gap = self.gap.or_else(|| self.heard.gaps.pop().ok());
            let until_gap = self.gap.map(|gap| gap.at - self.taken);
            if let Some(gap) = self.gap.filter(|_| until_gap == Some(0)) {
                self.gap = None;
                self.lose(gap.length, stock, shared);
                continue;
            }
            let length = until_gap.map_or(ready, |left| ready.min(left as usize));
            let Ok(chunk) = self.heard.sound.read_chunk(length) else {
                return;
            };
            if length == 0 {
                return;
            }
            let (first, second) = chunk.as_slices();
            for samples in [first, second] {
                let kept = stock.put(samples);
                self.bars.add(&samples[..kept]);
                self.bars.add_silence((samples.len() - kept) as u64);
            }
            chunk.commit_all();
            self.taken += length as u64;
            self.passed += length as u64;
            ready -= length;
            self.show(shared);
        }
    }

    fn lose(&mut self, samples: u64, stock: &Stock, shared: &Shared) {
        self.passed += samples;
        stock.put_silence(samples);
        self.bars.add_silence(samples);
        self.show(shared);
    }

    fn show(&mut self, shared: &Shared) {
        if !self.bars.ready.is_empty() {
            shared.lock().peaks.append(&mut self.bars.ready);
        }
    }
}

/// Волна записи: самое громкое место каждого столбика. На месте пропавшего — тишина, как и в файле.
struct Bars {
    samples_in_bar: u32,
    peak: f32,
    filled: u32,
    ready: Vec<f32>,
}

impl Bars {
    fn new(sample_rate: u32) -> Self {
        Self {
            samples_in_bar: (sample_rate / PEAKS_PER_SECOND).max(1),
            peak: 0.0,
            filled: 0,
            ready: Vec::new(),
        }
    }

    fn add(&mut self, samples: &[f32]) {
        for sample in samples {
            self.peak = self.peak.max(sample.abs());
            self.fill(1);
        }
    }

    fn add_silence(&mut self, mut samples: u64) {
        while samples > 0 {
            let left = u64::from(self.samples_in_bar - self.filled);
            let step = samples.min(left);
            self.fill(step as u32);
            samples -= step;
        }
    }

    fn fill(&mut self, samples: u32) {
        self.filled += samples;
        if self.filled == self.samples_in_bar {
            self.ready.push(self.peak.min(1.0));
            (self.peak, self.filled) = (0.0, 0);
        }
    }
}

/// Запас, как только он появился: по нему видно, сколько не поместилось.
pub(super) type KnownStock = OnceLock<Arc<Stock>>;
