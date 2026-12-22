//! Сборка кадра таймлайна на видеокарте. Один и тот же код рисует превью и экспорт,
//! поэтому готовый файл не может отличаться от того, что было на экране.
mod effects;
mod fusion;
mod geometry;
mod layers;
mod lut;
mod mask;
mod output;
mod passes;
mod source;
mod text;
mod text_wrap;

#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod nested_tests;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;

use crate::{
    decode::{
        stream::DecodePath,
        video::{Direction, VideoReader},
    },
    error::Result,
    surface::SharedSurface,
    time::MediaTime,
    timeline::{
        BlendMode, Material, MediaSegment, PixelSize, Timeline, Transition, TransitionKind,
        VisualClip, VisualContent, VisualStyle, VisualTrack,
    },
};
use fusion::Chain;
pub use fusion::RenderPace;
use geometry::{MaskSpace, Placement};
use gpu::{
    CanvasPool, Format, Gpu, Graph, Image, Load, Purpose, Reservation, ShaderOrigin, Texture,
};
use layers::{Blending, Layer};
use passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT, canvas};
use source::SourcePicture;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

/// Формат готового кадра: такой требует egui для чужих текстур.
pub const SCREEN_FORMAT: Format = Format::Rgba8;
pub use lut::check_lut_file;

/// Сколько файлов держать открытыми. Каждый 4K-файл занимает около 300 МБ видеопамяти.
const OPEN_READER_LIMIT: usize = 6;
/// Сколько поверхностей держит один декодер: опорные кадры и запас на показ. Точного числа
/// драйвер не сообщает, поэтому память декодеров в общем учёте — оценка.
const DECODER_SURFACES: u64 = 24;
/// Сколько кадров файл, открытый заранее, ждёт своей склейки: с запасом на две секунды показа.
const AWAITED_FRAMES: u64 = 120;
/// Дольше исправная видеокарта один кадр для кодера не рисует.
const ENCODER_FRAME_PATIENCE: Duration = Duration::from_secs(30);

/// Слой, который не удалось показать. Остальные слои кадра при этом нарисованы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerIssue {
    pub clip: u64,
    pub error: crate::error::EngineError,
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
}

/// Какой именно клип читает файл: номера от внешнего составного клипа к вложенному. Один и тот
/// же вложенный клип виден в нескольких копиях сразу, и у каждой копии своё место в файле.
type ClipPath = Vec<u64>;

struct OpenReader {
    path: PathBuf,
    reader: VideoReader,
    /// Последний импортированный кадр и его номер.
    picture: Option<(u64, SourcePicture)>,
    /// Номер сборки, в которой читатель был нужен последний раз.
    used_at: u64,
    /// Доля декодера в общем учёте видеопамяти.
    memory: Option<Reservation>,
    /// Файл открыт заранее и ещё не показан: его ждёт ближайшая склейка.
    awaited: bool,
}

impl OpenReader {
    /// Можно ли закрыть файл: текущему кадру он не нужен, а ближайшей склейке — уже нет.
    const fn is_idle(&self, frame_number: u64) -> bool {
        let wait = if self.awaited { AWAITED_FRAMES } else { 0 };
        self.used_at + wait < frame_number
    }
}

/// Что показывает клип, до масштаба и эффектов.
enum ClipPicture<'timeline> {
    /// Кадр файла или титр: картинка уже в видеопамяти.
    Decoded(SourcePicture),
    /// Другой монтаж: его ещё предстоит нарисовать.
    Montage(&'timeline MediaSegment, &'timeline Timeline),
}

impl ClipPicture<'_> {
    fn display_size(&self) -> (f64, f64) {
        match self {
            Self::Decoded(picture) => picture.display_size(),
            Self::Montage(_, montage) => (
                f64::from(montage.canvas.width),
                f64::from(montage.canvas.height),
            ),
        }
    }
}

/// Рисует кадры таймлайна. Хранит открытые файлы, поэтому живёт дольше одного кадра.
pub struct FrameRenderer {
    passes: Passes,
    luts: lut::LutCache,
    masks: mask::MaskCache,
    texts: text::TextCache,
    readers: HashMap<ClipPath, OpenReader>,
    /// Холсты прошлых кадров служат следующим.
    canvases: CanvasPool,
    frame_number: u64,
}

/// Монтаж, который рисуется прямо сейчас: открытый или вложенный в составной клип.
#[derive(Clone)]
struct Scene<'timeline> {
    timeline: &'timeline Timeline,
    at: MediaTime,
    /// Размер холста этого монтажа.
    output: PixelSize,
    /// Составные клипы, внутри которых он лежит, начиная с внешнего.
    inside: ClipPath,
    /// Время идёт назад: составной клип снаружи развёрнут.
    backward: bool,
}

/// Всё, что копится за одну сборку кадра.
struct Assembly<'timeline> {
    scene: Scene<'timeline>,
    graph: Graph,
    issues: Vec<LayerIssue>,
    software_decoded: Vec<u64>,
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

    fn report(&mut self, clip: u64, error: crate::error::EngineError) {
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
            texts: text::TextCache::default(),
            readers: HashMap::new(),
            canvases: CanvasPool::default(),
            frame_number: 0,
        }
    }

    /// Собирает кадр момента `at`. Недоступный слой не отменяет кадр, а попадает в `issues`.
    pub fn render(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        output: PixelSize,
    ) -> Result<RenderedFrame> {
        let (canvas, mut assembly) = self.compose(timeline, at, output)?;
        let screen =
            self.passes
                .gpu()
                .create_texture(Purpose::Picture, output.into(), SCREEN_FORMAT)?;
        let target = assembly.graph.external(&screen);
        self.passes.add(
            &mut assembly.graph,
            PassRequest {
                label: "To screen",
                shader: Shader::Screen,
                target,
                load: Load::Clear(TRANSPARENT),
                first: canvas,
                second: None,
                slots: &EMPTY_SLOTS,
            },
        )?;
        let Assembly {
            graph,
            issues,
            software_decoded,
            ..
        } = assembly;
        graph.run(self.passes.gpu(), &mut self.canvases, |_| {})?;
        self.masks.finish_frame();
        self.close_idle_readers();
        Ok(RenderedFrame {
            texture: screen,
            size: output,
            at,
            issues,
            software_decoded,
        })
    }

    /// То же, но результат сразу ложится в поверхность кодера двумя плоскостями YUV BT.709.
    pub(crate) fn render_for_encoder(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        output: PixelSize,
        surface: &SharedSurface,
    ) -> Result<Vec<LayerIssue>> {
        let (canvas, mut assembly) = self.compose(timeline, at, output)?;
        let slots = output::yuv_slots();
        for (shader, plane) in [Shader::LumaPlane, Shader::ChromaPlane]
            .into_iter()
            .zip(&surface.planes)
        {
            let target = assembly.graph.external(plane);
            self.passes.add(
                &mut assembly.graph,
                PassRequest {
                    label: "To encoder",
                    shader,
                    target,
                    load: Load::Clear(TRANSPARENT),
                    first: canvas,
                    second: None,
                    slots: &slots,
                },
            )?;
        }
        let gpu = self.passes.gpu();
        let report = assembly.graph.run(gpu, &mut self.canvases, |recorder| {
            recorder.release(&surface.planes);
        })?;
        // Кодер читает поверхность сразу: она обязана быть дорисована.
        gpu.wait(report.submission, ENCODER_FRAME_PATIENCE)?;
        self.masks.finish_frame();
        self.close_idle_readers();
        Ok(assembly.issues)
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
            // Готовые маски нарисованы прежним шейдером.
            self.masks.clear();
        }
        changed
    }

    /// Заранее открывает файлы клипов, которые понадобятся в момент `at`,
    /// чтобы склейка не ждала поиска ключевого кадра.
    pub fn prepare(&mut self, timeline: &Timeline, at: MediaTime) {
        self.prepare_montage(timeline, at, MediaTime::ZERO, &[], false);
    }

    /// `entry` — момент, с которого этот монтаж начнут показывать.
    fn prepare_montage(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        entry: MediaTime,
        inside: &[u64],
        backward: bool,
    ) {
        let clips = timeline.visual_tracks.iter().flat_map(|track| &track.clips);
        for clip in clips.filter(|clip| clip.range.contains(at)) {
            let VisualContent::Media(segment) = &clip.content else {
                continue;
            };
            let path: ClipPath = inside.iter().copied().chain([clip.id]).collect();
            // Первым покажут край клипа или то его место, с которого откроют весь монтаж.
            let last = clip.range.end.saturating_sub(MediaTime::from_ticks(1));
            let first_shown = entry.clamp(clip.range.start, last.max(clip.range.start));
            let offset = first_shown.saturating_sub(clip.range.start);
            let backward = backward != segment.speed.is_backward();
            match &segment.material {
                Material::Montage(inner) => {
                    let now = segment.source_time(at.saturating_sub(clip.range.start));
                    let entry = segment.source_time(offset);
                    self.prepare_montage(inner, now, entry, &path, backward);
                }
                Material::File(file) if !self.readers.contains_key(&path) => {
                    // Ошибку здесь не теряем: при показе клипа открытие повторится,
                    // и она попадёт в `issues` кадра.
                    let _ = self.source_picture(&path, file, segment.source_time(offset), backward);
                    if let Some(open) = self.readers.get_mut(&path) {
                        open.awaited = true;
                    }
                }
                Material::File(_) => {}
            }
        }
    }

    /// Закрывает все файлы и отдаёт запас холстов и масок. Следующий кадр возьмёт нужное заново.
    pub fn close_sources(&mut self) {
        self.readers.clear();
        self.masks.clear();
        self.canvases.clear();
    }

    /// Складывает слои на прозрачный холст.
    fn compose<'timeline>(
        &mut self,
        timeline: &'timeline Timeline,
        at: MediaTime,
        output: PixelSize,
    ) -> Result<(Image, Assembly<'timeline>)> {
        self.frame_number += 1;
        self.masks.begin_frame();
        let mut assembly = Assembly {
            scene: Scene {
                timeline,
                at,
                output,
                inside: ClipPath::new(),
                backward: false,
            },
            graph: Graph::default(),
            issues: Vec::new(),
            software_decoded: Vec::new(),
        };
        let canvas = self.draw_montage(&mut assembly)?;
        Ok((canvas, assembly))
    }

    /// Рисует все дорожки текущего монтажа на его собственном прозрачном холсте.
    fn draw_montage(&mut self, assembly: &mut Assembly<'_>) -> Result<Image> {
        let (timeline, at) = (assembly.scene.timeline, assembly.scene.at);
        let mut canvas = canvas(&mut assembly.graph, assembly.scene.output);
        assembly.graph.clear(canvas, TRANSPARENT);
        for track in &timeline.visual_tracks {
            match active_transition(track, at) {
                Some((transition, outgoing, incoming)) => {
                    let sides = [outgoing, incoming];
                    canvas = self.draw_transition(assembly, canvas, transition, sides)?;
                }
                None => {
                    for clip in track.clips.iter().filter(|clip| clip.range.contains(at)) {
                        if matches!(clip.content, VisualContent::Adjustment) {
                            canvas = self.adjust(assembly, canvas, clip)?;
                        } else {
                            let blending = Blending::One(clip.blend);
                            canvas = self.draw_clip(assembly, canvas, clip, blending);
                        }
                    }
                }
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
        let mut at = segment.source_time(outer.at.saturating_sub(clip.range.start));
        if !clip.range.contains(outer.at) {
            // Переход заглядывает за край клипа: там, как и у файла, стоит крайний кадр.
            let last = montage.duration.saturating_sub(MediaTime::from_ticks(1));
            at = at.min(last).max(MediaTime::ZERO);
        }
        assembly.scene = Scene {
            timeline: montage,
            at,
            output,
            inside: assembly.path_to(clip.id),
            backward: outer.backward != segment.speed.is_backward(),
        };
        let picture = self.draw_montage(assembly);
        assembly.scene = outer;
        picture
    }

    fn close_idle_readers(&mut self) {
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

    /// Кладёт клип на холст и отдаёт холст с ним. Клип, который нарисовать не вышло, холста
    /// не меняет.
    fn draw_clip<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        clip: &'timeline VisualClip,
        blending: Blending,
    ) -> Image {
        match self.try_draw_clip(assembly, canvas, clip, blending) {
            Ok(drawn) => drawn,
            Err(error) => {
                assembly.report(clip.id, error);
                canvas
            }
        }
    }

    fn try_draw_clip<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        clip: &'timeline VisualClip,
        blending: Blending,
    ) -> Result<Image> {
        let style = clip.style.visual_at(assembly.scene.at);
        if style.opacity <= 0.0 {
            return Ok(canvas);
        }
        let Some(source) = self.clip_source(assembly, clip, &style)? else {
            return Ok(canvas);
        };
        let (project, output) = (assembly.scene.timeline.canvas, assembly.scene.output);
        let source_size = source.display_size();
        let Some(placement) = Placement::new(source_size, &style, project, output) else {
            return Ok(canvas);
        };
        let (mut chain, pixels_per_unit) = match source {
            ClipPicture::Decoded(source) => {
                let size = placement.picture_size;
                let first = source.develop(&mut assembly.graph, size);
                (Chain::from_source(first, size), placement.pixels_per_unit)
            }
            ClipPicture::Montage(segment, montage) => {
                let size = geometry::montage_raster(&style, output);
                let picture = self.nested_picture(assembly, clip, segment, montage, size)?;
                let pixels_per_unit = f64::from(size.width) / f64::from(project.width.max(1));
                (Chain::over(picture, size), pixels_per_unit)
            }
        };
        let ground = effects::Ground {
            pixels_per_unit,
            space: MaskSpace::on_picture(source_size, &style, project),
        };
        self.apply_effects(assembly, &mut chain, clip, &style, &ground)?;
        let picture = self.finish_chain(assembly, clip, chain)?;
        let space = MaskSpace::on_canvas(&style, project);
        let mask = self.clip_mask(assembly, clip, &space)?;
        let layer = Layer::placed(picture, &placement, style.opacity, mask, output);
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
        style: &VisualStyle,
        ground: &effects::Ground,
    ) -> Result<()> {
        let mut tools = effects::Tools {
            passes: &mut self.passes,
            luts: &mut self.luts,
            masks: &mut self.masks,
            graph: &mut assembly.graph,
        };
        effects::apply(
            chain,
            &mut tools,
            &clip.effects.at(assembly.scene.at),
            style,
            ground,
        )
    }

    /// Маска самого клипа размером с холст.
    fn clip_mask(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        space: &MaskSpace,
    ) -> Result<Option<Image>> {
        self.masks.picture(
            &mut self.passes,
            &mut assembly.graph,
            &clip.masks.at(assembly.scene.at),
            space,
            assembly.scene.output,
        )
    }

    /// Применяет корректирующий слой к холсту и отдаёт новый холст. Непрозрачность слоя —
    /// сила эффекта: на половине видна середина между прежней картинкой и обработанной.
    fn adjust(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: Image,
        clip: &VisualClip,
    ) -> Result<Image> {
        let style = clip.style.visual_at(assembly.scene.at);
        if style.opacity <= 0.0 {
            return Ok(canvas);
        }
        let project = assembly.scene.timeline.canvas;
        let ground = effects::Ground {
            // Размытие задано в пикселях проекта: в превью и в экспорте оно одинаковое.
            pixels_per_unit: f64::from(assembly.scene.output.width)
                / f64::from(project.width.max(1)),
            space: MaskSpace::whole_frame(project),
        };
        let mut chain = Chain::over(canvas, assembly.scene.output);
        self.apply_effects(assembly, &mut chain, clip, &style, &ground)?;
        let plain = clip.blend == BlendMode::Normal;
        // Без эффектов слою нечего показать, но режим смешает картинку с ней самой.
        if !(plain && chain.is_still(canvas)) {
            let mask = self.clip_mask(assembly, clip, &ground.space)?;
            if !plain || mask.is_some() || style.opacity < 1.0 {
                let step = effects::strength(canvas, mask, style.opacity, clip.blend);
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
                let (size, pixels_per_unit) = geometry::text_raster(
                    style,
                    assembly.scene.timeline.canvas,
                    assembly.scene.output,
                );
                self.texts
                    .picture(self.passes.gpu(), content, size, pixels_per_unit)
                    .map(|picture| Some(ClipPicture::Decoded(picture)))
            }
            VisualContent::Media(segment) => {
                let file = match &segment.material {
                    Material::File(file) => file,
                    Material::Montage(montage) => {
                        return Ok(Some(ClipPicture::Montage(segment, montage)));
                    }
                };
                let offset = assembly.scene.at.saturating_sub(clip.range.start);
                let path = assembly.path_to(clip.id);
                let backward = assembly.scene.backward != segment.speed.is_backward();
                let at = segment.source_time(offset);
                let source = self.source_picture(&path, file, at, backward)?;
                if let Some(open) = self.readers.get_mut(&path) {
                    open.awaited = false;
                }
                if let Some((picture, path)) = &source {
                    if let Some(surface) = picture.surface() {
                        // Поверхность вернётся декодеру, только когда видеокарта её прочтёт.
                        assembly.graph.keep(surface);
                    }
                    if *path == DecodePath::Software {
                        let clip = assembly.outermost(clip.id);
                        assembly.software_decoded.push(clip);
                    }
                }
                Ok(source.map(|(picture, _)| ClipPicture::Decoded(picture)))
            }
        }
    }

    /// Кадр файла в его момент `at`, уже в видеопамяти. `backward` — в какую сторону пойдут
    /// следующие кадры.
    fn source_picture(
        &mut self,
        clip: &[u64],
        file: &Path,
        at: MediaTime,
        backward: bool,
    ) -> Result<Option<(SourcePicture, DecodePath)>> {
        let direction = if backward {
            Direction::Backward
        } else {
            Direction::Forward
        };
        // Клипу могли заменить файл или развернуть его: старый читатель тогда не годится.
        if self
            .readers
            .get(clip)
            .is_none_or(|open| open.path != file || open.reader.direction() != direction)
        {
            let reader = VideoReader::open(file, direction)?;
            self.readers.insert(
                clip.to_vec(),
                OpenReader {
                    path: file.to_owned(),
                    reader,
                    picture: None,
                    used_at: 0,
                    memory: None,
                    awaited: false,
                },
            );
        }
        let Some(open) = self.readers.get_mut(clip) else {
            return Ok(None);
        };
        open.used_at = self.frame_number;
        let presentation = open.reader.presentation();
        let Some(decoded) = open.reader.frame_at(at.max(MediaTime::ZERO))? else {
            return Ok(None);
        };
        let decode_path = decoded.decode_path;
        let picture = match &open.picture {
            Some((serial, picture)) if *serial == decoded.serial => picture.clone(),
            _ => {
                let picture =
                    SourcePicture::from_frame(self.passes.gpu(), decoded.frame, presentation)?;
                if open.memory.is_none() && picture.surface_bytes() > 0 {
                    let bytes = picture.surface_bytes() * DECODER_SURFACES;
                    open.memory = Some(self.passes.gpu().reserve(Purpose::Decoder, bytes));
                }
                open.picture = Some((decoded.serial, picture.clone()));
                picture
            }
        };
        Ok(Some((picture, decode_path)))
    }

    /// Каждая сторона перехода рисуется на своём холсте, затем шейдер их смешивает.
    fn draw_transition<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        transition: &Transition,
        clips: [&'timeline VisualClip; 2],
    ) -> Result<Image> {
        let sides = clips.map(|clip| {
            let side = passes::canvas(&mut assembly.graph, assembly.scene.output);
            assembly.graph.clear(side, TRANSPARENT);
            // На своём холсте смешивать не с чем: режим подействует, когда ляжет весь переход.
            self.draw_clip(assembly, side, clip, Blending::One(BlendMode::Normal))
        });
        let mixed = passes::canvas(&mut assembly.graph, assembly.scene.output);
        let progress = transition_progress(transition, assembly.scene.at);
        let mut slots = EMPTY_SLOTS;
        slots[0] = [
            transition_number(transition.kind),
            progress,
            assembly.scene.output.width as f32 / assembly.scene.output.height.max(1) as f32,
            0.0,
        ];
        self.passes.add(
            &mut assembly.graph,
            PassRequest {
                label: "Transition",
                shader: Shader::Transition,
                target: mixed,
                load: Load::Clear(TRANSPARENT),
                first: sides[0],
                second: Some(sides[1]),
                slots: &slots,
            },
        )?;
        let layer = Layer {
            picture: mixed,
            mask: None,
            slots: geometry::full_canvas_slots(),
        };
        let blending = Blending::Between {
            outgoing: clips[0].blend,
            incoming: clips[1].blend,
            progress,
        };
        layer.lay(
            &mut self.passes,
            &mut assembly.graph,
            canvas,
            assembly.scene.output,
            blending,
        )
    }
}

/// Переход, который идёт в момент `at`, вместе с обоими клипами.
fn active_transition(
    track: &VisualTrack,
    at: MediaTime,
) -> Option<(&Transition, &VisualClip, &VisualClip)> {
    let transition = track
        .transitions
        .iter()
        .find(|transition| transition.range.contains(at))?;
    let find = |id| track.clips.iter().find(|clip| clip.id == id);
    Some((
        transition,
        find(transition.outgoing)?,
        find(transition.incoming)?,
    ))
}

fn transition_progress(transition: &Transition, at: MediaTime) -> f32 {
    let duration = transition.range.duration().as_secs_f64();
    let passed = at.saturating_sub(transition.range.start).as_secs_f64();
    if duration > 0.0 {
        (passed / duration).clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}

/// Номер перехода в `transition.wgsl`.
fn transition_number(kind: TransitionKind) -> f32 {
    match kind {
        TransitionKind::CrossDissolve => 0.0,
        TransitionKind::FadeThroughBlack => 1.0,
        TransitionKind::FadeThroughWhite => 2.0,
        TransitionKind::WipeLeft => 3.0,
        TransitionKind::WipeRight => 4.0,
        TransitionKind::SlideLeft => 5.0,
        TransitionKind::SlideRight => 6.0,
        TransitionKind::PushUp => 7.0,
        TransitionKind::CircleOpen => 8.0,
        TransitionKind::ZoomIn => 9.0,
        TransitionKind::Blur => 10.0,
    }
}
