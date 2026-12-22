//! Чужая видеопамять. Кадр декодера становится нашей текстурой через дескриптор DMA-BUF:
//! пиксели не копируются, обе стороны видят одну память.
use crate::{
    error::{GpuError, Result, Stage},
    queue::Gpu,
    recorder::Recorder,
    texture::{Format, Memory, Origin, Size, Texture},
};
use ash::vk;
use std::os::fd::{AsRawFd, BorrowedFd, IntoRawFd};

/// Для чего нужна поверхность.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedUse {
    /// Кадр декодера читает шейдер.
    Sample,
    /// Шейдер рисует кадр для кодера.
    Render,
}

/// Одна плоскость чужой поверхности, как её описал владелец.
#[derive(Clone, Copy, Debug)]
pub struct SharedPlane<'fd> {
    pub fd: BorrowedFd<'fd>,
    /// Способ, которым драйвер разложил пиксели в памяти.
    pub modifier: u64,
    pub offset: u64,
    /// Байтов в строке.
    pub pitch: u64,
    pub format: Format,
    pub size: Size,
}

impl Gpu {
    /// Принимает чужую плоскость. Первая же запись, которая её коснётся, официально заберёт
    /// владение; до этого владелец обязан закончить свою работу с поверхностью.
    pub fn import_plane(&self, plane: &SharedPlane<'_>, usage: SharedUse) -> Result<Texture> {
        let device = self.device();
        let Some(functions) = &device.shared_memory else {
            return Err(GpuError::Unavailable(format!(
                "{} не принимает кадры через DMA-BUF",
                self.name()
            )));
        };
        let usage = match usage {
            SharedUse::Sample => vk::ImageUsageFlags::SAMPLED,
            SharedUse::Render => vk::ImageUsageFlags::COLOR_ATTACHMENT,
        };
        let layouts = [vk::SubresourceLayout {
            offset: plane.offset,
            row_pitch: plane.pitch,
            ..Default::default()
        }];
        let mut modifier = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
            .drm_format_modifier(plane.modifier)
            .plane_layouts(&layouts);
        let mut external = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(plane.format.vulkan())
            .extent(plane.size.extent().into())
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(usage)
            .push_next(&mut external)
            .push_next(&mut modifier);
        // SAFETY: описание взято у владельца поверхности и живо до конца вызова.
        let image = unsafe { device.raw.create_image(&info, None) }.stage("импорт поверхности")?;
        match self.import_memory(functions, plane, image) {
            Ok(memory) => Texture::adopt(
                device,
                image,
                Memory::Imported(memory),
                plane.size,
                plane.format,
                Origin::Shared,
            ),
            Err(error) => {
                // SAFETY: изображение осталось без памяти и никому не отдано.
                unsafe { device.raw.destroy_image(image, None) };
                Err(error)
            }
        }
    }

    fn import_memory(
        &self,
        functions: &ash::khr::external_memory_fd::Device,
        plane: &SharedPlane<'_>,
        image: vk::Image,
    ) -> Result<vk::DeviceMemory> {
        const STAGE: &str = "импорт поверхности";
        let device = self.device();
        let kind = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
        let mut allowed = vk::MemoryFdPropertiesKHR::default();
        // SAFETY: дескриптор жив: его держит `BorrowedFd`.
        unsafe { functions.get_memory_fd_properties(kind, plane.fd.as_raw_fd(), &mut allowed) }
            .stage(STAGE)?;
        // SAFETY: изображение создано этим устройством.
        let requirements = unsafe { device.raw.get_image_memory_requirements(image) };
        let memory_type = device
            .memory_type(requirements.memory_type_bits & allowed.memory_type_bits)
            .ok_or_else(|| GpuError::failed(STAGE, "нет подходящего вида памяти"))?;
        // Драйвер забирает дескриптор себе, поэтому отдаём собственную копию.
        let copy = plane
            .fd
            .try_clone_to_owned()
            .map_err(|error| GpuError::failed(STAGE, error))?;
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let mut import = vk::ImportMemoryFdInfoKHR::default()
            .handle_type(kind)
            .fd(copy.as_raw_fd());
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type)
            .push_next(&mut import)
            .push_next(&mut dedicated);
        // SAFETY: копия дескриптора открыта; при ошибке её закроет `copy`.
        let memory = unsafe { device.raw.allocate_memory(&info, None) }.stage(STAGE)?;
        // Успешный импорт передал дескриптор драйверу: закрывать его теперь нельзя.
        let _ = copy.into_raw_fd();
        // SAFETY: память импортирована именно для этого изображения.
        if let Err(code) = unsafe { device.raw.bind_image_memory(image, memory, 0) } {
            // SAFETY: память никому не отдана.
            unsafe { device.raw.free_memory(memory, None) };
            return Err(GpuError::vulkan(STAGE, code));
        }
        Ok(memory)
    }
}

impl Recorder {
    /// Возвращает нарисованные плоскости кодеру. Читать их он вправе только после того,
    /// как эта запись выполнится: см. [`Gpu::wait`].
    pub fn release(&mut self, planes: &[Texture]) {
        for plane in planes {
            self.release_shared(plane);
        }
    }
}
