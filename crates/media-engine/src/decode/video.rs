//! Читатели картинки: отдают кадр, который виден в заданный момент исходника.
use super::{
    backward::BackwardReader,
    stream::{DecodePath, Footage, FrameStream, Presentation, TimedFrame},
};
use crate::{error::Result, time::MediaTime};
use ffmpeg_next::frame;
use std::{collections::VecDeque, path::Path};

/// На столько вперёд дешевле дочитать подряд, чем искать ключевой кадр заново.
const SEQUENTIAL_READ_LIMIT: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND * 2);
/// Сколько показанных кадров помнить. Пауза и шаг назад не ищут ключевой кадр заново;
/// больше держать нельзя: поверхностей у декодера ограниченное число.
const HISTORY_FRAMES: usize = 4;

/// Куда клип идёт по файлу. От этого зависит, какие кадры держать наготове.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Forward,
    Backward,
}

/// Кадр вместе с номером: по номеру видно, что картинка не изменилась.
pub(crate) struct DecodedFrame<'reader> {
    pub(crate) frame: &'reader frame::Video,
    pub(crate) serial: u64,
    /// Кадр виден с этого момента файла…
    pub(crate) from: MediaTime,
    /// …и до этого. `None` — до конца файла.
    pub(crate) until: Option<MediaTime>,
    pub(crate) decode_path: DecodePath,
}

pub(crate) enum VideoReader {
    Forward(ForwardReader),
    Backward(BackwardReader),
}

impl VideoReader {
    /// `spare` — сколько кадров сверх обычного владелец собирается держать у себя.
    pub(crate) fn open(
        path: &Path,
        footage: Footage,
        direction: Direction,
        spare: usize,
    ) -> Result<Self> {
        Ok(match direction {
            Direction::Forward => Self::Forward(ForwardReader::open(path, footage, spare)?),
            Direction::Backward => Self::Backward(BackwardReader::open(path, footage, spare)?),
        })
    }

    pub(crate) fn direction(&self) -> Direction {
        match self {
            Self::Forward(_) => Direction::Forward,
            Self::Backward(_) => Direction::Backward,
        }
    }

    pub(crate) fn presentation(&self) -> Presentation {
        match self {
            Self::Forward(reader) => reader.stream.presentation(),
            Self::Backward(reader) => reader.presentation(),
        }
    }

    /// Кадр, видимый в момент `at`. За концом файла удерживается последний кадр,
    /// до начала — первый. `None` означает, что в потоке нет ни одного кадра.
    pub(crate) fn frame_at(&mut self, at: MediaTime) -> Result<Option<DecodedFrame<'_>>> {
        let visible = match self {
            Self::Forward(reader) => reader.frame_at(at)?,
            Self::Backward(reader) => reader.frame_at(at)?,
        };
        Ok(visible.map(|(timed, until)| DecodedFrame {
            frame: &timed.frame,
            serial: timed.serial,
            from: timed.at,
            until,
            decode_path: timed.decode_path(),
        }))
    }
}

/// Подряд идущие запросы читают файл последовательно, далёкий прыжок выполняет seek.
pub(crate) struct ForwardReader {
    stream: FrameStream,
    /// Кадры прямо перед `current`, от старого к новому.
    history: VecDeque<TimedFrame>,
    /// Кадр, показанный последним.
    current: Option<TimedFrame>,
    /// Следующий кадр: без него нельзя узнать, что текущий ещё виден.
    upcoming: Option<TimedFrame>,
}

impl ForwardReader {
    fn open(path: &Path, footage: Footage, spare: usize) -> Result<Self> {
        Ok(Self {
            stream: FrameStream::open(path, footage, |_| HISTORY_FRAMES + spare)?,
            history: VecDeque::new(),
            current: None,
            upcoming: None,
        })
    }

    fn frame_at(&mut self, at: MediaTime) -> Result<Option<(&TimedFrame, Option<MediaTime>)>> {
        if self.needs_seek(at) {
            // Старые кадры отпускаем до прыжка: они занимают поверхности декодера.
            self.history.clear();
            self.current = None;
            self.upcoming = None;
            self.upcoming = self.stream.seek_before(at)?;
        }
        self.advance_to(at)?;
        Ok(self
            .visible_at(at)
            .map(|visible| (visible, self.next_after(visible.at))))
    }

    /// Когда начинается следующий прочитанный кадр.
    fn next_after(&self, at: MediaTime) -> Option<MediaTime> {
        self.history
            .iter()
            .chain(&self.current)
            .chain(&self.upcoming)
            .map(|timed| timed.at)
            .find(|start| *start > at)
    }

    /// Уже прочитанный кадр, который виден в момент `at`.
    fn visible_at(&self, at: MediaTime) -> Option<&TimedFrame> {
        self.current
            .iter()
            .chain(self.history.iter().rev())
            .find(|timed| timed.at <= at)
            .or(self.current.as_ref())
            .or(self.upcoming.as_ref())
    }

    fn needs_seek(&self, at: MediaTime) -> bool {
        match (&self.current, &self.upcoming) {
            // Нужный момент раньше всего, что ещё помним.
            (Some(current), _) if at < current.at => {
                self.history.front().is_none_or(|oldest| at < oldest.at)
            }
            (None, Some(upcoming)) if at < upcoming.at => false,
            (_, Some(upcoming)) => at > upcoming.at.saturating_add(SEQUENTIAL_READ_LIMIT),
            // Конец файла: последний кадр уже у нас, искать дальше нечего.
            (Some(_), None) => false,
            // Ничего не читали: далёкий старт сразу ищет ключевой кадр.
            (None, None) => at > SEQUENTIAL_READ_LIMIT,
        }
    }

    /// Читает подряд, пока следующий кадр не окажется позже нужного момента.
    fn advance_to(&mut self, at: MediaTime) -> Result<()> {
        loop {
            if self.upcoming.is_none() {
                self.upcoming = self.stream.next_frame()?;
            }
            match &self.upcoming {
                Some(upcoming) if upcoming.at <= at => {
                    if self.history.len() == HISTORY_FRAMES {
                        self.history.pop_front();
                    }
                    self.history.extend(self.current.take());
                    self.current = self.upcoming.take();
                }
                _ => return Ok(()),
            }
        }
    }
}
