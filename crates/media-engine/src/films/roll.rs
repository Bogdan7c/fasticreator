//! Катушка: один кодер на весь процесс, а файлы под ним сменяются.
//!
//! Второй кодер в том же процессе открывать нельзя нигде и никогда: после закрытого декодера он подвешивает видеоблок (см. [`crate::export`]). А кусков подряд бывает много, и у всех общий
//! долгий расчёт. Поэтому кодер открывают один раз, раньше первого декодера, и закрывают последним, а пакеты каждого куска уходят в свой файл: он начинается с опорного кадра и от соседних не
//! зависит.
use super::{
    FRAME_RATE, FilmCoder, FilmMatrix, FilmRecipe, FilmStyle, STEADY_RATE,
    processor::ProcessorTrack,
};
use crate::{
    error::{EngineError, Result},
    export::{
        Container, Step, UnfinishedFile,
        coder::{FrameKind, PictureCoder},
        muxer::Muxer,
        video::VideoTrack,
    },
    render::{FrameRenderer, RenderPace},
    timeline::PixelSize,
};
use ffmpeg_next::{Packet, Rational};
use gpu::{Gpu, Texture};
use std::path::Path;

/// Столько кадров кодер держит у себя самое большее: видеокарта один или два, а процессор — сколько просит его взгляд вперёд. Это предел от вечного ожидания, а не выбор человека.
const LONGEST_DELAY: u32 = 400;

pub(crate) struct FilmRoll {
    // Порядок важен: кодер дожидается начатых кадров раньше, чем исчезнет всё остальное.
    coder: Box<dyn PictureCoder>,
    film: Option<Film>,
    renderer: FrameRenderer,
    container: Container,
    matrix: FilmMatrix,
    /// Сколько кадров кодер получил с самого начала.
    sent: i64,
}

/// Файл, в который сейчас пишут.
struct Film {
    muxer: Muxer,
    file: UnfinishedFile,
    /// Номер первого его кадра у кодера.
    first: i64,
    frames: i64,
    /// Сколько кадров кодер уже отдал.
    confirmed: i64,
}

impl FilmRoll {
    /// Открывает кодер. `source_rate` — сколько кадров в секунде исходника: по ней считается битрейт.
    pub(crate) fn open(
        gpu: Gpu,
        size: PixelSize,
        recipe: &FilmRecipe,
        source_rate: f64,
    ) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let (coder, container, matrix): (Box<dyn PictureCoder>, _, _) = match &recipe.coder {
            FilmCoder::Card(format) => {
                let plan = recipe.card_plan(*format, size, source_rate, FRAME_RATE);
                // Кодеру видеокарты картинку рисует шейдер, и всегда в BT.709.
                let track = VideoTrack::start(&plan)?;
                (Box::new(track), plan.container, FilmMatrix::Bt709)
            }
            FilmCoder::Processor(name) => {
                let container = ProcessorTrack::container(name)?;
                let track = ProcessorTrack::start(name, recipe, size, source_rate, FRAME_RATE)?;
                let matrix = track.film_matrix();
                (Box::new(track), container, matrix)
            }
        };
        Ok(Self {
            coder,
            film: None,
            renderer: FrameRenderer::new(gpu, RenderPace::Offline),
            container,
            matrix,
            sent: 0,
        })
    }

    /// В какой матрице ложится цвет.
    pub(crate) const fn matrix(&self) -> FilmMatrix {
        self.matrix
    }

    /// То же для роликов, кадры которых лежат через равное время.
    pub(crate) fn open_steady(gpu: Gpu, size: PixelSize, style: FilmStyle) -> Result<Self> {
        Self::open(gpu, size, &style.into(), STEADY_RATE)
    }

    /// Катушка проверки: видеокарте, у которой кодера нет, картинки читает и жмёт процессор.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn plain(gpu: Gpu, size: PixelSize, name: &str, key_every: u32) -> Result<Self> {
        let recipe = FilmRecipe {
            coder: FilmCoder::Processor(name.to_owned()),
            key_every,
            ..FilmRecipe::default()
        };
        Self::plain_by(gpu, size, (name, &recipe))
    }

    /// То же со своими ключами кодера.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn plain_by(
        gpu: Gpu,
        size: PixelSize,
        (name, recipe): (&str, &FilmRecipe),
    ) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let track = ProcessorTrack::start_plain(name, recipe, size, FRAME_RATE)?;
        Ok(Self {
            matrix: track.film_matrix(),
            coder: Box::new(track),
            film: None,
            renderer: FrameRenderer::new(gpu, RenderPace::Offline),
            container: ProcessorTrack::container(name)?,
            sent: 0,
        })
    }

    /// Дальше кадры ложатся в этот файл. Пока он не дописан, под своим именем его нет.
    pub(crate) fn begin(&mut self, path: &Path) -> Result<()> {
        debug_assert!(self.film.is_none(), "прежний файл сперва заканчивают");
        let file = UnfinishedFile::new(path)?;
        let mut muxer = Muxer::create(&file.way_in(), self.container, path)?;
        self.coder.join(&mut muxer)?;
        self.film = Some(Film {
            muxer,
            file,
            first: self.sent,
            frames: 0,
            confirmed: 0,
        });
        Ok(())
    }

    pub(crate) fn add(&mut self, picture: &Texture) -> Result<()> {
        let Some(film) = &mut self.film else {
            return Err(EngineError::InvalidRequest("кадру некуда лечь".into()));
        };
        // Самый первый кадр кодер и сам делает опорным.
        let kind = if film.frames == 0 && film.first > 0 {
            FrameKind::Key
        } else {
            FrameKind::Any
        };
        film.frames += 1;
        self.coder
            .add(&mut self.renderer, picture, self.sent, kind)?;
        self.sent += 1;
        self.take()
    }

    /// Дописывает файл и ставит его на место, а кодер остаётся. Последние кадры он отдаёт, только когда за ними приходят следующие, и ради них повторяют последний: повторы никуда не ложатся.
    pub(crate) fn end(&mut self) -> Result<()> {
        let mut repeats = 0;
        while self.film.as_ref().is_some_and(|film| !film.is_confirmed()) {
            if repeats == LONGEST_DELAY {
                return Err(EngineError::Encode("кодер не отдал кадры куска".into()));
            }
            self.coder.repeat(self.sent)?;
            self.sent += 1;
            repeats += 1;
            self.take()?;
        }
        self.film.take().map_or(Ok(()), Film::publish)
    }

    /// Бросает начатый файл: на диске его не остаётся, а его запоздавшие кадры никуда не лягут.
    pub(crate) fn abandon(&mut self) {
        self.film = None;
        // Если сорвалась запись пакета, готовое ещё ждёт внутри, и нового кадра кодер не принял бы. О своей беде он скажет следующему кадру.
        let _ = self.take();
    }

    /// Закрывает кодер. Начатый файл при этом дописан и стоит на месте.
    pub(crate) fn finish(self) -> Result<()> {
        self.finish_in_steps(&mut || Ok(()))
    }

    /// То же, а после каждого кадра, который отдал кодер, зовёт `step`. Ошибка в ответ обрывает запись, но начатых кадров кодер всё равно дождётся.
    pub(crate) fn finish_in_steps(mut self, step: Step<'_>) -> Result<()> {
        self.coder.end()?;
        self.take_in_steps(step)?;
        self.film.take().map_or(Ok(()), Film::publish)
    }

    fn take(&mut self) -> Result<()> {
        self.take_in_steps(&mut || Ok(()))
    }

    fn take_in_steps(&mut self, step: Step<'_>) -> Result<()> {
        let Self { coder, film, .. } = self;
        let (stream, time_base) = coder.track();
        coder.take(&mut |packet| {
            if let Some(film) = film {
                film.write(packet, stream, time_base)?;
            }
            step()
        })
    }
}

impl Film {
    const fn is_confirmed(&self) -> bool {
        self.confirmed >= self.frames
    }

    /// Кладёт пакет, если он из этого файла. Повторы и запоздавшее от прежних сюда не относятся.
    fn write(&mut self, mut packet: Packet, stream: usize, time_base: Rational) -> Result<()> {
        // Кодер, который времени не называет, отдаёт кадры по порядку.
        let index = packet.pts().unwrap_or(self.first + self.confirmed) - self.first;
        if !(0..self.frames).contains(&index) {
            return Ok(());
        }
        if self.confirmed == 0 && self.first > 0 && !packet.is_key() {
            // Такой файл показал бы на первых кадрах чужое.
            return Err(EngineError::Encode(
                "кусок начался не с опорного кадра".into(),
            ));
        }
        packet.set_pts(packet.pts().map(|pts| pts - self.first));
        packet.set_dts(packet.dts().map(|dts| dts - self.first));
        self.muxer.write_picture(packet, stream, time_base)?;
        self.confirmed += 1;
        Ok(())
    }

    fn publish(mut self) -> Result<()> {
        self.muxer.finish()?;
        self.file.publish()
    }
}

#[cfg(test)]
#[path = "roll_tests.rs"]
mod tests;
