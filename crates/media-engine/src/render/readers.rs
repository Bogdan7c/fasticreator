//! Открытые файлы клипов: у каждого видимого клипа свой читатель, кадры лежат в видеопамяти.
use super::{FrameRenderer, exposure, opener::Opened, source::SourcePicture};
#[cfg(test)]
use crate::timeline::PixelSize;
use crate::{
    decode::{
        stream::{DecodePath, Footage},
        video::{Direction, VideoReader},
    },
    error::Result,
    journal::{self, Part},
    time::MediaTime,
    timeline::{Timeline, is_among},
};
#[cfg(test)]
use gpu::Texture;
use gpu::{Purpose, Reservation};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

/// Сколько файлов держать открытыми. Каждый 4K-файл занимает около 300 МБ видеопамяти.
const OPEN_READER_LIMIT: usize = 6;
/// Сколько поверхностей держит один декодер: опорные кадры и запас на показ. Точного числа
/// драйвер не сообщает, поэтому память декодеров в общем учёте — оценка.
const DECODER_SURFACES: u64 = 24;
/// Сколько кадров файл, открытый заранее, ждёт своей склейки: с запасом на две секунды показа.
const AWAITED_FRAMES: u64 = 180;
/// Столько сборок назад читатель был нужен — значит, он и сейчас в ходу: дополнительные виды кадра
/// собираются отдельно и тоже идут в счёт.
const RUNNING_FRAMES: u64 = 12;
/// Как клип собирается читать файл.
#[derive(Clone, Copy)]
pub(super) struct Reading {
    /// В какую сторону пойдут следующие кадры.
    pub(super) backward: bool,
    /// Понадобятся и соседние кадры: картинка складывается из нескольких.
    pub(super) blended: bool,
    /// Кто записал файл.
    pub(super) footage: Footage,
}

impl Reading {
    const fn direction(self) -> Direction {
        if self.backward {
            Direction::Backward
        } else {
            Direction::Forward
        }
    }

    /// Открывает файл так, как его собираются читать.
    pub(super) fn open(self, file: &Path) -> Result<VideoReader> {
        let spare = if self.blended {
            exposure::SPARE_SURFACES
        } else {
            0
        };
        VideoReader::open(file, self.footage, self.direction(), spare)
    }
}

/// Готовый ролик сам по себе: клипа у него нет, а читателю нужен хозяин.
const NO_CLIP: [u64; 1] = [0];
const PREPARED: Reading = Reading {
    backward: false,
    blended: false,
    footage: Footage::Prepared,
};

/// Импортированный кадр файла.
pub(super) struct KeptPicture {
    pub(super) serial: u64,
    pub(super) from: MediaTime,
    pub(super) until: Option<MediaTime>,
    pub(super) picture: SourcePicture,
    pub(super) decode_path: DecodePath,
}

pub(super) struct OpenReader {
    path: PathBuf,
    reader: VideoReader,
    /// Декодер открыт с запасом поверхностей на несколько кадров сразу.
    pub(super) blended: bool,
    /// Последние импортированные кадры, от старого к новому.
    pictures: VecDeque<KeptPicture>,
    /// Номер сборки, в которой читатель был нужен последний раз.
    used_at: u64,
    /// Доля декодера в общем учёте видеопамяти.
    memory: Option<Reservation>,
    /// Файл открыт заранее и ещё не показан: его ждёт ближайшая склейка.
    pub(super) awaited: bool,
    /// Журнал уже знает, что этот файл декодирует процессор.
    is_fallback_told: bool,
}

impl OpenReader {
    fn new(path: PathBuf, reader: VideoReader, reading: Reading) -> Self {
        Self {
            path,
            reader,
            blended: reading.blended,
            pictures: VecDeque::new(),
            used_at: 0,
            memory: None,
            awaited: false,
            is_fallback_told: false,
        }
    }

    pub(super) fn reads(&self, file: &Path) -> bool {
        self.path == file
    }

    /// Импортированный кадр, который виден в момент файла `at`.
    pub(super) fn remembered(&self, at: MediaTime) -> Option<&KeptPicture> {
        self.pictures
            .iter()
            .find(|kept| kept.from <= at && kept.until.is_none_or(|until| at < until))
    }

    /// Кадр, показанный последним.
    pub(super) fn newest(&self) -> Option<&KeptPicture> {
        self.pictures.back()
    }

    /// Можно ли закрыть файл: текущему кадру он не нужен, а ближайшей склейке — уже нет.
    const fn is_idle(&self, frame_number: u64) -> bool {
        let wait = if self.awaited { AWAITED_FRAMES } else { 0 };
        self.used_at + wait < frame_number
    }
}

impl FrameRenderer {
    pub(super) fn close_idle_readers(&mut self) {
        while self.readers.len() > OPEN_READER_LIMIT {
            let idle = self
                .readers
                .iter()
                .filter(|(_, open)| open.is_idle(self.frame_number))
                .min_by_key(|(_, open)| open.used_at)
                .map(|(clip, _)| clip.clone());
            // Все файлы нужны текущему кадру: закрывать нечего.
            let Some(clip) = idle else { return };
            self.readers.remove(&clip);
        }
    }

    /// Читает ли клип свой файл прямо сейчас. Читатель, который давно стоит, — не в счёт: пока шли
    /// готовые кадры, нужное место ушло далеко вперёд.
    pub(super) fn is_reading(&self, clip: &[u64]) -> bool {
        let open = self.readers.get(clip);
        open.is_some_and(|open| {
            let wait = if open.awaited {
                AWAITED_FRAMES
            } else {
                RUNNING_FRAMES
            };
            open.used_at + wait >= self.frame_number
        })
    }

    /// Забирает файлы, которые успели открыться сбоку.
    pub(super) fn adopt_opened(&mut self) {
        let opened = self.opener.ready();
        self.adopt(opened);
    }

    /// Ждёт, пока откроется всё, что попросили открыть заранее.
    #[cfg(test)]
    pub(crate) fn wait_for_openings(&mut self) {
        while self.opener.is_busy() {
            self.adopt_opened();
            std::thread::yield_now();
        }
    }

    /// Сколько файлов держит рендер.
    #[cfg(test)]
    pub(crate) fn open_files(&self) -> usize {
        self.readers.len()
    }

    /// Закрывает файлы, которые с прошлого монтажа переписали под прежним именем. Открытый раньше читатель показывал бы то, чего на диске больше нет, а если файл писали поверх — мусор.
    pub(super) fn close_replaced(&mut self, timeline: &Timeline) {
        let replaced = self.contents.replaced(&timeline.contents);
        if replaced.is_empty() {
            return;
        }
        self.readers
            .retain(|_, open| !is_among(&replaced, &open.path));
        self.opener.forget_files(&replaced);
    }

    fn adopt(&mut self, opened: Vec<Opened>) {
        for one in opened {
            // Ошибку расскажет показ: он откроет файл ещё раз.
            let Ok(reader) = one.reader else { continue };
            let mut open = OpenReader::new(one.file, reader, one.reading);
            open.used_at = self.frame_number;
            open.awaited = true;
            self.readers.insert(one.clip, open);
        }
    }

    /// Кадр файла в его момент `at`, уже в видеопамяти.
    pub(super) fn source_picture(
        &mut self,
        clip: &[u64],
        file: &Path,
        at: MediaTime,
        reading: Reading,
    ) -> Result<Option<(SourcePicture, DecodePath)>> {
        let frame = self.trace;
        let opened = self.opener.wait_for(clip, file, frame);
        self.adopt(opened);
        // Клипу могли заменить файл или развернуть его: старый читатель тогда не годится.
        // Запас поверхностей у открытого декодера тоже не вырастет.
        if self.readers.get(clip).is_none_or(|open| {
            open.path != file
                || open.reader.direction() != reading.direction()
                || (reading.blended && !open.blended)
        }) {
            let part = Part::of_clip(&journal::OPEN, frame, clip);
            let reader = reading.open(file)?;
            drop(part);
            let open = OpenReader::new(file.to_owned(), reader, reading);
            self.readers.insert(clip.to_vec(), open);
        }
        let Some(open) = self.readers.get_mut(clip) else {
            return Ok(None);
        };
        open.used_at = self.frame_number;
        let at = at.max(MediaTime::ZERO);
        // Кадры выдержки стоят по обе стороны от показанного: ходить за каждым к читателю
        // значило бы гонять его туда и обратно.
        if reading.blended
            && let Some(kept) = open.remembered(at)
        {
            self.pictures_seen.hit();
            return Ok(Some((kept.picture.clone(), kept.decode_path)));
        }
        let presentation = open.reader.presentation();
        let part = Part::of_clip(&journal::READ, frame, clip);
        let Some(decoded) = open.reader.frame_at(at)? else {
            return Ok(None);
        };
        part.read_until(decoded.decode_path, decoded.decoded);
        if decoded.decode_path == DecodePath::Software && !open.is_fallback_told {
            open.is_fallback_told = true;
            journal::on_processor(frame, clip);
        }
        let serial = decoded.serial;
        #[cfg(any(test, feature = "test-support"))]
        if crate::faults::forgets_pictures() {
            open.pictures.clear();
        }
        if let Some(kept) = open.pictures.iter_mut().find(|kept| kept.serial == serial) {
            // Начало следующего кадра могло стать известно только теперь.
            kept.until = decoded.until;
            self.pictures_seen.hit();
            return Ok(Some((kept.picture.clone(), kept.decode_path)));
        }
        self.pictures_seen.miss();
        let part = Part::of_clip(&journal::IMPORT, frame, clip);
        let kept = KeptPicture {
            serial,
            from: decoded.from,
            until: decoded.until,
            picture: SourcePicture::from_frame(
                &self.passes.gpu().working_for(part.inside),
                decoded.frame,
                decoded.from,
                presentation,
            )?,
            decode_path: decoded.decode_path,
        };
        drop(part);
        let picture = kept.picture.clone();
        if open.memory.is_none() && picture.surface_bytes() > 0 {
            let spare = if open.blended {
                exposure::SPARE_SURFACES as u64
            } else {
                0
            };
            let bytes = picture.surface_bytes() * (DECODER_SURFACES + spare);
            open.memory = Some(self.passes.gpu().reserve(Purpose::Decoder, bytes));
        }
        let room = if reading.blended {
            exposure::REMEMBERED
        } else {
            1
        };
        let decode_path = kept.decode_path;
        open.pictures.push_back(kept);
        while open.pictures.len() > room {
            open.pictures.pop_front();
        }
        Ok(Some((picture, decode_path)))
    }

    /// Декодирует кадр ролика, записанного впрок, и отвечает, кто это сделал. `None` — кадра нет.
    pub(crate) fn decode_prepared(
        &mut self,
        film: &Path,
        at: MediaTime,
    ) -> Result<Option<DecodePath>> {
        let read = self.source_picture(&NO_CLIP, film, at, PREPARED)?;
        Ok(read.map(|(_, path)| path))
    }

    /// Кадр ролика, записанного впрок, целиком и уже дорисованный: таким его увидел бы монтаж.
    #[cfg(test)]
    pub(crate) fn prepared_picture(
        &mut self,
        film: &Path,
        at: MediaTime,
        size: PixelSize,
    ) -> Result<Option<(Texture, DecodePath)>> {
        use super::{
            colour::Space,
            fusion::Chain,
            passes::{EMPTY_SLOTS, PassRequest, Shader, TRANSPARENT},
        };
        use gpu::{Format, Graph, Load};
        const PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);
        let Some((source, path)) = self.source_picture(&NO_CLIP, film, at, PREPARED)? else {
            return Ok(None);
        };
        let gpu = self.passes.gpu().clone();
        let mut graph = Graph::default();
        let mut chain = Chain::from_source(source.develop(&mut graph, size), size, source.tone());
        let shown = chain.settle_as(&mut self.passes, &mut graph, Space::Screen)?;
        let picture = gpu.create_texture(Purpose::Canvas, size.into(), Format::Rgba8)?;
        let target = graph.external(&picture);
        self.passes.add(
            &mut graph,
            PassRequest {
                label: "Prepared frame",
                shader: Shader::Screen,
                target,
                load: Load::Clear(TRANSPARENT),
                first: shown.image,
                second: None,
                slots: &EMPTY_SLOTS,
            },
        )?;
        let report = graph.run(&gpu, &mut self.canvases, |_| {})?;
        gpu.wait(report.submission, PATIENCE)?;
        Ok(Some((picture, path)))
    }
}
