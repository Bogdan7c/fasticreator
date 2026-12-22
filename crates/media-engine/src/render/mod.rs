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
        BlendMode, MediaSegment, PixelSize, Timeline, Transition, TransitionKind, VisualClip,
        VisualContent, VisualStyle, VisualTrack,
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
use std::{collections::HashMap, path::PathBuf, time::Duration};

/// Формат готового кадра: такой требует egui для чужих текстур.
pub const SCREEN_FORMAT: Format = Format::Rgba8;
pub use lut::check_lut_file;

/// Сколько файлов держать открытыми. Каждый 4K-файл занимает около 300 МБ видеопамяти.
const OPEN_READER_LIMIT: usize = 6;
/// Сколько поверхностей держит один декодер: опорные кадры и запас на показ. Точного числа
/// драйвер не сообщает, поэтому память декодеров в общем учёте — оценка.
const DECODER_SURFACES: u64 = 24;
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

struct OpenReader {
    path: PathBuf,
    reader: VideoReader,
    /// Последний импортированный кадр и его номер.
    picture: Option<(u64, SourcePicture)>,
    /// Номер сборки, в которой читатель был нужен последний раз.
    used_at: u64,
    /// Доля декодера в общем учёте видеопамяти.
    memory: Option<Reservation>,
}

/// Рисует кадры таймлайна. Хранит открытые файлы, поэтому живёт дольше одного кадра.
pub struct FrameRenderer {
    passes: Passes,
    luts: lut::LutCache,
    masks: mask::MaskCache,
    texts: text::TextCache,
    readers: HashMap<u64, OpenReader>,
    /// Холсты прошлых кадров служат следующим.
    canvases: CanvasPool,
    frame_number: u64,
}

/// Всё, что копится за одну сборку кадра.
struct Assembly<'timeline> {
    timeline: &'timeline Timeline,
    at: MediaTime,
    output: PixelSize,
    graph: Graph,
    issues: Vec<LayerIssue>,
    software_decoded: Vec<u64>,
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
        for clip in timeline.visual_tracks.iter().flat_map(|track| &track.clips) {
            let VisualContent::Media(segment) = &clip.content else {
                continue;
            };
            if clip.range.contains(at) && !self.readers.contains_key(&clip.id) {
                // Ошибку здесь не теряем: при показе клипа открытие повторится,
                // и она попадёт в `issues` кадра.
                let _ = self.source_picture(clip.id, segment, MediaTime::ZERO);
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
        let mut graph = Graph::default();
        let mut canvas = canvas(&mut graph, output);
        graph.clear(canvas, TRANSPARENT);
        let mut assembly = Assembly {
            timeline,
            at,
            output,
            graph,
            issues: Vec::new(),
            software_decoded: Vec::new(),
        };
        for track in &timeline.visual_tracks {
            match active_transition(track, at) {
                Some((transition, outgoing, incoming)) => {
                    let sides = [outgoing, incoming];
                    canvas = self.draw_transition(&mut assembly, canvas, transition, sides)?;
                }
                None => {
                    for clip in track.clips.iter().filter(|clip| clip.range.contains(at)) {
                        if matches!(clip.content, VisualContent::Adjustment) {
                            canvas = self.adjust(&mut assembly, canvas, clip)?;
                        } else {
                            let blending = Blending::One(clip.blend);
                            canvas = self.draw_clip(&mut assembly, canvas, clip, blending);
                        }
                    }
                }
            }
        }
        Ok((canvas, assembly))
    }

    fn close_idle_readers(&mut self) {
        while self.readers.len() > OPEN_READER_LIMIT {
            let idle = self
                .readers
                .iter()
                .filter(|(_, open)| open.used_at < self.frame_number)
                .min_by_key(|(_, open)| open.used_at)
                .map(|(clip, _)| *clip);
            // Все файлы нужны текущему кадру: закрывать нечего.
            let Some(clip) = idle else { return };
            self.readers.remove(&clip);
        }
    }

    /// Кладёт клип на холст и отдаёт холст с ним. Клип, который нарисовать не вышло, холста
    /// не меняет.
    fn draw_clip(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: Image,
        clip: &VisualClip,
        blending: Blending,
    ) -> Image {
        match self.try_draw_clip(assembly, canvas, clip, blending) {
            Ok(drawn) => drawn,
            Err(error) => {
                assembly.issues.push(LayerIssue {
                    clip: clip.id,
                    error,
                });
                canvas
            }
        }
    }

    fn try_draw_clip(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: Image,
        clip: &VisualClip,
        blending: Blending,
    ) -> Result<Image> {
        let style = clip.style.visual_at(assembly.at);
        if style.opacity <= 0.0 {
            return Ok(canvas);
        }
        let Some(source) = self.clip_source(assembly, clip, &style)? else {
            return Ok(canvas);
        };
        let (project, output) = (assembly.timeline.canvas, assembly.output);
        let source_size = source.display_size();
        let Some(placement) = Placement::new(source_size, &style, project, output) else {
            return Ok(canvas);
        };
        let size = placement.picture_size;
        let first = source.develop(&mut assembly.graph, size);
        let mut chain = Chain::from_source(first, size);
        let ground = effects::Ground {
            pixels_per_unit: placement.pixels_per_unit,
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
            &clip.effects.at(assembly.at),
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
            &clip.masks.at(assembly.at),
            space,
            assembly.output,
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
        let style = clip.style.visual_at(assembly.at);
        if style.opacity <= 0.0 {
            return Ok(canvas);
        }
        let project = assembly.timeline.canvas;
        let ground = effects::Ground {
            // Размытие задано в пикселях проекта: в превью и в экспорте оно одинаковое.
            pixels_per_unit: f64::from(assembly.output.width) / f64::from(project.width.max(1)),
            space: MaskSpace::whole_frame(project),
        };
        let mut chain = Chain::over(canvas, assembly.output);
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
        let issues = errors.into_iter().map(|error| LayerIssue {
            clip: clip.id,
            error,
        });
        assembly.issues.extend(issues);
        Ok(picture)
    }

    /// Картинка клипа до масштаба и эффектов. `None` — показывать нечего.
    fn clip_source(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        style: &VisualStyle,
    ) -> Result<Option<SourcePicture>> {
        match &clip.content {
            // Корректирующий слой меняет готовый холст в `adjust`.
            VisualContent::Missing | VisualContent::Adjustment => Ok(None),
            VisualContent::Text(content) => {
                let (size, pixels_per_unit) =
                    geometry::text_raster(style, assembly.timeline.canvas, assembly.output);
                self.texts
                    .picture(self.passes.gpu(), content, size, pixels_per_unit)
                    .map(Some)
            }
            VisualContent::Media(segment) => {
                let offset = assembly.at.saturating_sub(clip.range.start);
                let source = self.source_picture(clip.id, segment, offset)?;
                if let Some((picture, path)) = &source {
                    if let Some(surface) = picture.surface() {
                        // Поверхность вернётся декодеру, только когда видеокарта её прочтёт.
                        assembly.graph.keep(surface);
                    }
                    if *path == DecodePath::Software {
                        assembly.software_decoded.push(clip.id);
                    }
                }
                Ok(source.map(|(picture, _)| picture))
            }
        }
    }

    /// Кадр файла в момент `offset` от начала клипа, уже в видеопамяти.
    fn source_picture(
        &mut self,
        clip: u64,
        segment: &MediaSegment,
        offset: MediaTime,
    ) -> Result<Option<(SourcePicture, DecodePath)>> {
        let direction = if segment.speed.is_backward() {
            Direction::Backward
        } else {
            Direction::Forward
        };
        // Клипу могли заменить файл или развернуть его: старый читатель тогда не годится.
        if self
            .readers
            .get(&clip)
            .is_none_or(|open| open.path != segment.path || open.reader.direction() != direction)
        {
            let reader = VideoReader::open(&segment.path, direction)?;
            self.readers.insert(
                clip,
                OpenReader {
                    path: segment.path.clone(),
                    reader,
                    picture: None,
                    used_at: 0,
                    memory: None,
                },
            );
        }
        let Some(open) = self.readers.get_mut(&clip) else {
            return Ok(None);
        };
        open.used_at = self.frame_number;
        let presentation = open.reader.presentation();
        let at = segment.source_time(offset).max(MediaTime::ZERO);
        let Some(decoded) = open.reader.frame_at(at)? else {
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
    fn draw_transition(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: Image,
        transition: &Transition,
        clips: [&VisualClip; 2],
    ) -> Result<Image> {
        let sides = clips.map(|clip| {
            let side = passes::canvas(&mut assembly.graph, assembly.output);
            assembly.graph.clear(side, TRANSPARENT);
            // На своём холсте смешивать не с чем: режим подействует, когда ляжет весь переход.
            self.draw_clip(assembly, side, clip, Blending::One(BlendMode::Normal))
        });
        let mixed = passes::canvas(&mut assembly.graph, assembly.output);
        let progress = transition_progress(transition, assembly.at);
        let mut slots = EMPTY_SLOTS;
        slots[0] = [
            transition_number(transition.kind),
            progress,
            assembly.output.width as f32 / assembly.output.height.max(1) as f32,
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
            assembly.output,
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
