//! Поток микрофона: включает его, забирает звук у карты и отдаёт в запас. Диска здесь нет, поэтому закрыть микрофон можно в любой миг, как бы ни завис файл.
use super::{
    PEAKS_PER_SECOND, Shared,
    feed::{Feed, Gap, Gauge, Heard},
    stock::Stock,
};
use crate::error::{EngineError, Result};
use std::{
    sync::{Arc, OnceLock, atomic::Ordering, mpsc},
    time::Duration,
};

/// Как часто забирать звук у карты.
const DRAIN_INTERVAL: Duration = Duration::from_millis(10);

/// Готовит приёмник звука, когда у источника уже известна частота.
pub(super) struct FeedMaker {
    shared: Arc<Shared>,
    pub gauge: Arc<Gauge>,
    pub heard: mpsc::Sender<Heard>,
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
        // Получатель ждёт в этом же потоке и до нас никуда не денется.
        let _ = self.heard.send(heard);
        feed
    }
}

fn listens(shared: &Shared) -> Result<()> {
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

/// Держит микрофон открытым, пока не велят закончить. `ready` получает ответ, как только он открылся или отказал.
pub(super) fn listen<Source>(
    shared: &Arc<Shared>,
    gauge: &Arc<Gauge>,
    stock_for: Duration,
    open: impl FnOnce(FeedMaker) -> Result<(Source, u32)>,
    ready: &mpsc::Sender<Result<Opened>>,
) {
    let (sender, receiver) = mpsc::channel();
    let maker = FeedMaker {
        shared: Arc::clone(shared),
        gauge: gauge.clone(),
        heard: sender,
    };
    // Сперва индикатор, потом вопрос: кто просит остановить, делает наоборот, и хотя бы один из двоих другого увидит.
    let light = Light::on(shared);
    // Дошло сюда не сразу: файл заводил диск. Отменили, запретили или согласие за это время устарело — устройства не открывают вовсе.
    let opened = shared.may_open().and_then(|()| open(maker));
    let opened = opened.and_then(|source| listens(shared).map(|()| source));
    let opened = opened.and_then(|(source, sample_rate)| {
        let heard = receiver.try_recv();
        let heard = heard.map_err(|_| EngineError::Microphone("источник не дал звука".into()))?;
        Ok((source, sample_rate, heard))
    });
    let (source, sample_rate, heard) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            drop(light);
            let _ = ready.send(Err(error));
            return;
        }
    };
    let limit = stock_for.as_secs_f64() * f64::from(sample_rate);
    let stock = Arc::new(Stock::new(limit as usize));
    let closing = Closing(&stock, gauge);
    let told = ready.send(Ok(Opened {
        sample_rate,
        stock: stock.clone(),
    }));
    if told.is_err() {
        // Поток записи не дождался и ушёл: слушать не для кого, и сказанным это не считают. Знак гаснет после устройства.
        drop(source);
        drop(light);
        return;
    }
    let _ = shared.sample_rate.set(sample_rate);
    let _ = shared.stock.set(stock.clone());
    let mut intake = Intake {
        heard,
        taken: 0,
        gap: None,
        bars: Bars::new(sample_rate),
    };
    while gauge.failure().is_none() && !shared.must_close() {
        std::thread::sleep(DRAIN_INTERVAL);
        intake.take(&stock, shared);
    }
    if shared.cutoff.is_due() {
        // Оборвали со стороны — то же, что отменили: сказанного это не трогает, а голос, записанный на одном отсчёте, на диске не остаётся, даже если окну ещё долго не до него.
        shared.is_cancelled.store(true, Ordering::SeqCst);
    }
    // Закрывается устройство, когда может, а сказанное до этого мига уже у карты: забирают его, не дожидаясь.
    intake.take(&stock, shared);
    shared.device.is_heard_out();
    gauge.is_closing();
    drop(source);
    intake.take(&stock, shared);
    intake.lose(gauge.tail(), &stock, shared);
    // Микрофон закрыт на самом деле, а не «велели закрыть». И всё услышанное уже посчитано: погас знак — о том, сказано ли что-нибудь, больше не передумают.
    drop(light);
    drop(closing);
}

/// Горит, пока микрофон открыт. Гаснет и тогда, когда поток упал: источник ушёл раньше.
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
            ready -= length;
            self.show(shared);
        }
    }

    fn lose(&mut self, samples: u64, stock: &Stock, shared: &Shared) {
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
