//! Сборка кадра таймлайна на видеокарте. Один и тот же код рисует превью и экспорт,
//! поэтому готовый файл не может отличаться от того, что было на экране.
mod effects;
mod geometry;
mod lut;
mod output;
mod passes;
mod source;
mod text;
mod text_wrap;

#[cfg(test)]
mod tests;

use crate::{
    decode::{
        stream::DecodePath,
        video::{Direction, VideoReader},
    },
    error::Result,
    gpu::{GpuContext, dma_buf::SharedSurface},
    time::MediaTime,
    timeline::{
        MediaSegment, PixelSize, Timeline, Transition, TransitionKind, VisualClip, VisualContent,
        VisualStyle, VisualTrack,
    },
};
use effects::Picture;
use geometry::Placement;
use passes::{EMPTY_SLOTS, Passes, Shader, Target, WORKING_FORMAT, create_target};
use source::SourcePicture;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

/// Формат готового кадра: такой требует egui для чужих текстур.
pub const SCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub use lut::check_lut_file;

/// Сколько файлов держать открытыми. Каждый 4K-файл занимает около 300 МБ видеопамяти.
const OPEN_READER_LIMIT: usize = 6;

/// Слой, который не удалось показать. Остальные слои кадра при этом нарисованы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerIssue {
    pub clip: u64,
    pub error: crate::error::EngineError,
}

/// Готовый кадр в видеопамяти.
#[derive(Clone, Debug)]
pub struct RenderedFrame {
    pub texture: wgpu::Texture,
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
}

/// Рисует кадры таймлайна. Хранит открытые файлы, поэтому живёт дольше одного кадра.
pub struct FrameRenderer {
    passes: Passes,
    luts: lut::LutCache,
    texts: text::TextCache,
    readers: HashMap<u64, OpenReader>,
    frame_number: u64,
}

/// Всё, что копится за одну сборку кадра.
struct Assembly<'timeline> {
    timeline: &'timeline Timeline,
    at: MediaTime,
    output: PixelSize,
    encoder: wgpu::CommandEncoder,
    /// Поверхности декодера, которые читает видеокарта.
    surfaces: Vec<Arc<SharedSurface>>,
    issues: Vec<LayerIssue>,
    software_decoded: Vec<u64>,
}

impl FrameRenderer {
    pub fn new(gpu: GpuContext) -> Self {
        Self {
            passes: Passes::new(gpu),
            luts: lut::LutCache::default(),
            texts: text::TextCache::default(),
            readers: HashMap::new(),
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
        let (canvas, mut assembly) = self.compose(timeline, at, output);
        let screen = create_target(self.passes.gpu(), output, SCREEN_FORMAT);
        self.passes.run(
            &mut assembly.encoder,
            Shader::Screen,
            &screen,
            Target::Clear,
            (&canvas, None),
            &EMPTY_SLOTS,
        );
        let (issues, software_decoded) = self.submit(assembly)?;
        Ok(RenderedFrame {
            texture: screen,
            size: output,
            at,
            issues,
            software_decoded,
        })
    }

    /// Чёрный кадр с причиной вместо картинки. Номер клипа 0 означает сбой всего кадра.
    pub(crate) fn failed_frame(
        &self,
        at: MediaTime,
        size: PixelSize,
        error: crate::error::EngineError,
    ) -> RenderedFrame {
        RenderedFrame {
            texture: create_target(self.passes.gpu(), size, SCREEN_FORMAT),
            size,
            at,
            issues: vec![LayerIssue { clip: 0, error }],
            software_decoded: Vec::new(),
        }
    }

    /// То же, но результат сразу ложится в поверхность кодера двумя плоскостями YUV BT.709.
    pub(crate) fn render_for_encoder(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        output: PixelSize,
        surface: &SharedSurface,
    ) -> Result<Vec<LayerIssue>> {
        let (canvas, mut assembly) = self.compose(timeline, at, output);
        let slots = output::yuv_slots();
        for (shader, plane) in [Shader::LumaPlane, Shader::ChromaPlane]
            .into_iter()
            .zip(&surface.planes)
        {
            self.passes.run(
                &mut assembly.encoder,
                shader,
                plane,
                Target::Clear,
                (&canvas, None),
                &slots,
            );
        }
        self.submit(assembly).map(|(issues, _)| issues)
    }

    pub(crate) fn gpu(&self) -> &GpuContext {
        self.passes.gpu()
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

    /// Закрывает все файлы. Следующий кадр откроет нужные заново.
    pub fn close_sources(&mut self) {
        self.readers.clear();
    }

    /// Складывает слои на прозрачный холст.
    fn compose<'timeline>(
        &mut self,
        timeline: &'timeline Timeline,
        at: MediaTime,
        output: PixelSize,
    ) -> (wgpu::Texture, Assembly<'timeline>) {
        self.frame_number += 1;
        let gpu = self.passes.gpu().clone();
        let mut canvas = create_target(&gpu, output, WORKING_FORMAT);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("timeline frame"),
            });
        clear(&mut encoder, &canvas);
        let mut assembly = Assembly {
            timeline,
            at,
            output,
            encoder,
            surfaces: Vec::new(),
            issues: Vec::new(),
            software_decoded: Vec::new(),
        };
        for track in &timeline.visual_tracks {
            match active_transition(track, at) {
                Some((transition, outgoing, incoming)) => {
                    self.draw_transition(&mut assembly, &canvas, transition, outgoing, incoming);
                }
                None => {
                    for clip in track.clips.iter().filter(|clip| clip.range.contains(at)) {
                        if matches!(clip.content, VisualContent::Adjustment) {
                            canvas = self.adjust(&mut assembly, canvas, clip);
                        } else {
                            self.draw_clip(&mut assembly, &canvas, clip);
                        }
                    }
                }
            }
        }
        (canvas, assembly)
    }

    fn submit(&mut self, assembly: Assembly<'_>) -> Result<(Vec<LayerIssue>, Vec<u64>)> {
        let gpu = self.passes.gpu();
        gpu.submit(assembly.encoder.finish());
        // Поверхности возвращаются декодеру только после того, как видеокарта их прочла.
        let surfaces = assembly.surfaces;
        gpu.queue.on_submitted_work_done(move || drop(surfaces));
        gpu.device
            .poll(wgpu::PollType::Poll)
            .map_err(|error| crate::error::EngineError::Gpu(error.to_string()))?;
        self.close_idle_readers();
        Ok((assembly.issues, assembly.software_decoded))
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

    fn draw_clip(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: &wgpu::Texture,
        clip: &VisualClip,
    ) {
        if let Err(error) = self.try_draw_clip(assembly, canvas, clip) {
            assembly.issues.push(LayerIssue {
                clip: clip.id,
                error,
            });
        }
    }

    fn try_draw_clip(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: &wgpu::Texture,
        clip: &VisualClip,
    ) -> Result<()> {
        let style = clip.style.visual_at(assembly.at);
        if style.opacity <= 0.0 {
            return Ok(());
        }
        let Some(source) = self.clip_source(assembly, clip, &style)? else {
            return Ok(());
        };
        let Some(placement) = Placement::new(
            source.display_size(),
            &style,
            assembly.timeline.canvas,
            assembly.output,
        ) else {
            return Ok(());
        };
        let picture = self.develop(assembly, &source, placement.picture_size);
        let (picture, errors) = effects::apply(
            &mut self.passes,
            &mut self.luts,
            &mut assembly.encoder,
            picture,
            &clip.effects,
            &style,
            placement.pixels_per_unit,
        );
        let issues = errors.into_iter().map(|error| LayerIssue {
            clip: clip.id,
            error,
        });
        assembly.issues.extend(issues);
        self.passes.run(
            &mut assembly.encoder,
            Shader::Composite,
            canvas,
            Target::Keep,
            (&picture.texture, None),
            &placement.slots(style.opacity),
        );
        Ok(())
    }

    /// Применяет корректирующий слой к холсту и отдаёт новый холст. Непрозрачность слоя —
    /// сила эффекта: на половине видна середина между прежней картинкой и обработанной.
    fn adjust(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: wgpu::Texture,
        clip: &VisualClip,
    ) -> wgpu::Texture {
        let style = clip.style.visual_at(assembly.at);
        if style.opacity <= 0.0 {
            return canvas;
        }
        let untouched = Picture {
            texture: canvas.clone(),
            size: assembly.output,
        };
        // Размытие задано в пикселях проекта: в превью и в экспорте оно одинаковое.
        let pixels_per_unit =
            f64::from(assembly.output.width) / f64::from(assembly.timeline.canvas.width.max(1));
        let (changed, errors) = effects::apply(
            &mut self.passes,
            &mut self.luts,
            &mut assembly.encoder,
            untouched,
            &clip.effects,
            &style,
            pixels_per_unit,
        );
        let issues = errors.into_iter().map(|error| LayerIssue {
            clip: clip.id,
            error,
        });
        assembly.issues.extend(issues);
        if style.opacity >= 1.0 || changed.texture == canvas {
            return changed.texture;
        }
        let gpu = self.passes.gpu().clone();
        let mixed = create_target(&gpu, assembly.output, WORKING_FORMAT);
        let mut slots = EMPTY_SLOTS;
        slots[0] = [
            transition_number(TransitionKind::CrossDissolve),
            style.opacity as f32,
            1.0, // соотношение сторон: растворению оно не нужно
            0.0,
        ];
        self.passes.run(
            &mut assembly.encoder,
            Shader::Transition,
            &mixed,
            Target::Clear,
            (&canvas, Some(&changed.texture)),
            &slots,
        );
        mixed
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
                    assembly.surfaces.extend(picture.surface());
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
                open.picture = Some((decoded.serial, picture.clone()));
                picture
            }
        };
        Ok(Some((picture, decode_path)))
    }

    fn develop(
        &mut self,
        assembly: &mut Assembly<'_>,
        source: &SourcePicture,
        size: PixelSize,
    ) -> Picture {
        let texture = create_target(self.passes.gpu(), size, WORKING_FORMAT);
        self.passes.run(
            &mut assembly.encoder,
            Shader::Develop,
            &texture,
            Target::Clear,
            source.inputs(),
            &source.develop_slots(size),
        );
        Picture { texture, size }
    }

    /// Каждая сторона перехода рисуется на своём холсте, затем шейдер их смешивает.
    fn draw_transition(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: &wgpu::Texture,
        transition: &Transition,
        outgoing: &VisualClip,
        incoming: &VisualClip,
    ) {
        let gpu = self.passes.gpu().clone();
        let sides = [outgoing, incoming].map(|clip| {
            let side = create_target(&gpu, assembly.output, WORKING_FORMAT);
            clear(&mut assembly.encoder, &side);
            self.draw_clip(assembly, &side, clip);
            side
        });
        let mixed = create_target(&gpu, assembly.output, WORKING_FORMAT);
        let mut slots = EMPTY_SLOTS;
        slots[0] = [
            transition_number(transition.kind),
            transition_progress(transition, assembly.at),
            assembly.output.width as f32 / assembly.output.height.max(1) as f32,
            0.0,
        ];
        self.passes.run(
            &mut assembly.encoder,
            Shader::Transition,
            &mixed,
            Target::Clear,
            (&sides[0], Some(&sides[1])),
            &slots,
        );
        self.passes.run(
            &mut assembly.encoder,
            Shader::Composite,
            canvas,
            Target::Keep,
            (&mixed, None),
            &geometry::full_canvas_slots(),
        );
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

/// Пустой прозрачный холст: память новой текстуры сама по себе может быть любой.
fn clear(encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    // Проход без рисования: очистка происходит при его начале.
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("clear canvas"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        ..Default::default()
    }));
}
