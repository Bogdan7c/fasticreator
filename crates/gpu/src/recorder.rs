//! Запись команд. Вызывающий говорит, что рисовать и чем; порядок доступа к памяти
//! расставляется сам, поэтому забыть барьер нельзя.
use crate::{
    buffer::Buffer,
    device::Device,
    error::{GpuError, Result, Stage},
    pipeline::{CONSTANT_STAGES, Pipeline},
    queue::{Gpu, Resources, Submission, WindowSignals},
    reflection::ParameterSource,
    texture::{Origin, Region, Sampler, Texture, WHOLE},
    timing::Stopwatch,
};
use ash::vk;
use std::{any::Any, collections::HashMap, sync::Arc};

/// Буфер команд со своим запасом памяти: записи разных потоков не мешают друг другу.
/// Брошенная запись освобождается сама: видеокарта её не видела.
pub(crate) struct Commands {
    pool: vk::CommandPool,
    pub(crate) buffer: vk::CommandBuffer,
    device: Arc<Device>,
}

impl Commands {
    pub(crate) fn create(device: &Arc<Device>) -> Result<Self> {
        let info = vk::CommandPoolCreateInfo::default()
            .flags(vk::CommandPoolCreateFlags::TRANSIENT)
            .queue_family_index(device.family);
        // SAFETY: устройство живо; освобождает `destroy`.
        let pool = unsafe { device.raw.create_command_pool(&info, None) }.stage("запись команд")?;
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .command_buffer_count(1);
        // SAFETY: запас создан строкой выше.
        let buffers = unsafe { device.raw.allocate_command_buffers(&info) }.stage("запись команд");
        match buffers.map(|buffers| buffers.first().copied()) {
            Ok(Some(buffer)) => Ok(Self {
                pool,
                buffer,
                device: device.clone(),
            }),
            other => {
                // SAFETY: из запаса ничего не взято.
                unsafe { device.raw.destroy_command_pool(pool, None) };
                Err(other
                    .err()
                    .unwrap_or_else(|| GpuError::failed("запись команд", "пустой ответ")))
            }
        }
    }

    /// Очищает запись после того, как видеокарта её выполнила.
    pub(crate) fn reset(&self) -> Result<()> {
        // SAFETY: вызывающий убедился, что видеокарта закончила.
        unsafe {
            self.device
                .raw
                .reset_command_pool(self.pool, vk::CommandPoolResetFlags::empty())
        }
        .stage("запись команд")
    }
}

impl Drop for Commands {
    fn drop(&mut self) {
        // SAFETY: владелец отпускает запись, только когда видеокарта её закончила
        // или так и не получила.
        unsafe { self.device.raw.destroy_command_pool(self.pool, None) };
    }
}

/// Кто сейчас работает с текстурой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    /// Читает шейдер. В этом состоянии текстура лежит между записями.
    Sampled,
    /// В неё рисуют.
    Target,
    /// Её читает процессор. Бывает только в проверках, поэтому обычная сборка
    /// редактора это состояние не использует.
    #[cfg_attr(not(feature = "readback"), expect(dead_code))]
    CopyFrom,
    CopyTo,
    /// Отдана декодеру или кодеру.
    External,
    /// Отдана на показ.
    Shown,
}

impl Access {
    const fn layout(self) -> vk::ImageLayout {
        match self {
            Self::Sampled => vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            Self::Target => vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            Self::CopyFrom => vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            Self::CopyTo => vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            Self::External => vk::ImageLayout::GENERAL,
            Self::Shown => vk::ImageLayout::PRESENT_SRC_KHR,
        }
    }

    const fn stage(self) -> vk::PipelineStageFlags2 {
        match self {
            Self::Sampled => vk::PipelineStageFlags2::FRAGMENT_SHADER,
            Self::Target => vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            Self::CopyFrom | Self::CopyTo => vk::PipelineStageFlags2::COPY,
            // Дальше порядок держат сигналы и ожидание, а не этот барьер.
            Self::External | Self::Shown => vk::PipelineStageFlags2::NONE,
        }
    }

    fn access(self) -> vk::AccessFlags2 {
        match self {
            Self::Sampled => vk::AccessFlags2::SHADER_SAMPLED_READ,
            Self::Target => {
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE | vk::AccessFlags2::COLOR_ATTACHMENT_READ
            }
            Self::CopyFrom => vk::AccessFlags2::TRANSFER_READ,
            Self::CopyTo => vk::AccessFlags2::TRANSFER_WRITE,
            Self::External | Self::Shown => vk::AccessFlags2::NONE,
        }
    }

    /// Два чтения подряд друг другу не мешают; всё остальное требует барьера.
    const fn only_reads(self) -> bool {
        matches!(self, Self::Sampled | Self::CopyFrom)
    }
}

/// Что делать с прежним содержимым цели.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Load {
    /// Залить цветом: красный, зелёный, синий, прозрачность.
    Clear([f32; 4]),
    /// Рисовать поверх.
    Keep,
}

/// Прямоугольник, за который рисование не выходит, в пикселях цели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scissor {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Незаконченная запись. Если её бросить, видеокарта ничего не получит.
#[must_use = "без submit видеокарта ничего не нарисует"]
pub struct Recorder {
    /// `None` только после отправки.
    commands: Option<Commands>,
    /// Текстуры этой записи и их нынешнее состояние.
    touched: HashMap<vk::Image, (Texture, Access)>,
    resources: Resources,
    /// Только при включённом профайлере.
    stopwatch: Option<Stopwatch>,
    gpu: Gpu,
}

/// Начатый замер времени.
#[must_use = "замер надо закончить через end_span"]
pub struct OpenSpan(Option<u32>);

impl Recorder {
    pub(crate) fn begin(gpu: Gpu, commands: Commands) -> Result<Self> {
        let info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: буфер команд новый или очищен, пользуется им только эта запись.
        let begun = unsafe {
            gpu.device()
                .raw
                .begin_command_buffer(commands.buffer, &info)
        }
        .stage("запись команд");
        begun?;
        let stopwatch = gpu
            .is_profiling()
            .then(|| Stopwatch::start(gpu.device(), commands.buffer))
            .transpose()?;
        Ok(Self {
            commands: Some(commands),
            touched: HashMap::new(),
            resources: Vec::new(),
            stopwatch,
            gpu,
        })
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    fn buffer(&self) -> vk::CommandBuffer {
        self.commands
            .as_ref()
            .map_or(vk::CommandBuffer::null(), |commands| commands.buffer)
    }

    /// Держит `resource` до тех пор, пока видеокарта не выполнит запись.
    pub fn keep(&mut self, resource: impl Any + Send) {
        self.resources.push(Box::new(resource));
    }

    /// Начинает замер времени. Без профайлера не делает ничего.
    pub fn begin_span(&mut self, label: &str) -> OpenSpan {
        let buffer = self.buffer();
        OpenSpan(
            self.stopwatch
                .as_mut()
                .and_then(|stopwatch| stopwatch.begin(buffer, label)),
        )
    }

    pub fn end_span(&mut self, span: OpenSpan) {
        if let (Some(stopwatch), OpenSpan(Some(number))) = (&self.stopwatch, span) {
            stopwatch.end(self.buffer(), number);
        }
    }

    /// Готовит текстуры к проходу одним общим барьером.
    fn prepare(&mut self, wanted: &[(&Texture, Access)]) {
        let own = self.gpu.device().family;
        let mut barriers = Vec::with_capacity(wanted.len());
        for (texture, next) in wanted {
            let known = self
                .touched
                .get(&texture.image())
                .map(|(_, access)| *access);
            let previous = match known {
                Some(access) => Some(access),
                // Между записями свои текстуры лежат готовыми к чтению.
                None if texture.is_filled() => Some(Access::Sampled),
                None => None,
            };
            self.touched
                .insert(texture.image(), ((*texture).clone(), *next));
            if previous == Some(*next) && next.only_reads() {
                continue;
            }
            barriers.push(barrier(texture, previous, *next, own));
        }
        if barriers.is_empty() {
            return;
        }
        let info = vk::DependencyInfo::default().image_memory_barriers(&barriers);
        // SAFETY: запись открыта, а текстуры живут в `touched` до конца её выполнения.
        unsafe {
            self.gpu
                .device()
                .raw
                .cmd_pipeline_barrier2(self.buffer(), &info);
        }
    }

    /// Начинает рисование в `target`. `inputs` — все текстуры, которые прочтёт этот проход:
    /// внутри прохода менять их состояние уже нельзя.
    pub fn pass(&mut self, target: &Texture, load: Load, inputs: &[&Texture]) -> Pass<'_> {
        let mut wanted: Vec<_> = inputs
            .iter()
            .map(|texture| (*texture, Access::Sampled))
            .collect();
        wanted.push((target, Access::Target));
        self.prepare(&wanted);
        let (operation, color) = match load {
            Load::Clear(color) => (vk::AttachmentLoadOp::CLEAR, color),
            Load::Keep => (vk::AttachmentLoadOp::LOAD, [0.0; 4]),
        };
        let attachments = [vk::RenderingAttachmentInfo::default()
            .image_view(target.view())
            .image_layout(Access::Target.layout())
            .load_op(operation)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue { float32: color },
            })];
        let extent = target.size().extent();
        let info = vk::RenderingInfo::default()
            .render_area(extent.into())
            .layer_count(1)
            .color_attachments(&attachments);
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: extent.width as f32,
            height: extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let buffer = self.buffer();
        let device = &self.gpu.device().raw;
        // SAFETY: запись открыта, цель приведена в нужное состояние и живёт в `touched`.
        unsafe {
            device.cmd_begin_rendering(buffer, &info);
            device.cmd_set_viewport(buffer, 0, &[viewport]);
            device.cmd_set_scissor(buffer, 0, &[extent.into()]);
        }
        Pass {
            recorder: self,
            pipeline: None,
            limits: extent,
        }
    }

    /// Заливает текстуру цветом.
    pub fn clear(&mut self, target: &Texture, color: [f32; 4]) {
        // Проход без рисования: заливка происходит при его начале.
        drop(self.pass(target, Load::Clear(color), &[]));
    }

    /// Загружает пиксели процессора в прямоугольник `region`.
    pub fn upload(
        &mut self,
        texture: &Texture,
        region: Region,
        bytes: &[u8],
        stride: usize,
    ) -> Result<()> {
        let pixel = texture.format().bytes_per_pixel();
        let row = region.size.width as usize * pixel;
        let rows = region.size.height as usize;
        if row == 0 || rows == 0 {
            return Ok(());
        }
        let inside = region.x + region.size.width <= texture.width()
            && region.y + region.size.height <= texture.height();
        if !inside || stride < row || bytes.len() < stride * (rows - 1) + row {
            return Err(GpuError::failed(
                "загрузка картинки",
                format!("размер {region:?} не сходится с данными или с {texture:?}"),
            ));
        }
        // Строки складываются вплотную: пропусков источника видеокарта не видит.
        let packed: Vec<&[u8]> = bytes
            .chunks(stride)
            .take(rows)
            .map(|line| &line[..row])
            .collect();
        let source = Buffer::filled(self.gpu.device(), &packed)?;
        self.prepare(&[(texture, Access::CopyTo)]);
        let copies = [vk::BufferImageCopy::default()
            .image_subresource(LAYER)
            .image_offset(vk::Offset3D {
                x: region.x as i32,
                y: region.y as i32,
                z: 0,
            })
            .image_extent(region.size.extent().into())];
        // SAFETY: размеры проверены выше, буфер живёт в `resources` до конца выполнения.
        unsafe {
            self.gpu.device().raw.cmd_copy_buffer_to_image(
                self.buffer(),
                source.raw(),
                texture.image(),
                Access::CopyTo.layout(),
                &copies,
            );
        }
        self.keep(source);
        Ok(())
    }

    #[cfg(feature = "readback")]
    pub(crate) fn copy_to_buffer(&mut self, texture: &Texture, target: &Buffer) {
        self.prepare(&[(texture, Access::CopyFrom)]);
        let copies = [vk::BufferImageCopy::default()
            .image_subresource(LAYER)
            .image_extent(texture.size().extent().into())];
        let written = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        let to_processor = vk::DependencyInfo::default().memory_barriers(&written);
        let device = &self.gpu.device().raw;
        // SAFETY: буфер вмещает всю картинку, это обеспечивает вызывающий модуль.
        unsafe {
            device.cmd_copy_image_to_buffer(
                self.buffer(),
                texture.image(),
                Access::CopyFrom.layout(),
                target.raw(),
                &copies,
            );
            device.cmd_pipeline_barrier2(self.buffer(), &to_processor);
        }
        self.keep(target.clone());
    }

    /// Возвращает поверхность кодеру. После этого рисовать в неё нельзя.
    pub(crate) fn release_shared(&mut self, texture: &Texture) {
        self.prepare(&[(texture, Access::External)]);
    }

    /// Отправляет запись. Все текстуры после неё готовы к чтению шейдером.
    pub fn submit(self) -> Result<Submission> {
        self.finish(None)
    }

    pub(crate) fn submit_to_window(self, signals: WindowSignals) -> Result<Submission> {
        self.finish(Some(signals))
    }

    fn finish(mut self, window: Option<WindowSignals>) -> Result<Submission> {
        let resting: Vec<_> = self
            .touched
            .values()
            .filter_map(|(texture, access)| {
                let rest = match (texture.origin(), access) {
                    (_, Access::External) => return None,
                    (Origin::Window, _) => Access::Shown,
                    (Origin::Own | Origin::Shared, _) => Access::Sampled,
                };
                (rest != *access).then(|| (texture.clone(), rest))
            })
            .collect();
        let resting: Vec<_> = resting
            .iter()
            .map(|(texture, access)| (texture, *access))
            .collect();
        self.prepare(&resting);
        // SAFETY: запись открыта, и проходов внутри неё не осталось: `Pass` держит `&mut self`.
        unsafe { self.gpu.device().raw.end_command_buffer(self.buffer()) }
            .stage("запись команд")?;
        let Some(commands) = self.commands.take() else {
            return Err(GpuError::failed("запись команд", "запись уже отправлена"));
        };
        let touched = std::mem::take(&mut self.touched);
        let mut resources = std::mem::take(&mut self.resources);
        let textures: Vec<Texture> = touched
            .into_values()
            .map(|(texture, access)| {
                // Отданную чужим поверхность и показанный кадр снова начинаем с нуля.
                texture.set_filled(access == Access::Sampled);
                texture
            })
            .collect();
        resources.push(Box::new(textures));
        self.gpu
            .submit(commands, self.stopwatch.take(), resources, window)
    }
}

const LAYER: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: WHOLE.aspect_mask,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

/// Барьер между прежней работой с текстурой и новой. `None` — содержимого ещё нет.
fn barrier(
    texture: &Texture,
    previous: Option<Access>,
    next: Access,
    own_family: u32,
) -> vk::ImageMemoryBarrier2<'static> {
    let mut barrier = vk::ImageMemoryBarrier2::default()
        .image(texture.image())
        .subresource_range(WHOLE)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_stage_mask(next.stage())
        .dst_access_mask(next.access())
        .new_layout(next.layout());
    barrier = match (previous, texture.origin()) {
        (Some(previous), _) => barrier
            .src_stage_mask(previous.stage())
            .src_access_mask(previous.access())
            .old_layout(previous.layout()),
        // Официально забираем поверхность у FFmpeg: иначе её содержимое не определено.
        (None, Origin::Shared) => barrier
            .old_layout(Access::External.layout())
            .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
            .dst_queue_family_index(own_family),
        // Картинку окна освобождает сигнал, который отправка ждёт на этой же ступени.
        (None, Origin::Window) => barrier
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .old_layout(vk::ImageLayout::UNDEFINED),
        (None, Origin::Own) => barrier.old_layout(vk::ImageLayout::UNDEFINED),
    };
    if next == Access::External {
        barrier = barrier
            .src_queue_family_index(own_family)
            .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL);
    }
    barrier
}

/// Рисование в одну цель. Заканчивается, когда значение уничтожено.
pub struct Pass<'recorder> {
    recorder: &'recorder mut Recorder,
    pipeline: Option<Pipeline>,
    limits: vk::Extent2D,
}

impl Pass<'_> {
    fn device(&self) -> &Device {
        self.recorder.gpu.device()
    }

    pub fn set_pipeline(&mut self, pipeline: &Pipeline) {
        // SAFETY: запись открыта; конвейер живёт в `resources` до конца выполнения.
        unsafe {
            self.device().raw.cmd_bind_pipeline(
                self.recorder.buffer(),
                vk::PipelineBindPoint::GRAPHICS,
                pipeline.raw(),
            );
        }
        self.recorder.keep(pipeline.clone());
        self.pipeline = Some(pipeline.clone());
    }

    fn current(&self) -> Result<&Pipeline> {
        self.pipeline
            .as_ref()
            .ok_or_else(|| GpuError::failed("проход", "не выбран конвейер"))
    }

    /// Подключает текстуры по порядку их номеров в шейдере. Каждая должна быть среди `inputs`
    /// прохода.
    pub fn bind(&mut self, textures: &[&Texture], sampler: Sampler) -> Result<()> {
        let pipeline = self.current()?;
        if textures.len() != pipeline.interface().textures as usize {
            return Err(GpuError::failed("проход", "не то число текстур"));
        }
        let prepared = |texture: &&Texture| {
            matches!(
                self.recorder.touched.get(&texture.image()),
                Some((_, Access::Sampled))
            )
        };
        if !textures.iter().all(prepared) {
            return Err(GpuError::failed("проход", "текстура не объявлена входом"));
        }
        let images: Vec<_> = textures
            .iter()
            .map(|texture| {
                [vk::DescriptorImageInfo::default()
                    .image_view(texture.view())
                    .image_layout(Access::Sampled.layout())]
            })
            .collect();
        let sampler =
            [vk::DescriptorImageInfo::default().sampler(self.recorder.gpu.sampler(sampler)?)];
        let mut writes: Vec<_> = (0u32..)
            .zip(&images)
            .map(|(binding, image)| {
                vk::WriteDescriptorSet::default()
                    .dst_binding(binding)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(image)
            })
            .collect();
        writes.push(
            vk::WriteDescriptorSet::default()
                .dst_binding(pipeline.interface().textures)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(&sampler),
        );
        // SAFETY: набор входов совпадает с описанием конвейера, текстуры живут в `touched`.
        unsafe {
            self.device().push_descriptor.cmd_push_descriptor_set(
                self.recorder.buffer(),
                vk::PipelineBindPoint::GRAPHICS,
                pipeline.layout(),
                0,
                &writes,
            );
        }
        Ok(())
    }

    /// Параметры шейдера целиком. Куда их положить — в команду или в буфер, — решает
    /// описание самого шейдера.
    pub fn set_parameters(&mut self, bytes: &[u8]) -> Result<()> {
        let pipeline = self.current()?;
        let interface = pipeline.interface();
        if bytes.len() != interface.parameter_bytes as usize {
            return Err(GpuError::failed("проход", "не тот размер параметров"));
        }
        if bytes.is_empty() {
            return Ok(());
        }
        if interface.source == ParameterSource::Buffer {
            return self.bind_parameters(bytes);
        }
        // SAFETY: размер совпадает с описанием конвейера.
        unsafe {
            self.device().raw.cmd_push_constants(
                self.recorder.buffer(),
                pipeline.layout(),
                CONSTANT_STAGES,
                0,
                bytes,
            );
        }
        Ok(())
    }

    fn bind_parameters(&mut self, bytes: &[u8]) -> Result<()> {
        let pipeline = self.current()?;
        let buffer = Buffer::filled(self.recorder.gpu.device(), &[bytes])?;
        let whole = [vk::DescriptorBufferInfo::default()
            .buffer(buffer.raw())
            .range(vk::WHOLE_SIZE)];
        let writes = [vk::WriteDescriptorSet::default()
            .dst_binding(pipeline.interface().textures + 1)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&whole)];
        // SAFETY: вход описан в конвейере, буфер живёт в `resources` до конца выполнения.
        // Остальные входы, записанные раньше, эта команда не трогает.
        unsafe {
            self.device().push_descriptor.cmd_push_descriptor_set(
                self.recorder.buffer(),
                vk::PipelineBindPoint::GRAPHICS,
                pipeline.layout(),
                0,
                &writes,
            );
        }
        self.recorder.keep(buffer);
        Ok(())
    }

    /// Ограничивает рисование. Выход за край цели отрезается.
    pub fn set_scissor(&mut self, area: Scissor) {
        let x = area.x.min(self.limits.width);
        let y = area.y.min(self.limits.height);
        let rect = vk::Rect2D {
            offset: vk::Offset2D {
                x: x as i32,
                y: y as i32,
            },
            extent: vk::Extent2D {
                width: area.width.min(self.limits.width - x),
                height: area.height.min(self.limits.height - y),
            },
        };
        // SAFETY: запись открыта, прямоугольник лежит внутри цели.
        unsafe {
            self.device()
                .raw
                .cmd_set_scissor(self.recorder.buffer(), 0, &[rect]);
        }
    }

    /// Подключает вершины с начала `buffer` и 32-битные индексы с байта `indices_at`.
    pub fn set_geometry(&mut self, buffer: &Buffer, indices_at: u64) {
        let device = &self.device().raw;
        // SAFETY: буфер живёт в `resources` до конца выполнения.
        unsafe {
            device.cmd_bind_vertex_buffers(self.recorder.buffer(), 0, &[buffer.raw()], &[0]);
            device.cmd_bind_index_buffer(
                self.recorder.buffer(),
                buffer.raw(),
                indices_at,
                vk::IndexType::UINT32,
            );
        }
        self.recorder.keep(buffer.clone());
    }

    /// Рисует вершины, которые шейдер вычисляет сам.
    pub fn draw(&mut self, vertices: u32) {
        // SAFETY: запись открыта, конвейер и входы подключены.
        unsafe {
            self.device()
                .raw
                .cmd_draw(self.recorder.buffer(), vertices, 1, 0, 0);
        }
    }

    /// Рисует индексы `indices`; к каждому прибавляется `first_vertex`.
    pub fn draw_indexed(&mut self, indices: std::ops::Range<u32>, first_vertex: i32) {
        // SAFETY: то же; пределы индексов обеспечивает тот, кто собрал буфер.
        unsafe {
            self.device().raw.cmd_draw_indexed(
                self.recorder.buffer(),
                indices.len() as u32,
                1,
                indices.start,
                first_vertex,
                0,
            );
        }
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        // SAFETY: проход открыт в `Recorder::pass` и закрывается ровно один раз.
        unsafe {
            self.device().raw.cmd_end_rendering(self.recorder.buffer());
        }
    }
}
