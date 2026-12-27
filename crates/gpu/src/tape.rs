//! Общая часть любой записи: буфер команд, удержание ресурсов, порядок доступа к буферам
//! и вычисления. Рисование ([`crate::Recorder`]) и чистые вычисления
//! ([`crate::Computation`]) добавляют к ней своё.
use crate::{
    buffer::Buffer,
    compute::{BufferUse, Dispatch},
    device::Device,
    draft::Step,
    error::{GpuError, Result, Stage},
    journal,
    lane::Lane,
    memory::Purpose,
    queue::{Departure, Gpu, Resources, Submission, WindowSignals},
    stopwatch::{Listeners, Stopwatch},
    transfers::{Transfer, TransferDirection, TransferReason},
};
use ash::vk;
use std::{any::Any, collections::HashMap, sync::Arc};

/// Буфер команд со своим запасом памяти: записи разных потоков не мешают друг другу.
/// Брошенная запись освобождается сама: видеокарта её не видела.
pub(crate) struct Commands {
    pool: vk::CommandPool,
    pub(crate) buffer: vk::CommandBuffer,
    /// Буфер команд годится только для очереди, под которую заведён.
    pub(crate) lane: Lane,
    device: Arc<Device>,
}

impl Commands {
    pub(crate) fn create(device: &Arc<Device>, lane: Lane) -> Result<Self> {
        let info = vk::CommandPoolCreateInfo::default()
            .flags(vk::CommandPoolCreateFlags::TRANSIENT)
            .queue_family_index(device.queues.of(lane).family);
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
                lane,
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

/// Ступени рисования, которым виден буфер.
const DRAWING: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::from_raw(
    vk::PipelineStageFlags2::VERTEX_SHADER.as_raw()
        | vk::PipelineStageFlags2::FRAGMENT_SHADER.as_raw(),
);

/// Что одна команда делает с буфером.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    ShaderReads,
    ShaderWrites,
    /// Читает рисование: из буфера расставляют копии и точки.
    DrawReads,
    CopyFrom,
    CopyTo,
}

impl Access {
    pub(crate) const fn only_reads(self) -> bool {
        matches!(self, Self::ShaderReads | Self::DrawReads | Self::CopyFrom)
    }
}

/// Кто сейчас работает с памятью буфера. Обращений бывает несколько сразу: разные места одной памяти или одно место,
/// которое читают и шейдер, и копия. Барьер обязан назвать их все.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Uses {
    stages: vk::PipelineStageFlags2,
    accesses: vk::AccessFlags2,
}

impl From<Access> for Uses {
    fn from(access: Access) -> Self {
        use vk::{AccessFlags2 as Kind, PipelineStageFlags2 as Stage};
        // Заливка нулями и копирование — разные ступени, но обе относятся к пересылке.
        let (stages, accesses) = match access {
            Access::ShaderReads => (Stage::COMPUTE_SHADER, Kind::SHADER_STORAGE_READ),
            // Запись шейдера включает и его чтение.
            Access::ShaderWrites => (
                Stage::COMPUTE_SHADER,
                Kind::SHADER_STORAGE_READ | Kind::SHADER_STORAGE_WRITE,
            ),
            Access::DrawReads => (DRAWING, Kind::SHADER_STORAGE_READ),
            Access::CopyFrom => (Stage::ALL_TRANSFER, Kind::TRANSFER_READ),
            Access::CopyTo => (Stage::ALL_TRANSFER, Kind::TRANSFER_WRITE),
        };
        Self { stages, accesses }
    }
}

impl Uses {
    fn only_read(self) -> bool {
        let writes = vk::AccessFlags2::SHADER_STORAGE_WRITE | vk::AccessFlags2::TRANSFER_WRITE;
        !self.accesses.intersects(writes)
    }

    fn joined(self, other: Self) -> Self {
        Self {
            stages: self.stages | other.stages,
            accesses: self.accesses | other.accesses,
        }
    }
}

impl From<BufferUse> for Access {
    fn from(usage: BufferUse) -> Self {
        match usage {
            BufferUse::Reads => Self::ShaderReads,
            BufferUse::Writes => Self::ShaderWrites,
        }
    }
}

/// Какие буферы трогает вычисление. Отказ, если шейдер ждёт других входов или читает место, в которое сам же пишет.
pub(crate) fn buffers_of<'a>(work: &Dispatch<'a>) -> Result<Vec<(&'a Buffer, Access)>> {
    let interface = work.pipeline.interface();
    let fits = work.textures.len() == interface.textures as usize
        && work.buffers.len() == interface.buffers.len()
        && work.parameters.len() == interface.parameter_bytes as usize;
    if !fits {
        return Err(GpuError::failed(
            "вычисление",
            format!(
                "{}: шейдер ждёт {interface:?}, а получил текстур {}, буферов {}, байтов {}",
                work.pipeline.label(),
                work.textures.len(),
                work.buffers.len(),
                work.parameters.len()
            ),
        ));
    }
    let accesses = interface.buffers.iter().map(|usage| Access::from(*usage));
    let wanted: Vec<_> = work.buffers.iter().copied().zip(accesses).collect();
    // Одно место на вход и на выход сразу: порядок внутри вычисления не определён.
    let clash = wanted.iter().enumerate().any(|(index, (buffer, access))| {
        wanted[..index].iter().any(|(other, usage)| {
            other.overlaps(buffer) && !(access.only_reads() && usage.only_reads())
        })
    });
    if clash {
        return Err(GpuError::failed(
            "вычисление",
            format!(
                "{}: вход и выход — одно место буфера",
                work.pipeline.label()
            ),
        ));
    }
    Ok(wanted)
}

/// Отказывает копии, которая не помещается или ложится сама на себя.
pub(crate) fn check_copy(from: Slice<'_>, to: Slice<'_>, bytes: u64) -> Result<()> {
    let within = from.buffer.raw() == to.buffer.raw();
    let inside = from.offset + bytes <= from.buffer.size() && to.offset + bytes <= to.buffer.size();
    let overlaps = within && from.place().abs_diff(to.place()) < bytes;
    if inside && !overlaps {
        return Ok(());
    }
    Err(GpuError::failed(
        "копирование",
        format!("{bytes} байт не помещаются или ложатся сами на себя"),
    ))
}

/// Начатый замер времени.
#[must_use = "замер надо закончить через end_span"]
pub struct OpenSpan(Option<u32>);

/// Незаконченная запись. Если её бросить, видеокарта ничего не получит.
pub(crate) struct Tape {
    /// `None` только после отправки.
    commands: Option<Commands>,
    /// Буферы этой записи и последняя работа с каждым.
    buffers: HashMap<vk::Buffer, (Buffer, Uses)>,
    resources: Resources,
    /// Чью работу надо дождаться до начала этой.
    after: Vec<Submission>,
    /// Только когда замеры кому-то нужны.
    stopwatch: Option<Stopwatch>,
    /// Места, которые процессор трогает сам.
    exchanged: Vec<Buffer>,
    transfers: Vec<Transfer>,
    gpu: Gpu,
}

impl Tape {
    pub(crate) fn begin(gpu: Gpu, commands: Commands) -> Result<Self> {
        let info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: буфер команд новый или очищен, пользуется им только эта запись.
        unsafe {
            gpu.device()
                .raw
                .begin_command_buffer(commands.buffer, &info)
        }
        .stage("запись команд")?;
        let listeners = Listeners {
            audience: gpu.profiler().audience(commands.lane),
            is_journaled: journal::measures(commands.lane),
        };
        let stopwatch = (listeners.audience.is_some() || listeners.is_journaled)
            .then(|| {
                Stopwatch::start(
                    gpu.device(),
                    gpu.mark_shelf(),
                    commands.lane,
                    commands.buffer,
                    listeners,
                )
            })
            .transpose()?;
        Ok(Self {
            commands: Some(commands),
            buffers: HashMap::new(),
            resources: Vec::new(),
            after: Vec::new(),
            stopwatch,
            exchanged: Vec::new(),
            transfers: Vec::new(),
            gpu,
        })
    }

    pub(crate) fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub(crate) fn commands(&self) -> vk::CommandBuffer {
        self.commands
            .as_ref()
            .map_or(vk::CommandBuffer::null(), |commands| commands.buffer)
    }

    pub(crate) fn keep(&mut self, resource: impl Any + Send) {
        self.resources.push(Box::new(resource));
    }

    pub(crate) fn after(&mut self, submission: Submission) {
        self.after.push(submission);
    }

    pub(crate) fn begin_span(&mut self, label: &str) -> OpenSpan {
        let buffer = self.commands();
        OpenSpan(
            self.stopwatch
                .as_mut()
                .and_then(|stopwatch| stopwatch.begin(buffer, label)),
        )
    }

    pub(crate) fn end_span(&mut self, span: OpenSpan) {
        let buffer = self.commands();
        if let (Some(stopwatch), OpenSpan(Some(number))) = (&mut self.stopwatch, span) {
            stopwatch.end(buffer, number);
        }
    }

    /// Записывает в учёт копию, которую сделает эта запись.
    pub(crate) fn note_copy(
        &mut self,
        direction: TransferDirection,
        reason: TransferReason,
        bytes: u64,
    ) {
        self.transfers.push(Transfer {
            direction,
            reason,
            bytes,
        });
    }

    /// Помнит место, которое процессор трогает сам: от отправки до конца записи оно занято.
    pub(crate) fn occupy(&mut self, buffer: &Buffer) {
        if buffer.card_uses().is_some() && !self.exchanged.contains(buffer) {
            self.exchanged.push(buffer.clone());
        }
    }

    /// Ставит работу с буферами после прежней работы с ними же.
    fn prepare(&mut self, wanted: &[(&Buffer, Access)]) {
        let can_draw = self
            .commands
            .as_ref()
            .is_some_and(|commands| self.gpu.device().queues.can_draw(commands.lane));
        let drawing = if can_draw {
            DRAWING
        } else {
            vk::PipelineStageFlags2::NONE
        };
        // Барьер ставится на всю память: порядок между её местами по отдельности не ведётся.
        let mut memories: Vec<(&Buffer, Uses)> = Vec::with_capacity(wanted.len());
        for (buffer, access) in wanted {
            self.occupy(buffer);
            let next = Uses::from(*access);
            let same = |(known, _): &&mut (&Buffer, Uses)| known.raw() == buffer.raw();
            match memories.iter_mut().find(same) {
                Some((_, uses)) => *uses = uses.joined(next),
                None => memories.push((*buffer, next)),
            }
        }
        let mut barriers = Vec::with_capacity(memories.len());
        for (buffer, next) in memories {
            let known = self
                .buffers
                .insert(buffer.raw(), (buffer.clone(), next))
                .map(|(_, uses)| uses);
            if known == Some(next) && next.only_read() {
                continue;
            }
            // Впервые встреченный буфер могла писать или ещё рисовать прошлая запись той же очереди. Вычислительная
            // очередь рисовать не умеет: на ней ступеней рисования нет, и называть их нельзя. Работу чужой очереди
            // ждут сигналом, а не этим барьером.
            let (stage, access) = known.map_or(
                (
                    vk::PipelineStageFlags2::COMPUTE_SHADER
                        | vk::PipelineStageFlags2::ALL_TRANSFER
                        | drawing,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE | vk::AccessFlags2::TRANSFER_WRITE,
                ),
                |previous| (previous.stages, previous.accesses),
            );
            barriers.push(
                vk::BufferMemoryBarrier2::default()
                    .buffer(buffer.raw())
                    .size(vk::WHOLE_SIZE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .src_stage_mask(stage)
                    .src_access_mask(access)
                    .dst_stage_mask(next.stages)
                    .dst_access_mask(next.accesses),
            );
        }
        if barriers.is_empty() {
            return;
        }
        let info = vk::DependencyInfo::default().buffer_memory_barriers(&barriers);
        // SAFETY: запись открыта, буферы живут в `buffers` до конца её выполнения.
        unsafe {
            self.gpu
                .device()
                .raw
                .cmd_pipeline_barrier2(self.commands(), &info);
        }
    }

    /// Готовит буфер к копированию в текстуру.
    pub(crate) fn prepare_copy_from(&mut self, buffer: &Buffer) {
        self.prepare(&[(buffer, Access::CopyFrom)]);
    }

    /// Готовит буферы к чтению из рисования. Внутри начатого прохода это делать уже нельзя.
    pub(crate) fn prepare_draw(&mut self, buffers: &[&Buffer]) {
        let wanted: Vec<_> = buffers
            .iter()
            .map(|buffer| (*buffer, Access::DrawReads))
            .collect();
        self.prepare(&wanted);
    }

    /// Готова ли память буфера к чтению из рисования. Барьер ставится на всю память, поэтому годится любое место
    /// в ней, а не только то, которое готовили.
    pub(crate) fn is_ready_to_draw(&self, buffer: &Buffer) -> bool {
        self.buffers
            .get(&buffer.raw())
            .is_some_and(|(_, uses)| *uses == Uses::from(Access::DrawReads))
    }

    /// Записывает вычисление. Текстуры к этому моменту уже готовы к чтению.
    pub(crate) fn dispatch(&mut self, work: &Dispatch<'_>) -> Result<()> {
        let wanted = buffers_of(work)?;
        self.prepare(&wanted);
        self.launch(work);
        Ok(())
    }

    /// Запускает вычисление, входы которого проверены и готовы.
    fn launch(&mut self, work: &Dispatch<'_>) {
        self.bind(work);
        let [x, y, z] = work.groups;
        // SAFETY: конвейер и входы записаны строкой выше и живут до конца выполнения.
        unsafe { self.gpu.device().raw.cmd_dispatch(self.commands(), x, y, z) };
        self.keep(work.pipeline.clone());
    }

    /// Записывает шаги черновиков, которые друг друга не ждут: буферы готовятся всем сразу.
    pub(crate) fn run_together(&mut self, steps: &[Step]) {
        let wanted: Vec<_> = steps.iter().flat_map(Step::buffers).collect();
        self.prepare(&wanted);
        for step in steps {
            match step {
                Step::Dispatch {
                    pipeline,
                    buffers,
                    parameters,
                    groups,
                } => {
                    let buffers: Vec<&Buffer> = buffers.iter().collect();
                    let span = self.begin_span(pipeline.label());
                    self.launch(&Dispatch {
                        pipeline,
                        textures: &[],
                        buffers: &buffers,
                        parameters,
                        groups: *groups,
                    });
                    self.end_span(span);
                }
                Step::Copy { from, to, bytes } => {
                    let [from, to] = [from, to].map(|(buffer, offset)| Slice {
                        buffer,
                        offset: *offset,
                    });
                    self.write_copy(from, to, *bytes);
                }
                Step::Clear(buffer) => self.write_zeros(buffer),
            }
        }
    }

    fn bind(&self, work: &Dispatch<'_>) {
        let images: Vec<_> = work
            .textures
            .iter()
            .map(|texture| {
                [vk::DescriptorImageInfo::default()
                    .image_view(texture.view())
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)]
            })
            .collect();
        let ranges: Vec<_> = work
            .buffers
            .iter()
            .map(|buffer| {
                [vk::DescriptorBufferInfo::default()
                    .buffer(buffer.raw())
                    .offset(buffer.offset())
                    .range(buffer.size())]
            })
            .collect();
        let textures = images.iter().map(|image| {
            vk::WriteDescriptorSet::default()
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(image)
        });
        let buffers = ranges.iter().map(|range| {
            vk::WriteDescriptorSet::default()
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(range)
        });
        let writes: Vec<_> = (0u32..)
            .zip(textures.chain(buffers))
            .map(|(number, write)| write.dst_binding(number))
            .collect();
        let device = self.gpu.device();
        let point = vk::PipelineBindPoint::COMPUTE;
        let layout = work.pipeline.layout();
        // SAFETY: число и вид входов сверены с шейдером, запись открыта.
        unsafe {
            device
                .raw
                .cmd_bind_pipeline(self.commands(), point, work.pipeline.raw());
            if !writes.is_empty() {
                device.push_descriptor.cmd_push_descriptor_set(
                    self.commands(),
                    point,
                    layout,
                    0,
                    &writes,
                );
            }
            if !work.parameters.is_empty() {
                device.raw.cmd_push_constants(
                    self.commands(),
                    layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    work.parameters,
                );
            }
        }
    }

    /// Копирует байты из буфера в другой буфер или в другую часть того же.
    pub(crate) fn copy(&mut self, from: Slice<'_>, to: Slice<'_>, bytes: u64) -> Result<()> {
        check_copy(from, to, bytes)?;
        if bytes > 0 {
            self.prepare(&[(from.buffer, Access::CopyFrom), (to.buffer, Access::CopyTo)]);
            self.write_copy(from, to, bytes);
        }
        Ok(())
    }

    /// Записывает копию, границы которой проверены, а буферы готовы.
    fn write_copy(&mut self, from: Slice<'_>, to: Slice<'_>, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let regions = [vk::BufferCopy::default()
            .src_offset(from.place())
            .dst_offset(to.place())
            .size(bytes)];
        // SAFETY: границы проверены вызывающим, буферы живут в `buffers`.
        unsafe {
            self.gpu.device().raw.cmd_copy_buffer(
                self.commands(),
                from.buffer.raw(),
                to.buffer.raw(),
                &regions,
            );
        }
        // Промежуточный буфер о причине не говорит: её знает другой конец пути.
        let purpose = match to.buffer.purpose() {
            Purpose::Transfer => from.buffer.purpose(),
            purpose => purpose,
        };
        self.note_copy(
            TransferDirection::WithinCard,
            TransferReason::Resource(purpose),
            bytes,
        );
    }

    /// Заполняет буфер нулями.
    pub(crate) fn clear(&mut self, buffer: &Buffer) {
        self.prepare(&[(buffer, Access::CopyTo)]);
        self.write_zeros(buffer);
    }

    /// Записывает заливку буфера, который к ней готов.
    fn write_zeros(&self, buffer: &Buffer) {
        // SAFETY: буфер живёт в `buffers`, начало и размер всегда кратны четырём.
        unsafe {
            self.gpu.device().raw.cmd_fill_buffer(
                self.commands(),
                buffer.raw(),
                buffer.offset(),
                buffer.size(),
                0, // чем заполнять
            );
        }
    }

    /// Готовит скопированное к чтению процессором.
    pub(crate) fn show_to_processor(&mut self) {
        let written = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        let info = vk::DependencyInfo::default().memory_barriers(&written);
        // SAFETY: запись открыта.
        unsafe {
            self.gpu
                .device()
                .raw
                .cmd_pipeline_barrier2(self.commands(), &info);
        }
    }

    /// Показывает процессору всё, что эта запись написала в открытую ему память. Без этого после ожидания он вправе
    /// увидеть прежние числа.
    fn show_outputs(&mut self) {
        let written: Vec<_> = self
            .buffers
            .values()
            .filter(|(buffer, _)| buffer.is_read_by_processor())
            .map(|(buffer, _)| {
                vk::BufferMemoryBarrier2::default()
                    .buffer(buffer.raw())
                    .size(vk::WHOLE_SIZE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .src_stage_mask(
                        vk::PipelineStageFlags2::COMPUTE_SHADER
                            | vk::PipelineStageFlags2::ALL_TRANSFER,
                    )
                    .src_access_mask(
                        vk::AccessFlags2::SHADER_STORAGE_WRITE | vk::AccessFlags2::TRANSFER_WRITE,
                    )
                    .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                    .dst_access_mask(vk::AccessFlags2::HOST_READ)
            })
            .collect();
        if written.is_empty() {
            return;
        }
        let info = vk::DependencyInfo::default().buffer_memory_barriers(&written);
        // SAFETY: запись открыта, буферы живут в `buffers` до конца её выполнения.
        unsafe {
            self.gpu
                .device()
                .raw
                .cmd_pipeline_barrier2(self.commands(), &info);
        }
    }

    pub(crate) fn submit(mut self, window: Option<WindowSignals>) -> Result<Submission> {
        self.show_outputs();
        if let Some(stopwatch) = &self.stopwatch {
            stopwatch.close(self.commands());
        }
        // SAFETY: запись открыта, незаконченных проходов в ней нет: они держат её занятой.
        unsafe { self.gpu.device().raw.end_command_buffer(self.commands()) }
            .stage("запись команд")?;
        let Some(commands) = self.commands.take() else {
            return Err(GpuError::failed("запись команд", "запись уже отправлена"));
        };
        let buffers: Vec<Buffer> = self
            .buffers
            .into_values()
            .map(|(buffer, _)| buffer)
            .collect();
        self.resources.push(Box::new(buffers));
        self.gpu.submit(Departure {
            commands,
            stopwatch: self.stopwatch,
            resources: self.resources,
            after: self.after,
            window,
            exchanged: self.exchanged,
            transfers: self.transfers,
        })
    }
}

/// Место внутри буфера.
#[derive(Clone, Copy)]
pub struct Slice<'a> {
    pub buffer: &'a Buffer,
    /// В байтах от начала.
    pub offset: u64,
}

impl Slice<'_> {
    /// Начало места от начала самой памяти.
    fn place(&self) -> u64 {
        self.buffer.offset() + self.offset
    }
}
