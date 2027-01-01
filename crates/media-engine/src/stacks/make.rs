//! Запись склейки и проверка, успевает ли кусок без неё.
//!
//! ВНИМАНИЕ: писать можно только в отдельном процессе, и кодер в нём один, сколько бы кусков ни было: см. [`crate::films`] и [`StackMaker`]. Взвешивание ничего не кодирует.
use super::{Printer, StackGrid, StackPrint, StackShelf, shelf::About, shelf::FILM};
use crate::{
    error::{EngineError, Result},
    films::{FilmRoll, FilmStyle},
    fingerprint::SeenFile,
    proxies::ProxyShelf,
    render::{Detail, FrameRenderer, RenderPace},
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice, Texture};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// Дольше исправная видеокарта кадр не рисует.
const PATIENCE: Duration = Duration::from_secs(60);
/// Сторона плитки, в которой ищется самая прозрачная точка.
const TILE: u32 = 32;
/// Плотнее этого пустот не видно ни глазу, ни режиму наложения.
const SOLID: f32 = 0.998;
/// Сколько кадров подряд меряется в одном месте. Меньше нельзя: первые кадры декодер отдаёт из
/// запаса, и по ним любой поток кажется быстрым.
const WEIGHED: usize = 24;
/// Сколько кадров перед ними не считаются: открываются файлы, собираются шейдеры, кончается запас.
const WARMING: usize = 12;
/// Столько мест куска проверяется: дорогой клип мог занять только его конец.
const SPOTS: usize = 3;

/// Какую склейку записать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackOrder {
    pub part: i64,
    /// Что должно получиться. Если монтаж успел стать другим, работа не начинается.
    pub print: StackPrint,
    pub size: PixelSize,
    pub style: FilmStyle,
}

/// Папка недописанного ролика: после сбоя или отмены её не остаётся.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        // После успеха папка уже носит другое имя.
        if self.0.exists()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!("Недописанные кадры не убраны: {error}");
        }
    }
}

/// Рисует и пишет куски один за другим. Кодер у него один, и читатели файлов те же: кодер открывают раньше первого декодера, закрывают последним, а файлы кусков сменяются под ним.
pub struct StackMaker {
    // Порядок важен: кодер кончает работу раньше, чем закроется последний читатель.
    roll: FilmRoll,
    renderer: FrameRenderer,
    gpu: Gpu,
    size: PixelSize,
    style: FilmStyle,
    /// Файлы монтажа, какими их увидели впервые. Читатели у кусков общие и держат открытым тот файл, который застали.
    seen: HashMap<PathBuf, SeenFile>,
}

impl StackMaker {
    /// Открывает кодер. Зовут раньше всего, что читает файлы, и раньше расчёта физики тоже: силуэты предметов он снимает с тех же видео.
    pub fn open(gpu: &Gpu, size: PixelSize, style: FilmStyle) -> Result<Self> {
        let roll = FilmRoll::open_steady(gpu.clone(), size, style)?;
        Ok(Self::with(roll, gpu, size, style))
    }

    /// То же, но пишет процессор, кодером с этим именем: видеоблок проверкам недоступен.
    #[cfg(any(test, feature = "test-support"))]
    pub fn plain(gpu: &Gpu, size: PixelSize, style: FilmStyle, coder: &str) -> Result<Self> {
        let roll = FilmRoll::plain(gpu.clone(), size, coder, 1 /* key_every */)?;
        Ok(Self::with(roll, gpu, size, style))
    }

    fn with(roll: FilmRoll, gpu: &Gpu, size: PixelSize, style: FilmStyle) -> Self {
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        renderer.demand_everything_ready();
        renderer.demand_counted_physics();
        Self {
            roll,
            renderer,
            gpu: gpu.clone(),
            size,
            style,
            seen: HashMap::new(),
        }
    }

    /// Сводит дорожки куска от низа до нужной высоты и кладёт ролик на полку, когда кодер отдал его весь. Не вышло — от куска ничего не остаётся.
    pub fn make(
        &mut self,
        shelf: &StackShelf,
        timeline: &Timeline,
        order: &StackOrder,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<()> {
        if (order.size, order.style) != (self.size, self.style) {
            return Err(EngineError::InvalidRequest(
                "у другого размера и записи свой процесс".into(),
            ));
        }
        if shelf.has(order.print) {
            return Ok(());
        }
        let made = self.write(shelf, timeline, order, cancel, progress);
        if made.is_err() {
            self.roll.abandon();
        }
        made
    }

    /// Закрывает кодер. Читатели файлов закрываются после него.
    pub fn finish(self) -> Result<()> {
        let Self { roll, renderer, .. } = self;
        let finished = roll.finish();
        drop(renderer);
        finished
    }

    /// Файл заменили между кусками — этот нарисовали бы по прежнему, а назвали по новому. Такому куску нужен свежий процесс.
    fn reads_the_same(&mut self, printer: &Printer) -> Result<()> {
        for file in printer.seen_files() {
            let path = file.path();
            let known = self.seen.entry(path.to_owned());
            if known.or_insert_with(|| file.clone()) != file {
                return Err(EngineError::SourceChanged(path.to_owned()));
            }
        }
        Ok(())
    }

    fn write(
        &mut self,
        shelf: &StackShelf,
        timeline: &Timeline,
        order: &StackOrder,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<()> {
        let mut printer = Printer::default();
        let prints = printer.part(timeline, order.part);
        let height = prints.iter().position(|print| *print == order.print);
        let Some(height) = height else {
            return Err(EngineError::InvalidRequest(
                "монтаж уже не тот, для которого просили кадры".into(),
            ));
        };
        self.reads_the_same(&printer)?;
        let lower = Timeline {
            visual_tracks: timeline.visual_tracks[..height].to_vec(),
            ..timeline.clone()
        };
        let moments = StackGrid::of(timeline).moments(order.part, timeline.duration);
        let target = shelf.folder_of(order.print);
        let unfinished = Unfinished(target.with_extension(format!("{}.part", std::process::id())));
        std::fs::create_dir_all(&unfinished.0).map_err(|error| EngineError::Output {
            path: target,
            reason: error.to_string(),
        })?;
        let Self {
            roll,
            renderer,
            gpu,
            ..
        } = self;
        roll.begin(&unfinished.0.join(FILM))?;
        let mut eye = SolidEye::new(gpu, order.size)?;
        let mut is_solid = true;
        for (number, at) in moments.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            let canvas = renderer.canvas_frame(&lower, *at, order.size)?;
            if let Some(issue) = canvas.issues.into_iter().next() {
                // Испорченный кадр показали бы и после того, как причина исчезла.
                return Err(issue.error);
            }
            is_solid = is_solid && eye.sees_solid(gpu, &canvas.texture)?;
            roll.add(&canvas.texture)?;
            progress((number + 1) as f32 / moments.len() as f32);
        }
        roll.end()?;
        // Отменить могли и на последнем кадре: такой ролик на полку не кладут.
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let about = About {
            width: order.size.width,
            height: order.size.height,
            frames: moments.len(),
            is_solid,
        };
        printer.check_files()?;
        shelf.put(order.print, about, &unfinished.0)
    }
}

/// Как кадры показывают в окне.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownAs {
    pub size: PixelSize,
    /// Лёгкие копии, которыми пользуется проигрыватель. `None` — клипы читают оригиналы.
    pub proxies: Option<ProxyShelf>,
}

/// Сколько занимает кадр каждого из кусков, если рисовать его вживую. `found` получает кусок и время.
pub fn weigh_parts(
    gpu: &Gpu,
    timeline: &Timeline,
    parts: &[i64],
    shown: &ShownAs,
    cancel: &AtomicBool,
    found: &mut dyn FnMut(i64, Duration),
) -> Result<()> {
    let grid = StackGrid::of(timeline);
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    renderer.set_detail(Detail::Fast(shown.proxies.clone()));
    for part in parts {
        let mut worst = None;
        for spot in spots(timeline, &grid.moments(*part, timeline.duration)) {
            // Середина места: у краёв клипа бывают затемнения.
            let start = spot.len().saturating_sub(WARMING + WEIGHED) / 2;
            let run = &spot[start..(start + WARMING + WEIGHED).min(spot.len())];
            worst = worst.max(pace_of(
                gpu,
                &mut renderer,
                timeline,
                run,
                shown.size,
                cancel,
            )?);
        }
        if let Some(cost) = worst {
            found(*part, cost);
        }
    }
    Ok(())
}

/// Делит кадры куска там, где клипы начинаются и кончаются, и отдаёт самые длинные места.
fn spots<'moments>(
    timeline: &Timeline,
    moments: &'moments [MediaTime],
) -> Vec<&'moments [MediaTime]> {
    let tracks = timeline.drawn_tracks();
    let clips = || tracks.iter().flat_map(|track| &track.clips);
    let shown = |at: MediaTime| clips().filter(move |clip| clip.range.contains(at));
    let is_same = |a: &MediaTime, b: &MediaTime| {
        shown(*a)
            .map(|clip| clip.id)
            .eq(shown(*b).map(|clip| clip.id))
    };
    let mut spots: Vec<_> = moments.chunk_by(is_same).collect();
    spots.sort_by_key(|spot| std::cmp::Reverse(spot.len()));
    spots.truncate(SPOTS);
    spots
}

/// Сколько времени в среднем занимает кадр, когда они идут подряд. `None` — место короче разгона.
///
/// Кадр готовится, пока видеокарта рисует прошлый, — так же, как при проигрывании. Поэтому в счёт
/// идёт общее время, а не сумма отдельных работ.
fn pace_of(
    gpu: &Gpu,
    renderer: &mut FrameRenderer,
    timeline: &Timeline,
    run: &[MediaTime],
    size: PixelSize,
    cancel: &AtomicBool,
) -> Result<Option<Duration>> {
    // У короткого места разгон короче: хоть какая-то цена лучше никакой.
    let warming = WARMING.min(run.len() / 2);
    let mut started = Instant::now();
    let mut previous = None;
    for (number, at) in run.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        if number == warming {
            started = Instant::now();
        }
        let canvas = renderer.canvas_frame(timeline, *at, size)?;
        if let Some(submission) = previous.replace(canvas.submission) {
            gpu.wait(submission, PATIENCE)?;
        }
    }
    if let Some(submission) = previous {
        gpu.wait(submission, PATIENCE)?;
    }
    let count = (run.len() - warming) as u32;
    Ok((count > 0).then(|| started.elapsed() / count))
}

/// Смотрит, закрыт ли кадр целиком.
struct SolidEye {
    shader: ComputePipeline,
    tiles: [u32; 2],
    thinnest: Buffer,
}

impl SolidEye {
    fn new(gpu: &Gpu, size: PixelSize) -> Result<Self> {
        let tiles = [size.width, size.height].map(|side| side.div_ceil(TILE));
        let wgsl = format!(
            "const SIDE = {TILE}u;\n{}",
            include_str!("shaders/solid.wgsl")
        );
        let spec = ComputeSpec {
            label: "stacks/solid",
            wgsl: &wgsl,
            entry: "main",
        };
        let numbers = u64::from(tiles[0]) * u64::from(tiles[1]);
        Ok(Self {
            shader: gpu.create_compute_pipeline(&spec)?,
            tiles,
            thinnest: gpu.create_storage(Purpose::Table, numbers * 4)?,
        })
    }

    fn sees_solid(&mut self, gpu: &Gpu, picture: &Texture) -> Result<bool> {
        let mut recorder = gpu.recorder()?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.shader,
            textures: &[picture],
            buffers: &[&self.thinnest],
            parameters: bytemuck::cast_slice(&self.tiles),
            groups: [self.tiles[0].div_ceil(8), self.tiles[1].div_ceil(8), 1],
        })?;
        let whole = Slice {
            buffer: &self.thinnest,
            offset: 0,
        };
        let bytes = u64::from(self.tiles[0]) * u64::from(self.tiles[1]) * 4;
        let download = recorder.download(whole, bytes)?;
        let submission = recorder.submit()?;
        let numbers = download.read(gpu, submission, PATIENCE)?;
        let mut numbers = numbers.as_chunks::<4>().0.iter();
        Ok(numbers.all(|number| f32::from_le_bytes(*number) >= SOLID))
    }
}
