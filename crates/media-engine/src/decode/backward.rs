//! Обратный ход видео.
//!
//! Файл читается только вперёд от ключевого кадра, поэтому кадры готовятся пачками: пока
//! показывается одна, понемногу читается предыдущая. Обе лежат в видеопамяти декодера.
use super::stream::{Footage, FrameStream, Presentation, TimedFrame};
use crate::{error::Result, time::MediaTime};
use std::{collections::VecDeque, path::Path};

/// Сколько видеопамяти отдаётся готовым кадрам одного клипа.
const FRAMES_BUDGET_BYTES: u64 = 512 * 1024 * 1024;
/// Меньше двух пачек по четыре кадра плавности не дают, больше двух секунд не нужно.
const KEPT_FRAMES: std::ops::RangeInclusive<usize> = 8..=120;
/// Показанные кадры, которые ещё помним: шаг вперёд на паузе не читает файл заново.
const SHOWN_FRAMES: usize = 2;
/// Запросы реже этого — перемотка рукой, а не показ: готовить кадры впрок незачем.
const LARGEST_STEP: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 4);

/// Кадры, идущие в файле подряд.
struct Batch {
    frames: VecDeque<TimedFrame>,
    /// С этого момента виден уже кадр после пачки. `None` — пачка доходит до конца файла.
    until: Option<MediaTime>,
}

impl Batch {
    /// Знает ли пачка, что видно в момент `at`.
    fn covers(&self, at: MediaTime) -> bool {
        self.frames.front().is_some_and(|first| first.at <= at)
            && self.until.is_none_or(|until| at < until)
    }

    /// Добавляет следующий кадр, вытесняя самый ранний, когда пачка полна.
    fn push(&mut self, frame: TimedFrame, limit: usize) {
        if self.frames.len() >= limit {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }
}

pub(crate) struct BackwardReader {
    stream: FrameStream,
    /// Предел одной пачки: вместе две занимают весь запас.
    batch_limit: usize,
    shown: Batch,
    /// Пачка перед `shown`, которая ещё читается; её `until` — начало `shown`.
    preparing: Option<Batch>,
    /// `preparing` дочитана до своего конца.
    prepared: bool,
    /// Первый кадр `shown` — первый кадр файла: раньше готовить нечего.
    at_file_start: bool,
    last_request: Option<MediaTime>,
}

impl BackwardReader {
    pub(super) fn open(path: &Path, footage: Footage, spare: usize) -> Result<Self> {
        let mut kept = 0;
        let stream = FrameStream::open(path, footage, |frame_bytes| {
            let affordable = FRAMES_BUDGET_BYTES / frame_bytes.max(1);
            kept = usize::try_from(affordable)
                .unwrap_or(usize::MAX)
                .clamp(*KEPT_FRAMES.start(), *KEPT_FRAMES.end());
            kept + SHOWN_FRAMES + spare
        })?;
        Ok(Self {
            stream,
            batch_limit: kept / 2,
            shown: Batch {
                frames: VecDeque::new(),
                until: None,
            },
            preparing: None,
            prepared: false,
            at_file_start: false,
            last_request: None,
        })
    }

    pub(super) fn presentation(&self) -> Presentation {
        self.stream.presentation()
    }

    pub(super) fn decoded_frames(&self) -> u64 {
        self.stream.decoded_frames()
    }

    /// Читает до кадра, видимого в момент `at`, и готовит следующие за ним.
    pub(super) fn read_to(&mut self, at: MediaTime) -> Result<()> {
        if !self.knows(at) {
            self.take_prepared(at)?;
        }
        if !self.knows(at) {
            self.load(at)?;
        }
        let step = self
            .last_request
            .replace(at)
            .map(|last| last.saturating_sub(at))
            .filter(|step| (MediaTime::from_ticks(1)..=LARGEST_STEP).contains(step));
        if let Some(step) = step {
            self.forget_shown(at);
            self.prepare_some(at, step)?;
        }
        Ok(())
    }

    /// Уже прочитанный кадр момента `at` и начало следующего за ним.
    pub(super) fn visible_at(&self, at: MediaTime) -> Option<(&TimedFrame, Option<MediaTime>)> {
        let frames = &self.shown.frames;
        // До первого кадра файла виден он же.
        let index = frames.iter().rposition(|timed| timed.at <= at).unwrap_or(0);
        let next = frames.get(index + 1).map(|timed| timed.at);
        let visible = frames.get(index)?;
        Some((visible, next.or(self.shown.until)))
    }

    fn knows(&self, at: MediaTime) -> bool {
        // До первого кадра файла виден он же.
        let before_file =
            self.at_file_start && self.shown.frames.front().is_some_and(|first| at < first.at);
        before_file || self.shown.covers(at)
    }

    /// Переходит к подготовленной пачке, если нужный момент в ней.
    fn take_prepared(&mut self, at: MediaTime) -> Result<()> {
        let expected = self
            .preparing
            .as_ref()
            .is_some_and(|batch| batch.until.is_some_and(|until| at < until))
            && self
                .last_request
                .is_some_and(|last| last.saturating_sub(at) <= LARGEST_STEP);
        if !expected {
            return Ok(());
        }
        while !self.prepared {
            self.prepare_frame()?;
        }
        if let Some(batch) = self.preparing.take_if(|batch| batch.covers(at)) {
            self.shown = batch;
            self.prepared = false;
        }
        Ok(())
    }

    /// Читает пачку, которая заканчивается кадром момента `at`.
    fn load(&mut self, at: MediaTime) -> Result<()> {
        // Поверхности возвращаются декодеру до чтения, иначе ему не хватило бы пула.
        self.preparing = None;
        self.prepared = false;
        self.shown.frames.clear();
        self.shown.until = None;
        let mut next = self.stream.seek_before(at)?;
        // Файл, который начинается позже нуля, до первого кадра показывает его же.
        self.at_file_start = next.as_ref().is_some_and(|first| first.at > at);
        while let Some(frame) = next {
            if frame.at > at && !self.shown.frames.is_empty() {
                self.shown.until = Some(frame.at);
                break;
            }
            self.shown.push(frame, self.batch_limit);
            next = self.stream.next_frame()?;
        }
        Ok(())
    }

    /// Отпускает кадры позже показанного: их место нужно следующей пачке.
    fn forget_shown(&mut self, at: MediaTime) {
        let frames = &mut self.shown.frames;
        while frames.len() > SHOWN_FRAMES && frames[frames.len() - 1 - SHOWN_FRAMES].at > at {
            self.shown.until = frames.pop_back().map(|frame| frame.at);
        }
    }

    /// Читает столько кадров следующей пачки, чтобы она поспела к концу текущей.
    fn prepare_some(&mut self, at: MediaTime, step: MediaTime) -> Result<()> {
        if self.at_file_start || self.prepared {
            return Ok(());
        }
        let Some(first) = self.shown.frames.front().map(|frame| frame.at) else {
            return Ok(());
        };
        let requests_left = at.saturating_sub(first).ticks() / step.ticks() + 1;
        if self.preparing.is_none() {
            self.start_preparing(first)?;
        }
        let position = self
            .preparing
            .as_ref()
            .and_then(|batch| batch.frames.back())
            .map_or(first, |frame| frame.at);
        let frames_left = first.saturating_sub(position).ticks() / self.frame_interval().ticks();
        for _ in 0..=frames_left / requests_left {
            if self.prepared {
                break;
            }
            self.prepare_frame()?;
        }
        Ok(())
    }

    fn start_preparing(&mut self, until: MediaTime) -> Result<()> {
        let first = self
            .stream
            .seek_before(until.saturating_sub(MediaTime::from_ticks(1)))?;
        let mut batch = Batch {
            frames: VecDeque::new(),
            until: Some(until),
        };
        match first.filter(|frame| frame.at < until) {
            Some(frame) => batch.push(frame, self.batch_limit),
            None => {
                self.at_file_start = true;
                return Ok(());
            }
        }
        self.preparing = Some(batch);
        self.prepared = false;
        Ok(())
    }

    /// Один кадр следующей пачки. Доходя до уже показанных, пачка считается готовой.
    fn prepare_frame(&mut self) -> Result<()> {
        let Some(batch) = &mut self.preparing else {
            self.prepared = true;
            return Ok(());
        };
        match self.stream.next_frame()? {
            Some(frame) if batch.until.is_none_or(|until| frame.at < until) => {
                batch.push(frame, self.batch_limit);
            }
            _ => self.prepared = true,
        }
        Ok(())
    }

    /// Обычное расстояние между кадрами: по нему оценивается остаток работы.
    fn frame_interval(&self) -> MediaTime {
        let measured = |batch: &Batch| {
            let (first, last) = (batch.frames.front()?, batch.frames.back()?);
            let gaps = i64::try_from(batch.frames.len()).ok()? - 1;
            (gaps > 0).then(|| last.at.saturating_sub(first.at).ticks() / gaps)
        };
        let ticks = measured(&self.shown)
            .or_else(|| self.preparing.as_ref().and_then(measured))
            .unwrap_or(crate::time::TICKS_PER_SECOND / 30);
        MediaTime::from_ticks(ticks.max(1))
    }
}

#[cfg(test)]
#[path = "backward_tests.rs"]
mod tests;
