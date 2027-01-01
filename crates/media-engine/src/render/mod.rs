//! Сборка кадра таймлайна на видеокарте. Один и тот же код рисует превью и экспорт,
//! поэтому готовый файл не может отличаться от того, что было на экране.
mod catalog;
mod clean_color;
mod color_mask;
mod colour;
mod colour_path;
mod copies;
mod dust;
mod effects;
mod exposure;
mod fusion;
mod gas;
mod geometry;
mod glance;
mod handout;
mod layers;
mod lead;
mod letters;
mod limp;
mod lut;
mod machine;
mod mask;
mod matte;
mod matter;
mod object_film;
mod object_mask;
mod opener;
mod output;
mod passes;
mod pins;
mod posture;
mod proxy;
mod readers;
mod retouch;
pub(crate) mod rim;
mod rope;
mod sample;
mod settle;
mod shapes;
mod shards;
mod smooth;
mod snaps;
mod source;
mod stack;
mod steady;
pub(crate) mod study;
mod sweep;
mod tables;
mod transition;
pub mod trial;
mod upload;
mod veil;
mod waves;

#[cfg(test)]
mod camera_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod color_mask_tests;
#[cfg(test)]
mod colour_path_tests;
#[cfg(test)]
mod colour_tests;
#[cfg(test)]
mod correction_tests;
#[cfg(test)]
mod correction_tools_tests;
#[cfg(test)]
mod exposure_tests;
#[cfg(test)]
mod fall_tests;
#[cfg(test)]
mod laid_tests;
#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod lut_tests;
#[cfg(test)]
mod matte_tests;
#[cfg(test)]
mod nested_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod pixelate_tests;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod rewritten_tests;
#[cfg(test)]
mod side_by_side_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transition_tests;

#[cfg(test)]
pub(crate) use dust::tests::meeting;
pub use letters::{LetterPlace, letter_places};

use crate::{
    decode::stream::{DecodePath, Footage},
    error::{EngineError, Result},
    journal::{self, Lookups},
    playback::ViewTag,
    snaps::{FrameSnaps, SnapPoint},
    stacks::Lack,
    steady::CameraPath,
    surface::SharedSurface,
    time::{Frames, MediaRange, MediaTime},
    timeline::{
        BentLine, BlendMode, CopiesLook, DustContent, Fall, FallLook, Level, Material, Matter,
        MediaSegment, Moment, PartsLook, PixelSize, SeenContents, ShapeContent, ShapeLook, Shot,
        TextContent, Timeline, VisualClip, VisualContent, VisualStyle, VisualTrack,
    },
};
use colour::Picture;
pub use colour_path::{
    ColourDomain, ColourGround, ColourPath, ColourStage, ColourStep, Conversion, Development,
    Known, SourceColour, WrittenColour,
};
pub(crate) use exposure::BLENDS_AHEAD;
pub(crate) use exposure::Shutter;
use fusion::Chain;
pub use fusion::RenderPace;
use geometry::{MaskSpace, Placement};
pub use glance::Glance;
use gpu::{CanvasPool, Format, Gpu, Graph, Image, Load, ShaderOrigin, Submission, Texture};
pub use handout::{Handout, MostPoints};
use layers::{Blending, Layer};
pub(crate) use object_film::QUIET_NEIGHBOURS;
use passes::{PassRequest, Passes, TRANSPARENT, canvas};
pub(crate) use proxy::{Detail, FootageFrame, fitted};
use readers::{OpenReader, Reading};
pub use sample::{Exhibit, SamplePainter};
pub(crate) use smooth::wanted_by;
use source::SourcePicture;
pub(crate) use source::{OriginalFrame, PACKING, is_jpeg_format};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use trace::FrameTrace;
pub(crate) use transition::active as active_transition;

/// Формат готового кадра: такой требует egui для чужих текстур.
pub const SCREEN_FORMAT: Format = Format::Rgba8;

/// Дольше исправная видеокарта не выполняет одну отправку кадра для кодера.
const ENCODER_FRAME_PATIENCE: Duration = Duration::from_secs(30);

/// Слой, который не удалось показать. Остальные слои кадра при этом нарисованы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerIssue {
    pub clip: u64,
    pub error: EngineError,
}

/// Готовый кадр в видеопамяти.
#[derive(Clone, Debug)]
pub struct RenderedFrame {
    pub texture: Texture,
    pub size: PixelSize,
    pub at: MediaTime,
    pub issues: Vec<LayerIssue>,
    /// Клипы, которые пришлось декодировать процессором.
    pub software_decoded: Vec<u64>,
    /// Другие виды этого же кадра, заказанные вместе с ним.
    pub views: Vec<(ViewTag, Texture)>,
    /// Сколько нижних дорожек взято готовыми с диска.
    pub stacked: usize,
    /// Картинка облегчена: по лёгким копиям или по готовым кадрам мельче экрана.
    pub is_rough: bool,
    /// Чего не хватило этому самому кадру. Что готово теперь, здесь не спрашивают: на картинке его всё равно нет.
    pub lacking: BTreeSet<Lack>,
    /// Работа видеокарты, после которой кадр дорисован. `None` — кадр не рисовали.
    pub submission: Option<Submission>,
    /// Номера кадра в журнале. Кто показывает кадр, отдаёт их окну: [`gpu::WindowFrame::carry`].
    pub trace: FrameTrace,
    /// Снимки кадра изнутри, если их заказали: [`FrameRenderer::snap_next`].
    pub snaps: Option<Arc<FrameSnaps>>,
}

/// Какой именно клип читает файл: номера от внешнего составного клипа к вложенному. Один и тот
/// же вложенный клип виден в нескольких копиях сразу, и у каждой копии своё место в файле.
type ClipPath = Vec<u64>;

/// Что показывает клип, до масштаба и эффектов.
enum ClipPicture<'timeline> {
    /// Кадр файла: картинка уже в видеопамяти.
    Decoded(Box<SourcePicture>),
    /// Титр и холст, в который он помещается.
    Text(&'timeline crate::timeline::TextContent, geometry::Room),
    /// Фигура и холст, в который она помещается.
    Shape(&'timeline ShapeContent, geometry::Room),
    /// Частицы и холст, на котором их видно.
    Dust(&'timeline DustContent, geometry::Room),
    /// Вода, песок или снег и холст, на котором их видно.
    Matter(Option<Box<Matter>>, geometry::Room),
    /// Место снятого кадра без самого кадра: какой кадр файла это был и какого он размера.
    Plate(MediaTime, (f64, f64)),
    /// Несколько кадров файла, которые смешаются в один.
    Exposed(exposure::Exposed),
    /// Другой монтаж: его ещё предстоит нарисовать.
    Montage(&'timeline MediaSegment, &'timeline Timeline),
}

impl ClipPicture<'_> {
    /// Место картинки в кадре `project`, пока клип не двигали. Снятое вписано в `material_frame`.
    fn extent(&self, project: PixelSize, material_frame: PixelSize) -> geometry::Extent {
        if let Self::Shape(_, room)
        | Self::Text(_, room)
        | Self::Dust(_, room)
        | Self::Matter(_, room) = self
        {
            return room.extent;
        }
        geometry::Extent::fitted(self.display_size(project), material_frame)
    }

    /// `project` — кадр, в котором лежит клип.
    fn display_size(&self, project: PixelSize) -> (f64, f64) {
        match self {
            Self::Decoded(picture) => picture.display_size(),
            Self::Plate(_, sides) => *sides,
            Self::Exposed(pictures) => pictures
                .first()
                .map_or((0.0, 0.0), |(picture, _)| picture.display_size()),
            Self::Text(..) | Self::Shape(..) | Self::Dust(..) | Self::Matter(..) => {
                (f64::from(project.width), f64::from(project.height))
            }
            Self::Montage(_, montage) => (
                f64::from(montage.canvas.width),
                f64::from(montage.canvas.height),
            ),
        }
    }

    /// Во сколько раз картинка подробнее своего размера.
    fn sharpness(&self) -> f64 {
        match self {
            Self::Decoded(picture) => picture.sharpness(),
            Self::Exposed(pictures) => pictures
                .iter()
                .map(|(picture, _)| picture.sharpness())
                .fold(1.0, f64::max),
            Self::Plate(..)
            | Self::Text(..)
            | Self::Shape(..)
            | Self::Dust(..)
            | Self::Matter(..)
            | Self::Montage(..) => 1.0,
        }
    }

    /// Какие кадры файла показаны и с какой долей. У того, что снято не камерой, их нет.
    fn moments(&self) -> object_mask::Moments {
        match self {
            Self::Decoded(picture) => vec![(picture.from(), 1.0)],
            Self::Plate(moment, _) => vec![(*moment, 1.0)],
            Self::Exposed(pictures) => pictures
                .iter()
                .map(|(picture, share)| (picture.from(), *share))
                .collect(),
            Self::Text(..)
            | Self::Shape(..)
            | Self::Dust(..)
            | Self::Matter(..)
            | Self::Montage(..) => Vec::new(),
        }
    }
}

/// Рисует кадры таймлайна. Хранит открытые файлы, поэтому живёт дольше одного кадра.
pub struct FrameRenderer {
    passes: Passes,
    luts: lut::LutCache,
    masks: mask::MaskCache,
    objects: object_mask::ObjectCache,
    veils: veil::VeilCache,
    texts: letters::TextCache,
    outlines: shapes::OutlineCache,
    dust: dust::DustStore,
    machines: machine::MachineStore,
    readers: HashMap<ClipPath, OpenReader>,
    /// Холсты прошлых кадров служат следующим.
    canvases: CanvasPool,
    frame_number: u64,
    /// Ролики с краями, которых не оказалось на месте: о каждом сказано один раз.
    lost_rims: HashSet<PathBuf>,
    stacks: stack::StackPlan,
    /// Открывает файлы заранее.
    opener: opener::Opener,
    /// Какими файлы были у прошлого монтажа.
    contents: SeenContents,
    /// Можно ли облегчать картинку.
    detail: Detail,
    /// Облегчён ли кадр, который сейчас собирают.
    is_rough: bool,
    /// Чего не хватило кадру, который сейчас собирают. Называет это тот, кто не нашёл и нарисовал по-другому.
    lacking: BTreeSet<Lack>,
    /// Кадры останутся, и предмет без своего расчёта в них — ошибка: см. [`Self::demand_counted_physics`].
    demands_physics: bool,
    /// Кадры останутся, и клип, у которого тряску просили убрать, а путь её не посчитан, в них — тоже ошибка: см. [`Self::demand_everything_ready`].
    demands_paths: bool,
    /// Ради чего сейчас рисуют.
    trace: FrameTrace,
    /// Сколько раз кадр файла уже лежал в видеопамяти.
    pictures_seen: Lookups,
    /// Что в кадре снимают для чёрного ящика.
    snaps: snaps::Snapper,
}

/// Что зритель увидит там, где на холсте пусто.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backdrop {
    /// Чёрный экран: этот холст и есть весь кадр.
    Black,
    /// Неизвестно: холст ещё ляжет на другую картинку.
    Unknown,
}

/// Монтаж, который рисуется прямо сейчас: открытый или вложенный в составной клип.
#[derive(Clone)]
struct Scene<'timeline> {
    timeline: &'timeline Timeline,
    at: MediaTime,
    /// Сколько времени этого монтажа проходит за один показанный кадр.
    frame: MediaTime,
    /// Монтажи, внутри которых он лежит, начиная с самого внешнего.
    above: Rc<[Level]>,
    /// Размер холста этого монтажа.
    output: PixelSize,
    backdrop: Backdrop,
    /// Составные клипы, внутри которых он лежит, начиная с внешнего.
    inside: ClipPath,
    /// Время идёт назад: составной клип снаружи развёрнут.
    backward: bool,
    /// Что меняют у деталей составные клипы, внутри которых монтаж лежит.
    parts: Rc<PartsLook>,
}

impl Scene<'_> {
    const fn shot(&self) -> Shot {
        Shot {
            at: self.at,
            frame: self.frame,
        }
    }

    /// Показанный момент вместе с часами монтажей снаружи.
    fn now(&self) -> Moment<'_> {
        Moment::inside(self.at, &self.above, 0.0)
    }

    /// Момент `at` этого же монтажа рядом с показанным: из таких складывают смаз.
    fn near(&self, at: MediaTime) -> Moment<'_> {
        let passed = at.saturating_sub(self.at).ticks() as f64;
        let drift = passed / self.frame.ticks().max(1) as f64;
        Moment::inside(at, &self.above, drift)
    }

    /// Монтажи снаружи для того, что вложено в этот.
    fn with_itself(&self) -> Rc<[Level]> {
        let own = Level {
            at: self.at,
            frame: self.frame,
        };
        self.above.iter().copied().chain([own]).collect()
    }
}

/// Всё, что копится за одну сборку кадра.
struct Assembly<'timeline> {
    scene: Scene<'timeline>,
    graph: Graph,
    issues: Vec<LayerIssue>,
    software_decoded: Vec<u64>,
    /// Картинки-маски, уже нарисованные в этом кадре.
    mattes: matte::DrawnMattes,
}

impl Assembly<'_> {
    /// Полный адрес клипа текущего монтажа.
    fn path_to(&self, clip: u64) -> ClipPath {
        let outer = self.scene.inside.iter().copied();
        outer.chain([clip]).collect()
    }

    /// Клип открытого монтажа, внутри которого рисуется `clip`: о сбое говорят про него.
    fn outermost(&self, clip: u64) -> u64 {
        self.scene.inside.first().copied().unwrap_or(clip)
    }

    fn report(&mut self, clip: u64, error: EngineError) {
        let clip = self.outermost(clip);
        self.issues.push(LayerIssue { clip, error });
    }
}

impl FrameRenderer {
    /// `pace` — ждать ли сборки новых шейдеров: экран не ждёт, экспорт ждёт.
    pub fn new(gpu: Gpu, pace: RenderPace) -> Self {
        Self::with_shaders(gpu, pace, ShaderOrigin::from_environment())
    }

    /// `shaders` — откуда брать тексты: папка позволяет править эффекты на ходу.
    pub fn with_shaders(gpu: Gpu, pace: RenderPace, shaders: ShaderOrigin) -> Self {
        Self {
            passes: Passes::new(gpu, shaders, pace),
            luts: lut::LutCache::default(),
            masks: mask::MaskCache::default(),
            objects: object_mask::ObjectCache::default(),
            veils: veil::VeilCache::default(),
            texts: letters::TextCache::default(),
            outlines: shapes::OutlineCache::default(),
            dust: dust::DustStore::default(),
            machines: machine::MachineStore::default(),
            readers: HashMap::new(),
            canvases: CanvasPool::default(),
            frame_number: 0,
            lost_rims: HashSet::new(),
            stacks: stack::StackPlan::default(),
            opener: opener::Opener::default(),
            contents: SeenContents::default(),
            detail: Detail::Exact,
            is_rough: false,
            lacking: BTreeSet::new(),
            demands_physics: false,
            demands_paths: false,
            trace: FrameTrace::UNKNOWN,
            pictures_seen: Lookups::default(),
            snaps: snaps::Snapper::default(),
        }
    }

    /// Дальше рисуют кадры, которые останутся: файл или запись впрок. Показ, пока предмет не вырезан, показывает клип целиком, а пока накидки нет — открытым. Здесь это вернуло
    /// бы фон, который человек убрал, и потеряло бы руку перед наклейкой, а без пути камеры вернулась бы тряска, поэтому такой кадр — ошибка:
    /// [`NotCutOut`](EngineError::NotCutOut), [`NotCovered`](EngineError::NotCovered) или [`NotSteadied`](EngineError::NotSteadied). Последнее слово за рисованием, что бы ни
    /// говорила проверка заранее.
    pub const fn demand_everything_ready(&mut self) {
        self.objects.demand_ready();
        self.veils.demand_ready();
        self.demands_paths = true;
    }

    /// Называет кадр, который будут рисовать дальше: под его номерами пойдут записи журнала о файлах, проходах и
    /// ожиданиях. На картинку не влияет. Не назвали — кадр неизвестен.
    pub fn work_for(&mut self, frame: FrameTrace) {
        self.trace = frame;
        self.passes.work_for(frame);
    }

    /// Дальше рисуют кадры, которые останутся: файл или запись впрок. Показу довольно и предметов, вставших там, где сорвался их расчёт, а
    /// здесь такой кадр — ошибка [`EngineError::PhysicsBroke`]: последнее слово за тем, кто рисует, а не за тем, кто предсказывал.
    pub(crate) const fn demand_counted_physics(&mut self) {
        self.demands_physics = true;
    }

    /// Собирает кадр момента `at`. Недоступный слой не отменяет кадр, а попадает в `issues`.
    pub fn render(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        output: PixelSize,
    ) -> Result<RenderedFrame> {
        let (canvas, assembly) = self.compose(timeline, at, output)?;
        self.show(canvas, assembly, at, output)
    }

    /// То же, но результат сразу ложится в поверхность кодера плоскостями YUV BT.709.
    pub(crate) fn render_for_encoder(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        output: PixelSize,
        surface: &SharedSurface,
    ) -> Result<Vec<LayerIssue>> {
        let (canvas, assembly) = self.compose(timeline, at, output)?;
        let Assembly { graph, issues, .. } = assembly;
        self.hand_to_encoder(graph, canvas, surface)?;
        self.finish_frame();
        Ok(issues)
    }

    /// Готовая картинка ложится в поверхность кодера как есть.
    pub(crate) fn picture_for_encoder(
        &mut self,
        picture: &Texture,
        surface: &SharedSurface,
    ) -> Result<()> {
        let mut graph = Graph::default();
        let canvas = graph.external(picture);
        self.hand_to_encoder(graph, canvas, surface)
    }

    /// Переводит холст в плоскости YUV и ждёт, пока видеокарта их допишет.
    fn hand_to_encoder(
        &mut self,
        mut graph: Graph,
        canvas: Image,
        surface: &SharedSurface,
    ) -> Result<()> {
        for (plane, target) in output::planes_of(surface.format)?
            .iter()
            .zip(&surface.planes)
        {
            let target = graph.external(target);
            self.passes.add(
                &mut graph,
                PassRequest {
                    label: "To encoder",
                    shader: plane.shader,
                    target,
                    load: Load::Clear(TRANSPARENT),
                    first: canvas,
                    second: None,
                    slots: &plane.slots,
                },
            )?;
        }
        let gpu = self.passes.gpu();
        let report = graph.run(gpu, &mut self.canvases, |recorder| {
            recorder.release(&surface.planes);
        })?;
        // Кодер читает поверхность сразу: она обязана быть дорисована.
        // Долгий эффект режет кадр на много отправок, и каждой нужно своё время.
        let patience = ENCODER_FRAME_PATIENCE.saturating_mul(report.submissions);
        gpu.wait(report.submission, patience)?;
        Ok(())
    }

    pub(crate) fn gpu(&self) -> &Gpu {
        self.passes.gpu()
    }

    /// Надо ли время от времени заглядывать в папку шейдеров.
    pub(crate) fn may_reload_shaders(&self) -> bool {
        self.passes.may_reload()
    }

    /// Подхватывает шейдеры, изменённые на диске. Отвечает, надо ли перерисовать кадр.
    pub(crate) fn reload_shaders(&mut self) -> bool {
        let changed = self.passes.reload_changed();
        if changed {
            // Готовые маски и титры нарисованы прежним шейдером.
            self.masks.clear();
            self.objects.clear();
            self.texts.clear();
        }
        changed
    }

    /// Заранее открывает файлы клипов, которые понадобятся в момент `at`,
    /// чтобы склейка не ждала поиска ключевого кадра.
    pub fn prepare(&mut self, timeline: &Timeline, at: MediaTime) {
        self.close_replaced(timeline);
        self.prepare_montage(timeline, 0, at, MediaTime::ZERO, &[], false);
    }

    /// `lowest` — первая дорожка, которую будут рисовать; `entry` — момент, с которого этот монтаж
    /// начнут показывать.
    fn prepare_montage(
        &mut self,
        timeline: &Timeline,
        lowest: usize,
        at: MediaTime,
        entry: MediaTime,
        inside: &[u64],
        backward: bool,
    ) {
        // Готовая склейка нижних дорожек уже вырезана: её масок тоже не открывают.
        let tracks = timeline.drawn_tracks_from(lowest);
        for clip in tracks
            .into_iter()
            .flat_map(|track| &track.clips)
            .filter(|clip| clip.range.contains(at))
        {
            let VisualContent::Media(segment) = &clip.content else {
                continue;
            };
            let path: ClipPath = inside.iter().copied().chain([clip.id]).collect();
            // Первым покажут край клипа или то его место, с которого откроют весь монтаж.
            let last = clip.range.end.saturating_sub(MediaTime::from_ticks(1));
            let first_shown = entry.clamp(clip.range.start, last.max(clip.range.start));
            let offset = first_shown.saturating_sub(clip.range.start);
            let backward = backward != segment.pace.is_backward();
            match &segment.material {
                Material::Silence => {}
                Material::Montage(inner) => {
                    let now = segment.source_time(at.saturating_sub(clip.range.start));
                    let entry = segment.source_time(offset);
                    self.prepare_montage(inner, 0, now, entry, &path, backward);
                }
                Material::File(file) => {
                    let reading = Reading {
                        backward,
                        blended: segment.frames.looks_around(),
                        footage: Footage::Imported,
                    };
                    let retouch = segment.retouched();
                    let first = segment.source_time(offset);
                    // Готовому кадру оригинал не нужен, если от него ничего не оставили.
                    if !self.open_retouched_ahead(&path, file, &retouch, first, reading) {
                        self.open_ahead(&path, file, first, reading);
                    }
                    // Клип уже идёт: следующий кусок готового материала открывается до стыка.
                    let now = segment.source_time(at.saturating_sub(clip.range.start));
                    self.open_retouched_ahead(&path, file, &retouch, now, reading);
                    let frame = timeline.frame_rate.frame_start(1);
                    self.open_smooth_ahead(&path, file, clip, [offset, frame], reading);
                }
            }
        }
    }

    /// Закрывает все файлы и отдаёт запас холстов и масок. Следующий кадр возьмёт нужное заново.
    pub fn close_sources(&mut self) {
        self.readers.clear();
        self.masks.clear();
        self.objects.clear();
        self.veils.clear();
        self.texts.clear();
        self.dust.clear();
        self.machines.clear();
        self.canvases.clear();
    }

    /// Складывает слои на прозрачный холст.
    fn compose<'timeline>(
        &mut self,
        timeline: &'timeline Timeline,
        at: MediaTime,
        output: PixelSize,
    ) -> Result<(Image, Assembly<'timeline>)> {
        let mut assembly = self.begin(timeline, at, output);
        let canvas = self.draw_montage(&mut assembly)?;
        if let Some((clip, trouble)) = self.veils.take_trouble() {
            assembly.report(clip, trouble);
        }
        Ok((canvas, assembly))
    }

    /// Начинает сборку нового кадра.
    fn begin<'timeline>(
        &mut self,
        timeline: &'timeline Timeline,
        at: MediaTime,
        output: PixelSize,
    ) -> Assembly<'timeline> {
        self.frame_number += 1;
        self.close_replaced(timeline);
        self.adopt_opened();
        self.is_rough = false;
        self.lacking.clear();
        self.snaps.begin();
        self.masks.begin_frame();
        self.objects.begin_frame();
        self.texts.begin_frame();
        self.outlines.begin_frame();
        self.dust.begin_frame(self.frame_number);
        self.machines.begin_frame(self.frame_number);
        Assembly {
            scene: Scene {
                timeline,
                at,
                frame: timeline.frame_rate.frame_start(1),
                above: Rc::default(),
                output,
                backdrop: Backdrop::Black,
                inside: ClipPath::new(),
                backward: false,
                parts: Rc::default(),
            },
            graph: Graph::default(),
            issues: Vec::new(),
            software_decoded: Vec::new(),
            mattes: matte::DrawnMattes::default(),
        }
    }

    /// Рисует все дорожки текущего монтажа на его собственном прозрачном холсте.
    fn draw_montage(&mut self, assembly: &mut Assembly<'_>) -> Result<Image> {
        let empty = canvas(&mut assembly.graph, assembly.scene.output);
        assembly.graph.clear(empty, TRANSPARENT);
        self.draw_tracks(assembly, empty, 0)
    }

    /// Кладёт на `canvas` дорожки текущего монтажа, начиная с `lowest`.
    fn draw_tracks(
        &mut self,
        assembly: &mut Assembly<'_>,
        mut canvas: Image,
        lowest: usize,
    ) -> Result<Image> {
        let timeline = assembly.scene.timeline;
        for track in timeline.visual_tracks.iter().skip(lowest) {
            canvas = self.draw_track(assembly, canvas, track)?;
        }
        if assembly.scene.inside.is_empty() {
            self.look_for_broken_past(timeline, assembly.scene.at, lowest);
        }
        Ok(canvas)
    }

    /// Опирается ли кадр на сорвавшийся расчёт там, где сам он сейчас ничего не рисовал: облако частиц помнит, обо что они бились раньше.
    /// О нарисованном уже сказал [`Self::draw_clip`]. О вложенных монтажах отвечает внешний.
    fn look_for_broken_past(&mut self, timeline: &Timeline, at: MediaTime, lowest: usize) {
        let frame = Frames::exactly(at, timeline.frame_rate);
        let needed = timeline.picture_from(lowest, &frame);
        if needed.iter().any(|own| own.broken().is_some()) {
            self.lacking.insert(Lack::Physics);
        }
    }

    /// Кладёт на `canvas` то, что дорожка показывает сейчас.
    fn draw_track<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        mut canvas: Image,
        track: &'timeline VisualTrack,
    ) -> Result<Image> {
        let at = assembly.scene.at;
        if let Some((transition, sides)) = active_transition(track, at) {
            return self.draw_transition(assembly, canvas, transition, sides);
        }
        for clip in track.clips.iter().filter(|clip| clip.range.contains(at)) {
            if matches!(clip.content, VisualContent::Adjustment) {
                if let Some(notes) = &mut self.passes.notes {
                    notes.enter(assembly.path_to(clip.id));
                }
                let adjusted = self.adjust(assembly, canvas, clip);
                self.check_physics(assembly, clip);
                if let Some(notes) = &mut self.passes.notes {
                    // Слой не ложится на холст, а правит его.
                    notes.leave(None);
                }
                canvas = adjusted?;
            } else {
                let blending = Blending::One(clip.blend);
                canvas = self.draw_clip(assembly, canvas, clip, blending);
            }
        }
        Ok(canvas)
    }

    /// Картинка составного клипа: его монтаж, нарисованный на своём холсте.
    fn nested_picture<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        clip: &'timeline VisualClip,
        segment: &MediaSegment,
        montage: &'timeline Timeline,
        output: PixelSize,
    ) -> Result<Image> {
        let outer = assembly.scene.clone();
        let Shot { at, frame } = clip.shot_inside(segment, outer.shot(), montage);
        assembly.scene = Scene {
            timeline: montage,
            at,
            frame,
            above: outer.with_itself(),
            output,
            backdrop: Backdrop::Unknown,
            inside: assembly.path_to(clip.id),
            backward: outer.backward != segment.pace.is_backward(),
            parts: Rc::new(outer.parts.passed_to(
                clip.id,
                match &segment.parts {
                    Some(parts) => parts.parts_at(outer.now()),
                    None => PartsLook::default(),
                },
            )),
        };
        let picture = self.draw_montage(assembly);
        assembly.scene = outer;
        picture
    }

    /// Кладёт клип на холст и отдаёт холст с ним. Клип, который нарисовать не вышло, холста
    /// не меняет.
    fn draw_clip<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        clip: &'timeline VisualClip,
        blending: Blending,
    ) -> Image {
        let outer = self.trace;
        let laying = journal::laying(outer, clip.id);
        if let Some((_, inside)) = &laying {
            self.work_for(*inside);
        }
        if let Some(notes) = &mut self.passes.notes {
            notes.enter(assembly.path_to(clip.id));
        }
        let drawn = self.try_draw_clip(assembly, canvas, clip, blending);
        if let Some(notes) = &mut self.passes.notes {
            notes.leave(drawn.is_ok().then_some(blending));
        }
        if let Some((span, _)) = laying {
            span.end();
            self.work_for(outer);
        }
        if clip.veil.is_some() && self.veils.awaits(clip.id) {
            self.lacking.insert(Lack::Cover);
            if self.veils.is_strict() {
                assembly.report(clip.id, EngineError::NotCovered { clip: clip.id });
            }
        }
        self.check_physics(assembly, clip);
        match drawn {
            Ok(drawn) => drawn,
            Err(error) => {
                assembly.report(clip.id, error);
                canvas
            }
        }
    }

    /// Стоит ли только что нарисованный клип там, где ему велел расчёт.
    fn check_physics(&mut self, assembly: &mut Assembly<'_>, clip: &VisualClip) {
        if !clip.is_torn(assembly.scene.shot()) {
            return;
        }
        self.lacking.insert(Lack::Physics);
        if self.demands_physics {
            assembly.report(clip.id, EngineError::PhysicsBroke);
        }
    }

    fn try_draw_clip<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        clip: &'timeline VisualClip,
        blending: Blending,
    ) -> Result<Image> {
        let mut style = clip.style.visual_at(assembly.scene.now());
        if !matches!(clip.content, VisualContent::Shape(_)) && !clip.is_nested() {
            // Линий у букв и видео нет: пока рисуются соседи, они проступают.
            style.opacity *= assembly.scene.parts.sketch_of(clip.id).passed;
        }
        if style.opacity <= 0.0 {
            return Ok(canvas);
        }
        let wall = clip.copies.as_ref();
        let copies = wall.map(|wall| wall.copies_at(assembly.scene.now()));
        // Картинку готовят такой крупной, какой её покажет самая большая копия.
        let largest = copies.as_ref().map_or(1.0, CopiesLook::largest);
        if largest <= 0.0 {
            return Ok(canvas);
        }
        let drawn = VisualStyle {
            scale_x: style.scale_x * largest,
            scale_y: style.scale_y * largest,
            ..style
        };
        let Some(source) = self.clip_source(assembly, clip, &drawn)? else {
            return Ok(canvas);
        };
        let (project, output) = (assembly.scene.timeline.canvas, assembly.scene.output);
        let extent = source.extent(project, assembly.scene.timeline.material_frame);
        let Some(placement) =
            Placement::of_sharper(extent, source.sharpness(), &drawn, project, output)
        else {
            return Ok(canvas);
        };
        let watched = clip.veil.as_ref().zip(style.veil.as_ref());
        // Слой, снятый вместе с поверхностью, уже смазан её движением.
        let exposure = match watched {
            Some((_, sight)) if sight.settles => None,
            _ => self.exposure(&assembly.scene, clip, &source, extent),
        };
        let moments = source.moments();
        self.passes.note_drawn(&source);
        let is_filmed = matches!(source, ClipPicture::Decoded(_) | ClipPicture::Exposed(_));
        if is_filmed && clip.steady == CameraPath::Awaited {
            self.lacking.insert(Lack::SteadyPath);
            if self.demands_paths {
                return Err(EngineError::NotSteadied { clip: clip.id });
            }
        }
        let (mut chain, pixels_per_unit) = match source {
            ClipPicture::Decoded(source) => {
                self.snap_source(assembly, clip.id, &source);
                let size = placement.picture_size;
                let rim = self.unnoted(|own| own.rim_picture(assembly, clip, source.from(), false));
                let chain = match clip.steady.ready() {
                    Some(steadied) => {
                        let graph = &mut assembly.graph;
                        steady::develop(
                            &mut self.passes,
                            graph,
                            &source,
                            steadied,
                            rim.as_ref(),
                            size,
                        )?
                    }
                    None => {
                        let first = source.develop(&mut assembly.graph, size);
                        Chain::from_source(first, size, source.tone())
                    }
                };
                (chain, placement.pixels_per_unit)
            }
            ClipPicture::Plate(..) => {
                let size = placement.picture_size;
                let white = passes::canvas(&mut assembly.graph, size);
                assembly.graph.clear(white, [1.0; 4]);
                (
                    Chain::over(Picture::on_screen(white), size),
                    placement.pixels_per_unit,
                )
            }
            ClipPicture::Exposed(pictures) => {
                for (picture, _) in &pictures {
                    self.snap_source(assembly, clip.id, picture);
                }
                let size = placement.picture_size;
                let moments = pictures.iter().map(|(picture, _)| picture.from());
                let rims: Vec<_> = moments
                    .map(|from| self.unnoted(|own| own.rim_picture(assembly, clip, from, true)))
                    .collect();
                let Some(mixed) = exposure::develop(
                    &mut self.passes,
                    assembly,
                    &pictures,
                    clip.steady.ready().map(Arc::as_ref),
                    &rims,
                    size,
                )?
                else {
                    return Ok(canvas);
                };
                (Chain::over(mixed, size), placement.pixels_per_unit)
            }
            ClipPicture::Text(content, room) => {
                let content = assembly.scene.parts.text(content, assembly.scene.now());
                let title = self.texts.picture(
                    &mut self.passes,
                    &mut assembly.graph,
                    &content,
                    letters::TextMoment {
                        at: assembly.scene.now(),
                        spoken_at: assembly.scene.at,
                    },
                    project,
                    &room,
                )?;
                (
                    Chain::over(Picture::on_screen(title), room.size),
                    room.pixels_per_unit,
                )
            }
            ClipPicture::Shape(content, room) => {
                let scene = &assembly.scene;
                let look = scene.parts.shape(clip.id, content.at(scene.now()));
                let fall = clip.fall_at(scene.now());
                let bent = fall.as_ref().and_then(Fall::line);
                let picture = self.shape_picture(assembly, (&look, bent), &room)?;
                (Chain::over(picture, room.size), room.pixels_per_unit)
            }
            ClipPicture::Dust(content, room) => {
                let picture = self.dust_picture(assembly, clip, content, (&room, &style))?;
                (
                    Chain::over(Picture::on_screen(picture), room.size),
                    room.pixels_per_unit,
                )
            }
            ClipPicture::Matter(matter, room) => {
                self.snap_matter(assembly, clip.id, matter.as_deref());
                let picture = self.matter_picture(&mut assembly.graph, matter.as_deref(), &room)?;
                (
                    Chain::over(Picture::on_screen(picture), room.size),
                    room.pixels_per_unit,
                )
            }
            ClipPicture::Montage(segment, montage) => {
                let size = geometry::montage_raster(&drawn, montage.canvas, project, output);
                let picture = self.nested_picture(assembly, clip, segment, montage, size)?;
                let pixels_per_unit =
                    f64::from(size.width) / f64::from(montage.canvas.width.max(1));
                (
                    Chain::over(Picture::on_screen(picture), size),
                    pixels_per_unit,
                )
            }
        };
        let needed = object_mask::needed(clip, assembly.scene.now());
        let mut objects = self.objects.prepare(
            &mut self.passes,
            &mut assembly.graph,
            &needed,
            &moments,
            clip.steady.ready().map(Arc::as_ref),
            (extent.laid(), placement.picture_size),
        )?;
        if objects.is_unfinished(&needed) {
            self.lacking.insert(Lack::ObjectMask);
        }
        if let Some(trouble) = objects.take_trouble(clip.id) {
            assembly.report(clip.id, trouble);
        }
        let is_plate = matches!(clip.content, VisualContent::Plate(_));
        if is_plate && objects.awaits(&clip.masks.at(assembly.scene.now())) {
            // Снятый клип без готовой маски виден целиком, а силуэтом весь кадр быть не может.
            return Ok(canvas);
        }
        // До эффектов: цветокоррекция должна лечь на чистый край, а не на остатки фона.
        for cleaning in objects.cleanings(&clip.masks.at(assembly.scene.now())) {
            let picture = chain.settle(&mut self.passes, &mut assembly.graph)?;
            let graph = &mut assembly.graph;
            let size = placement.picture_size;
            let clean = clean_color::clean(&mut self.passes, graph, picture, &cleaning, size)?;
            self.passes.note(|| ColourStep::Worked {
                label: "Clean edge".to_owned(),
                effect: None,
                takes: picture.space.into(),
                gives: clean.space.into(),
            });
            chain.start_over(graph, clean);
        }
        let ground = effects::Ground {
            pixels_per_unit,
            sides: extent.sides(),
            space: MaskSpace::on_picture(extent, &style),
            objects,
        };
        self.apply_effects(assembly, &mut chain, clip, &ground)?;
        let picture = self.finish_chain(assembly, clip, chain)?;
        self.snap_image(assembly, (SnapPoint::Clip, clip.id), Some(picture));
        let pinned = clip
            .pins
            .as_ref()
            .map(|pins| pins.pins_at(assembly.scene.now()));
        if let Some(exposure) = exposure {
            let masks = self.swept_masks(assembly, clip, &style, &ground, &placement)?;
            let [own_mask, canvas_mask] = masks;
            let mut canvas_mask = self.matted(assembly, clip, canvas_mask)?;
            if let Some((veil, sight)) = watched.filter(|(_, sight)| sight.hides) {
                canvas_mask = self.veils.covered(
                    &mut self.passes,
                    &mut assembly.graph,
                    (clip.id, veil, sight),
                    canvas_mask,
                    (project, output),
                )?;
            }
            self.snap_image(
                assembly,
                (SnapPoint::Mask, clip.id),
                canvas_mask.or(own_mask),
            );
            let own = (picture, own_mask);
            let rubber =
                pinned.map(|pinned| self.rubber(&mut assembly.graph, own, extent, &style, &pinned));
            let layer = sweep::Finished {
                rubber: rubber.transpose()?,
                picture,
                extent,
                style: &style,
                drawn: &drawn,
                pixels_per_unit: placement.pixels_per_unit,
                ground: &ground,
                canvas_mask,
                own_mask,
            };
            return self.lay_swept(assembly, canvas, clip, &layer, &exposure, blending);
        }
        let space = MaskSpace::on_canvas(&style, project);
        let mut mask;
        let mut layer;
        let pinned = pinned.filter(|pinned| !pinned.is_at_rest());
        let fall = clip.fall_at(assembly.scene.now()).map(|fall| fall.look);
        let is_bent = fall.as_ref().is_some_and(FallLook::is_in_parts);
        // Маска, матовый слой и накидка стоят в кадре, а тело уезжает: такой клип сначала ложится на свой холст.
        let ride = match &fall {
            Some(FallLook::Rigid { posture, part }) => {
                let head = posture.skeleton.heads.get(*part).copied().flatten();
                head.map(|head| (posture, head))
            }
            _ => None,
        };
        let is_covered = !clip.masks.at(assembly.scene.now()).is_empty()
            || clip.matte.is_some()
            || watched.is_some();
        if pinned.is_some() || copies.is_some() || is_bent || (ride.is_some() && is_covered) {
            // Маска, которая едет с клипом, гнётся и повторяется вместе с ним.
            let masks = self.swept_masks(assembly, clip, &style, &ground, &placement)?;
            let [own_mask, canvas_mask] = masks;
            let graph = &mut assembly.graph;
            let own = (picture, own_mask);
            let rubber = pinned
                .as_ref()
                .map(|pinned| self.rubber(graph, own, extent, &style, pinned))
                .transpose()?;
            let lead = wall.and_then(|wall| wall.lead_at(assembly.scene.now()));
            let finished = copies::Finished {
                picture,
                mask: own_mask,
                rubber: rubber.as_ref(),
                extent,
                pixels_per_unit: placement.pixels_per_unit,
            };
            let changes = copies::Changes {
                pinned: pinned.as_ref(),
                fall: fall.as_ref(),
                copies: copies.as_ref(),
                lead: lead.as_ref(),
            };
            let alone = self.on_own_canvas(graph, finished, &style, changes, (project, output))?;
            mask = canvas_mask;
            layer = Layer::whole(alone, output).with_opacity(style.opacity);
            layer.mask = mask;
        } else {
            mask = self.clip_mask(assembly, clip, &space, &ground.objects)?;
            layer = Layer::placed(picture, &placement, style.opacity, mask, output);
            if let Some((posture, head)) = ride {
                let (passes, graph) = (&mut self.passes, &mut assembly.graph);
                let standing = posture::stand(passes, graph, &[posture], [0.0; 2])?;
                layer = layer.carried(standing.places, head, project);
            }
        }
        if let Some((veil, sight)) = watched.filter(|(_, sight)| sight.settles) {
            let own = passes::canvas(&mut assembly.graph, output);
            assembly.graph.clear(own, TRANSPARENT);
            let plain = Blending::One(BlendMode::Normal);
            layer.lay(&mut self.passes, &mut assembly.graph, own, output, plain)?;
            let settled = self.veils.settled(
                &mut self.passes,
                &mut assembly.graph,
                (clip.id, veil, sight),
                own,
                (project, output),
            )?;
            // Своя маска уже на слое, а накидка ложится после размытия: край руки его не касается.
            mask = None;
            layer = Layer::whole(settled, output);
        }
        mask = self.matted(assembly, clip, mask)?;
        layer.mask = mask;
        if let Some((veil, sight)) = watched.filter(|(_, sight)| sight.hides) {
            layer.mask = self.veils.covered(
                &mut self.passes,
                &mut assembly.graph,
                (clip.id, veil, sight),
                mask,
                (project, output),
            )?;
        }
        self.snap_image(assembly, (SnapPoint::Mask, clip.id), layer.mask);
        layer.lay(
            &mut self.passes,
            &mut assembly.graph,
            canvas,
            output,
            blending,
        )
    }

    fn apply_effects(
        &mut self,
        assembly: &mut Assembly<'_>,
        chain: &mut Chain,
        clip: &VisualClip,
        ground: &effects::Ground,
    ) -> Result<()> {
        self.luts.frame = self.trace;
        let mut tools = effects::Tools {
            passes: &mut self.passes,
            luts: &mut self.luts,
            masks: &mut self.masks,
            machines: &mut self.machines,
            frame: self.frame_number,
            graph: &mut assembly.graph,
        };
        let running = assembly.scene.at.saturating_sub(clip.range.start);
        chain.set_time(running.as_secs_f64());
        effects::apply(
            chain,
            &mut tools,
            &clip.effects.at(assembly.scene.now()),
            ground,
        )
    }

    /// Маска самого клипа размером с холст.
    fn clip_mask(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        space: &MaskSpace,
        objects: &object_mask::Objects,
    ) -> Result<Option<Image>> {
        let masks = clip.masks.at(assembly.scene.now());
        // Пока предмет не вырезан, клип виден целиком.
        if objects.awaits(&masks) {
            return Ok(None);
        }
        self.masks.picture(
            &mut self.passes,
            &mut assembly.graph,
            &masks,
            &mask::Place {
                space,
                size: assembly.scene.output,
                source: None,
                pixels_per_unit: f64::from(assembly.scene.output.width)
                    / f64::from(assembly.scene.timeline.canvas.width.max(1)),
                objects,
            },
        )
    }

    /// Применяет корректирующий слой к холсту и отдаёт новый холст. Непрозрачность слоя —
    /// сила эффекта: на половине видна середина между прежней картинкой и обработанной.
    fn adjust<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        clip: &'timeline VisualClip,
    ) -> Result<Image> {
        let style = clip.style.visual_at(assembly.scene.now());
        if style.opacity <= 0.0 {
            return Ok(canvas);
        }
        let project = assembly.scene.timeline.canvas;
        let ground = effects::Ground {
            // Размытие задано в пикселях проекта: в превью и в экспорте оно одинаковое.
            pixels_per_unit: f64::from(assembly.scene.output.width)
                / f64::from(project.width.max(1)),
            sides: [project.width, project.height].map(f64::from),
            space: MaskSpace::whole_frame(project),
            // Своей картинки у слоя нет, и вырезать не из чего.
            objects: object_mask::Objects::default(),
        };
        let below = Picture::on_screen(canvas);
        let mut chain = Chain::over(below, assembly.scene.output);
        self.apply_effects(assembly, &mut chain, clip, &ground)?;
        let plain = clip.blend == BlendMode::Normal;
        // Без эффектов слою нечего показать, но режим смешает картинку с ней самой.
        if !(plain && chain.is_still(below)) {
            let mask = self.clip_mask(assembly, clip, &ground.space, &ground.objects)?;
            let mask = self.matted(assembly, clip, mask)?;
            if !plain || mask.is_some() || style.opacity < 1.0 {
                let step = effects::strength(below, mask, style.opacity, clip.blend);
                chain.push(&mut self.passes, &mut assembly.graph, step)?;
            }
        }
        self.finish_chain(assembly, clip, chain)
    }

    /// Дорисовывает цепочку клипа; эффекты, которые не получились, попадают в `issues`.
    fn finish_chain(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        chain: Chain,
    ) -> Result<Image> {
        let (picture, errors) = chain.finish(&mut self.passes, &mut assembly.graph)?;
        for error in errors {
            assembly.report(clip.id, error);
        }
        Ok(picture)
    }

    fn shape_picture(
        &mut self,
        assembly: &mut Assembly<'_>,
        look: (&ShapeLook, Option<&BentLine>),
        room: &geometry::Room,
    ) -> Result<Picture> {
        let raster = (room.size, room.pixels_per_unit);
        let image = shapes::picture(
            (&mut self.passes, &mut self.outlines),
            &mut assembly.graph,
            look,
            raster,
        )?;
        Ok(Picture::on_screen(image))
    }

    /// Картинка клипа до масштаба и эффектов. `None` — показывать нечего.
    fn clip_source<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        clip: &'timeline VisualClip,
        style: &VisualStyle,
    ) -> Result<Option<ClipPicture<'timeline>>> {
        match &clip.content {
            // Корректирующий слой меняет готовый холст в `adjust`.
            VisualContent::Missing | VisualContent::Adjustment => Ok(None),
            VisualContent::Text(content) => {
                let scene = &assembly.scene;
                let (now, frame) = (scene.now(), scene.timeline.canvas);
                let shown = scene.parts.text(content, now);
                let reach = self.texts.reach(&shown, now, frame);
                let room = title_room(scene, clip, content, reach, style);
                Ok(Some(ClipPicture::Text(content, room)))
            }
            VisualContent::Shape(content) => {
                let scene = &assembly.scene;
                Ok(Some(ClipPicture::Shape(
                    content,
                    shape_room(scene, clip, content, style),
                )))
            }
            VisualContent::Dust(content) => {
                let scene = &assembly.scene;
                let room = dust::room(scene, clip, style);
                Ok(Some(ClipPicture::Dust(content, room)))
            }
            VisualContent::Matter(content) => {
                let scene = &assembly.scene;
                let room = dust::room(scene, clip, style);
                let shown = content.0.matter_at(scene.now()).map(Box::new);
                Ok(Some(ClipPicture::Matter(shown, room)))
            }
            VisualContent::Plate(plate) => {
                let offset = assembly.scene.at.saturating_sub(clip.range.start);
                let [width, height] = plate.sides;
                let moment = plate.segment.source_time(offset);
                Ok(Some(ClipPicture::Plate(moment, (width, height))))
            }
            VisualContent::Media(segment) => {
                let file = match &segment.material {
                    Material::File(file) => file,
                    Material::Silence => return Ok(None),
                    Material::Montage(montage) => {
                        return Ok(Some(ClipPicture::Montage(segment, montage)));
                    }
                };
                let retouch = segment.retouched();
                let offset = assembly.scene.at.saturating_sub(clip.range.start);
                let path = assembly.path_to(clip.id);
                let backward = assembly.scene.backward != segment.pace.is_backward();
                let blended = segment.frames.looks_around() && !segment.pace.is_frozen();
                let source = if blended {
                    let frame = assembly.scene.timeline.frame_rate.frame_start(1);
                    let smooth =
                        self.smooth_picture(&path, file, clip, [offset, frame], backward)?;
                    match smooth {
                        Some(shown) => Some((shown.pictures, shown.decode_path)),
                        // Ещё не нарисовано или рисовать не просили.
                        None => {
                            let shutter = Shutter::new(segment, offset, frame);
                            self.exposed_pictures(&path, file, &retouch, &shutter, backward)?
                        }
                    }
                } else {
                    let at = segment.source_time(offset);
                    let reading = Reading {
                        backward,
                        blended,
                        footage: Footage::Imported,
                    };
                    self.clip_pictures(&path, file, &retouch, at, reading)?
                        .map(|shown| (shown.pictures, shown.decode_path))
                };
                let Some((pictures, path)) = source else {
                    return Ok(None);
                };
                // Читатель помнит кадр без профиля: смена профиля не требует читать файл заново.
                let mut pictures: Vec<_> = pictures
                    .into_iter()
                    .map(|(picture, share)| (picture.recorded_as(segment.profile), share))
                    .collect();
                for surface in pictures.iter().filter_map(|(picture, _)| picture.surface()) {
                    // Поверхность вернётся декодеру, только когда видеокарта её прочтёт.
                    assembly.graph.keep(surface);
                }
                if path == DecodePath::Software {
                    let clip = assembly.outermost(clip.id);
                    assembly.software_decoded.push(clip);
                }
                if pictures.len() > 1 {
                    return Ok(Some(ClipPicture::Exposed(pictures)));
                }
                Ok(pictures
                    .pop()
                    .map(|(picture, _)| ClipPicture::Decoded(Box::new(picture))))
            }
        }
    }
}

/// Холст титра. Копий бывают тысячи, и пустые поля вокруг букв видеокарта закрашивала бы у каждой:
/// неподвижному титру хватает места по самим буквам.
fn title_room(
    scene: &Scene<'_>,
    clip: &VisualClip,
    content: &TextContent,
    reach: [f64; 2],
    style: &VisualStyle,
) -> geometry::Room {
    let project = scene.timeline.canvas;
    let is_tight = clip.copies.is_some()
        && content.motion.is_none()
        && clip.effects.at(scene.now()).is_empty();
    if is_tight {
        let sides = reach.map(|reach| reach * 2.0);
        return geometry::drawn_room(sides, style, project, scene.output);
    }
    geometry::text_room(reach, style, project, scene.output)
}

/// Холст фигуры на этот кадр, вместе со всем, что с ней случится, пока открыт затвор.
fn shape_room(
    scene: &Scene<'_>,
    clip: &VisualClip,
    content: &ShapeContent,
    style: &VisualStyle,
) -> geometry::Room {
    let project = scene.timeline.canvas;
    let still = MediaRange::new(scene.at, scene.at);
    let open = clip
        .shutter
        .and_then(|_| clip.open_shutter(scene.at, scene.frame));
    let mut sides = content.room(open.unwrap_or(still), |at| scene.near(at));
    // Размытие и свечение выходят за край фигуры: им отдан весь кадр.
    if !clip.effects.at(scene.now()).is_empty() {
        sides[0] = sides[0].max(f64::from(project.width));
        sides[1] = sides[1].max(f64::from(project.height));
    }
    geometry::drawn_room(sides, style, project, scene.output)
}
