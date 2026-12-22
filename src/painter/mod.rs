//! Рисование интерфейса egui видеокартой.
//!
//! egui отдаёт готовые треугольники и изменения своих текстур. Здесь они превращаются в один
//! проход: шрифты, значки и кадры видео рисуются одинаково, кадры при этом не копируются.
use egui::{
    ClippedPrimitive, ImageData, TextureFilter, TextureId, TextureOptions, TextureWrapMode,
    TexturesDelta,
    epaint::{ImageDelta, Mesh, Primitive, Vertex},
};
use gpu::{
    Blend, Buffer, Filter, Format, Gpu, GpuError, Load, Pipeline, PipelineSpec, Purpose, Recorder,
    Region, Result, Sampler, Scissor, Size, Texture, Topology, VertexAttribute, VertexFormat,
    VertexLayout, Wrap,
};
use std::collections::HashMap;

/// Вершина egui: место, точка текстуры и цвет.
const VERTICES: VertexLayout<'static> = VertexLayout {
    stride: size_of::<Vertex>() as u32,
    attributes: &[
        VertexAttribute {
            offset: std::mem::offset_of!(Vertex, pos) as u32,
            format: VertexFormat::Float2,
        },
        VertexAttribute {
            offset: std::mem::offset_of!(Vertex, uv) as u32,
            format: VertexFormat::Float2,
        },
        VertexAttribute {
            offset: std::mem::offset_of!(Vertex, color) as u32,
            format: VertexFormat::Uint,
        },
    ],
};

/// Для кого рисуем.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finish {
    /// Окно: плавные переходы цвета без полос.
    Screen,
    /// Снимки проверок: одинаковые пиксели на любой видеокарте.
    #[cfg(test)]
    Repeatable,
}

/// Параметры шейдера; поля и порядок как в `interface.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    screen: [f32; 2],
    dithering: u32,
    manual_filtering: u32,
}

/// Экран, на который ложится интерфейс.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    pub(crate) pixels: Size,
    pub(crate) pixels_per_point: f32,
}

struct PaintTexture {
    texture: Texture,
    sampler: Sampler,
}

/// Треугольники кадра в видеопамяти. Готовятся заранее: нехватка памяти выясняется до того,
/// как занята картинка окна.
pub(crate) struct Geometry {
    /// `None`, когда рисовать нечего.
    buffer: Option<Buffer>,
    /// Где в буфере начинаются индексы.
    indices_at: u64,
}

pub(crate) struct Painter {
    gpu: Gpu,
    pipeline: Pipeline,
    finish: Finish,
    textures: HashMap<TextureId, PaintTexture>,
    /// Номер для следующей текстуры движка.
    next_native: u64,
}

impl Painter {
    pub(crate) fn new(gpu: Gpu, target: Format, finish: Finish) -> Result<Self> {
        let pipeline = gpu.create_pipeline(&PipelineSpec {
            label: "interface.wgsl",
            wgsl: include_str!("interface.wgsl"),
            vertex_entry: "corner",
            fragment_entry: "fill",
            vertices: Some(VERTICES),
            topology: Topology::Triangles,
            blend: Blend::Interface,
            target,
        })?;
        Ok(Self {
            gpu,
            pipeline,
            finish,
            textures: HashMap::new(),
            next_native: 0,
        })
    }

    /// Делает текстуру движка видимой интерфейсу под новым номером.
    pub(crate) fn register(&mut self, texture: Texture) -> TextureId {
        let id = TextureId::User(self.next_native);
        self.next_native += 1;
        let sampler = Sampler::LINEAR;
        self.textures.insert(id, PaintTexture { texture, sampler });
        id
    }

    /// Забывает текстуру. Кадр, который её ещё рисует, держит её сам.
    pub(crate) fn free(&mut self, id: TextureId) {
        self.textures.remove(&id);
    }

    /// Загружает новые и изменённые текстуры egui. Второй раз egui их не пришлёт, поэтому
    /// вызывать надо для каждого кадра, даже если показать его не выйдет.
    pub(crate) fn upload(&mut self, delta: &TexturesDelta) -> Result<()> {
        if delta.set.is_empty() {
            return Ok(());
        }
        let mut recorder = self.gpu.recorder()?;
        for (id, changes) in &delta.set {
            for change in changes {
                self.upload_one(&mut recorder, *id, change)?;
            }
        }
        recorder.submit().map(|_| ())
    }

    fn upload_one(
        &mut self,
        recorder: &mut Recorder,
        id: TextureId,
        change: &ImageDelta,
    ) -> Result<()> {
        let ImageData::Color(image) = &change.image;
        let size = Size::new(image.width() as u32, image.height() as u32);
        let sampler = sampler(change.options);
        let (texture, x, y) = match change.pos {
            // Меняется кусок: обычно это новые буквы в общей картинке шрифта.
            Some([x, y]) => {
                let known = self.textures.get(&id).ok_or_else(|| GpuError::Failed {
                    stage: "текстура интерфейса",
                    reason: format!("egui меняет часть незнакомой текстуры {id:?}"),
                })?;
                (known.texture.clone(), x as u32, y as u32)
            }
            None => {
                let created = self
                    .gpu
                    .create_texture(Purpose::Interface, size, Format::Rgba8)?;
                (created, 0, 0)
            }
        };
        let stride = image.width() * Format::Rgba8.bytes_per_pixel();
        let pixels = bytemuck::cast_slice(&image.pixels);
        recorder.upload(&texture, Region { x, y, size }, pixels, stride)?;
        self.textures.insert(id, PaintTexture { texture, sampler });
        Ok(())
    }

    /// Складывает треугольники кадра в один буфер: сначала все вершины, затем все индексы.
    pub(crate) fn prepare(&self, jobs: &[ClippedPrimitive]) -> Result<Geometry> {
        let vertices = meshes(jobs).map(|(_, mesh)| bytemuck::cast_slice(&mesh.vertices));
        let indices = meshes(jobs).map(|(_, mesh)| bytemuck::cast_slice(&mesh.indices));
        let mut parts: Vec<&[u8]> = vertices.collect();
        let indices_at = parts.iter().map(|part| part.len() as u64).sum();
        parts.extend(indices);
        let buffer = if parts.iter().all(|part| part.is_empty()) {
            None
        } else {
            Some(self.gpu.create_geometry(&parts)?)
        };
        Ok(Geometry { buffer, indices_at })
    }

    /// Рисует кадр интерфейса в `target`, залив его сначала цветом `background`.
    /// `geometry` приготовлена из этих же `jobs`.
    pub(crate) fn paint(
        &self,
        recorder: &mut Recorder,
        target: &Texture,
        background: [f32; 4],
        jobs: &[ClippedPrimitive],
        geometry: &Geometry,
        screen: Screen,
    ) -> Result<()> {
        let mut inputs: Vec<&Texture> = Vec::new();
        for (_, mesh) in meshes(jobs) {
            // Номера повторяются почти всегда: шрифт и значки лежат в одной текстуре.
            if let Some(known) = self.textures.get(&mesh.texture_id)
                && !inputs.contains(&&known.texture)
            {
                inputs.push(&known.texture);
            }
        }
        let mut pass = recorder.pass(target, Load::Clear(background), &inputs);
        let Some(buffer) = &geometry.buffer else {
            return Ok(());
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_geometry(buffer, geometry.indices_at);
        pass.set_parameters(bytemuck::bytes_of(&self.params(screen)))?;
        let mut bound = None;
        let (mut first_index, mut first_vertex) = (0u32, 0i32);
        for (job, mesh) in meshes(jobs) {
            let indices = first_index..first_index + mesh.indices.len() as u32;
            let base = first_vertex;
            first_index = indices.end;
            first_vertex += mesh.vertices.len() as i32;
            let area = scissor(job.clip_rect, screen);
            if area.width == 0 || area.height == 0 || indices.is_empty() {
                continue;
            }
            let Some(known) = self.textures.get(&mesh.texture_id) else {
                // Одна пропавшая картинка не повод ронять окно, но молчать о ней нельзя.
                eprintln!("Интерфейс рисует забытую текстуру {:?}", mesh.texture_id);
                continue;
            };
            if bound != Some(mesh.texture_id) {
                pass.bind(&[&known.texture], known.sampler)?;
                bound = Some(mesh.texture_id);
            }
            pass.set_scissor(area);
            pass.draw_indexed(indices, base);
        }
        Ok(())
    }

    fn params(&self, screen: Screen) -> Params {
        let points = |pixels: u32| pixels as f32 / screen.pixels_per_point;
        let on_screen = self.finish == Finish::Screen;
        Params {
            screen: [points(screen.pixels.width), points(screen.pixels.height)],
            dithering: u32::from(on_screen),
            manual_filtering: u32::from(!on_screen),
        }
    }
}

/// Сетки кадра по порядку. Своих проходов внутри интерфейса редактор не заводит, поэтому
/// других видов рисования в кадре нет.
fn meshes(jobs: &[ClippedPrimitive]) -> impl Iterator<Item = (&ClippedPrimitive, &Mesh)> {
    jobs.iter().filter_map(|job| match &job.primitive {
        Primitive::Mesh(mesh) => Some((job, mesh)),
        Primitive::Callback(_) => None,
    })
}

/// Область рисования в пикселях, обрезанная краями экрана. Округление то же, что у egui:
/// от него зависит, на каком пикселе кончится панель.
fn scissor(clip: egui::Rect, screen: Screen) -> Scissor {
    // Отрицательное число при переводе становится нулём, а не заворачивается.
    let pixel = |points: f32| (points * screen.pixels_per_point).round() as u32;
    let (width, height) = (screen.pixels.width, screen.pixels.height);
    let (left, top) = (pixel(clip.min.x).min(width), pixel(clip.min.y).min(height));
    let right = pixel(clip.max.x).clamp(left, width);
    let bottom = pixel(clip.max.y).clamp(top, height);
    Scissor {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

fn sampler(options: TextureOptions) -> Sampler {
    let filter = |filter| match filter {
        TextureFilter::Nearest => Filter::Nearest,
        TextureFilter::Linear => Filter::Linear,
    };
    Sampler {
        magnify: filter(options.magnification),
        minify: filter(options.minification),
        wrap: match options.wrap_mode {
            TextureWrapMode::ClampToEdge => Wrap::Clamp,
            TextureWrapMode::Repeat => Wrap::Repeat,
            TextureWrapMode::MirroredRepeat => Wrap::Mirror,
        },
    }
}

#[cfg(test)]
pub(crate) mod snapshots;
#[cfg(test)]
mod tests;
