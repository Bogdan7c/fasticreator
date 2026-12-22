//! Вывод в окно: очередь картинок, которые система показа меняет в такт экрану.
use crate::{
    device::{SurfaceParts, WindowHandles},
    error::{GpuError, Result, Stage},
    queue::{Gpu, Submission, WindowSignals},
    recorder::Recorder,
    texture::{Format, Memory, Origin, Size, Texture},
    validation::Validation,
};
use ash::{khr, vk};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::{sync::Arc, time::Duration};

/// Сколько кадров окна готовится одновременно: меньше — отзывчивее интерфейс.
const FRAMES_AT_ONCE: usize = 2;
/// Сколько ждать свободную картинку. Скрытое окно может не отдавать её вовсе.
const PATIENCE: Duration = Duration::from_secs(1);

/// Почему кадр сейчас нарисовать нельзя. Это не поломка: решает тот, кто рисует окно.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoFrame {
    /// Окно нулевого размера: свёрнуто.
    Empty,
    /// Система показа не отдала картинку вовремя.
    Timeout,
    /// Окно изменилось, и настроить вывод заново сразу не вышло.
    Outdated,
    SurfaceLost,
}

/// Картинка окна, в которую можно рисовать.
pub struct WindowFrame {
    texture: Texture,
    image_index: u32,
    signals: WindowSignals,
}

impl WindowFrame {
    pub fn texture(&self) -> &Texture {
        &self.texture
    }
}

/// Окно должно пережить вывод, поэтому вывод держит его сам.
trait WindowTarget: HasDisplayHandle + HasWindowHandle + Send + Sync {}
impl<T: HasDisplayHandle + HasWindowHandle + Send + Sync> WindowTarget for T {}

pub struct WindowOutput {
    chain: Option<Chain>,
    wanted: Size,
    format: vk::SurfaceFormatKHR,
    pixels: Format,
    slots: Vec<Slot>,
    next_slot: usize,
    swapchain: khr::swapchain::Device,
    surface: SurfaceParts,
    gpu: Gpu,
    /// Последнее поле: окно закрывается после поверхности.
    _window: Arc<dyn WindowTarget>,
}

/// Сигнал «картинка свободна» нельзя занять снова, пока его не дождалась прежняя отправка.
struct Slot {
    acquired: vk::Semaphore,
    used_by: Option<Submission>,
}

struct Chain {
    raw: vk::SwapchainKHR,
    images: Vec<ChainImage>,
}

struct ChainImage {
    texture: Texture,
    /// Свой у каждой картинки: показ отпускает его только вместе с ней.
    rendered: vk::Semaphore,
}

impl Gpu {
    /// Открывает видеокарту, которая умеет рисовать в это окно, и сам вывод.
    pub fn for_window<W>(
        window: Arc<W>,
        size: Size,
        validation: Validation,
    ) -> Result<(Self, WindowOutput)>
    where
        W: HasDisplayHandle + HasWindowHandle + Send + Sync + 'static,
    {
        let no_window = |error| GpuError::failed("поверхность окна", error);
        let handles = WindowHandles {
            display: window.display_handle().map_err(no_window)?.as_raw(),
            window: window.window_handle().map_err(no_window)?.as_raw(),
        };
        let (gpu, surface) = Self::open(validation, Some(&handles))?;
        let surface = surface.ok_or_else(|| GpuError::failed("поверхность окна", "не создана"))?;
        let output = WindowOutput::new(gpu.clone(), surface, window, size)?;
        Ok((gpu, output))
    }
}

impl WindowOutput {
    fn new(
        gpu: Gpu,
        surface: SurfaceParts,
        window: Arc<dyn WindowTarget>,
        size: Size,
    ) -> Result<Self> {
        let device = gpu.device().clone();
        let mut output = Self {
            chain: None,
            wanted: size,
            format: vk::SurfaceFormatKHR::default(),
            pixels: Format::Bgra8,
            slots: Vec::new(),
            next_slot: 0,
            swapchain: khr::swapchain::Device::new(&device.instance, &device.raw),
            surface,
            gpu,
            _window: window,
        };
        (output.format, output.pixels) = output.choose_format()?;
        // Запасной сигнал нужен, когда оба кадра уже отправлены, а третий только начат.
        for _ in 0..=FRAMES_AT_ONCE {
            output.slots.push(Slot {
                acquired: create_signal(&output.gpu)?,
                used_by: None,
            });
        }
        output.rebuild()?;
        Ok(output)
    }

    /// Формат пикселей окна.
    pub fn format(&self) -> Format {
        self.pixels
    }

    /// egui смешивает цвета сам и ждёт обычный 8-битный формат без sRGB-преобразования.
    fn choose_format(&self) -> Result<(vk::SurfaceFormatKHR, Format)> {
        // SAFETY: поверхность и видеокарта одного экземпляра.
        let offered = unsafe {
            self.surface
                .functions
                .get_physical_device_surface_formats(self.gpu.device().physical, self.surface.raw)
        }
        .stage("форматы окна")?;
        [Format::Bgra8, Format::Rgba8]
            .into_iter()
            .find_map(|wanted| {
                offered
                    .iter()
                    .find(|format| {
                        format.format == wanted.vulkan()
                            && format.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
                    })
                    .map(|format| (*format, wanted))
            })
            .ok_or_else(|| GpuError::Unavailable("нет 8-битного формата окна".into()))
    }

    /// Новый размер окна. Нулевой значит «свёрнуто»: прежняя настройка остаётся.
    pub fn resize(&mut self, size: Size) -> Result<()> {
        if size.width == 0 || size.height == 0 || size == self.wanted && self.chain.is_some() {
            return Ok(());
        }
        self.wanted = size;
        self.rebuild()
    }

    /// Собирает очередь картинок заново под нынешний размер окна.
    fn rebuild(&mut self) -> Result<()> {
        const STAGE: &str = "настройка окна";
        let device = self.gpu.device().clone();
        // SAFETY: поверхность и видеокарта одного экземпляра.
        let abilities = unsafe {
            self.surface
                .functions
                .get_physical_device_surface_capabilities(device.physical, self.surface.raw)
        }
        .stage(STAGE)?;
        // Обычно размер диктует окно; Wayland вместо него присылает «решайте сами».
        let size = if abilities.current_extent.width == u32::MAX {
            Size::new(
                self.wanted.width.clamp(
                    abilities.min_image_extent.width,
                    abilities.max_image_extent.width,
                ),
                self.wanted.height.clamp(
                    abilities.min_image_extent.height,
                    abilities.max_image_extent.height,
                ),
            )
        } else {
            Size::new(
                abilities.current_extent.width,
                abilities.current_extent.height,
            )
        };
        let old = self.chain.take();
        if old.is_some() {
            // Показ мог ещё не отпустить прежние картинки: ждём всю очередь.
            let idle = self
                .gpu
                // SAFETY: очередь под замком.
                .with_queue(|queue| unsafe { device.raw.queue_wait_idle(queue) })
                .stage(STAGE);
            if let Err(error) = idle {
                self.gpu.note_loss(&error);
                if let Some(old) = old {
                    self.destroy_chain(old);
                }
                return Err(error);
            }
        }
        if size.width == 0 || size.height == 0 {
            if let Some(old) = old {
                self.destroy_chain(old);
            }
            return Ok(());
        }
        let most = match abilities.max_image_count {
            0 => u32::MAX, // ноль здесь значит «без предела»
            limit => limit,
        };
        let opaque = vk::CompositeAlphaFlagsKHR::OPAQUE;
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(self.surface.raw)
            .min_image_count((abilities.min_image_count + 1).min(most))
            .image_format(self.format.format)
            .image_color_space(self.format.color_space)
            .image_extent(size.extent())
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(abilities.current_transform)
            .composite_alpha(if abilities.supported_composite_alpha.contains(opaque) {
                opaque
            } else {
                vk::CompositeAlphaFlagsKHR::INHERIT
            })
            // Этот режим обязан поддерживать любой драйвер; он же не даёт разрывов кадра.
            .present_mode(vk::PresentModeKHR::FIFO)
            .clipped(true)
            .old_swapchain(old.as_ref().map_or(vk::SwapchainKHR::null(), |old| old.raw));
        // SAFETY: поверхность жива; прежняя очередь больше не используется.
        let created = unsafe { self.swapchain.create_swapchain(&info, None) }.stage(STAGE);
        if let Some(old) = old {
            self.destroy_chain(old);
        }
        let raw = created?;
        let mut chain = Chain {
            raw,
            images: Vec::new(),
        };
        let filled = self.fill_chain(&mut chain, size);
        // Даже недостроенную очередь храним: её уберёт `Drop`.
        self.chain = Some(chain);
        filled
    }

    fn fill_chain(&self, chain: &mut Chain, size: Size) -> Result<()> {
        // SAFETY: очередь картинок только что создана.
        let images =
            unsafe { self.swapchain.get_swapchain_images(chain.raw) }.stage("картинки окна")?;
        for image in images {
            let rendered = create_signal(&self.gpu)?;
            let texture = Texture::adopt(
                self.gpu.device(),
                image,
                Memory::Window,
                size,
                self.pixels,
                Origin::Window,
            );
            match texture {
                Ok(texture) => chain.images.push(ChainImage { texture, rendered }),
                Err(error) => {
                    // SAFETY: сигнал ещё никто не ждёт.
                    unsafe { self.gpu.device().raw.destroy_semaphore(rendered, None) };
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Берёт следующую картинку окна. Устаревший вывод настраивает заново один раз.
    pub fn acquire(&mut self) -> Result<std::result::Result<WindowFrame, NoFrame>> {
        for attempt in 0..2 {
            if self.chain.is_none() {
                self.rebuild()?;
            }
            let Some(chain) = &self.chain else {
                return Ok(Err(NoFrame::Empty));
            };
            let slot = &mut self.slots[self.next_slot];
            if let Some(submission) = slot.used_by {
                match self.gpu.wait(submission, PATIENCE) {
                    Ok(()) => slot.used_by = None,
                    Err(GpuError::Timeout { .. }) => return Ok(Err(NoFrame::Timeout)),
                    Err(error) => return Err(error),
                }
            }
            // SAFETY: сигнал свободен: прежняя отправка его уже дождалась.
            let acquired = unsafe {
                self.swapchain.acquire_next_image(
                    chain.raw,
                    PATIENCE.as_nanos() as u64,
                    slot.acquired,
                    vk::Fence::null(),
                )
            };
            match acquired {
                // Второе значение — «размер уже не совсем тот»: этот кадр показать ещё можно.
                Ok((image_index, _)) => {
                    let image = &chain.images[image_index as usize];
                    image.texture.set_filled(false);
                    return Ok(Ok(WindowFrame {
                        texture: image.texture.clone(),
                        image_index,
                        signals: WindowSignals {
                            acquired: slot.acquired,
                            rendered: image.rendered,
                        },
                    }));
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) if attempt == 0 => self.rebuild()?,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => return Ok(Err(NoFrame::Outdated)),
                Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => {
                    return Ok(Err(NoFrame::Timeout));
                }
                Err(vk::Result::ERROR_SURFACE_LOST_KHR) => return Ok(Err(NoFrame::SurfaceLost)),
                Err(code) => {
                    let error = GpuError::vulkan("картинка окна", code);
                    self.gpu.note_loss(&error);
                    return Err(error);
                }
            }
        }
        Ok(Err(NoFrame::Outdated))
    }

    /// Отправляет запись и ставит картинку в очередь показа. `before_present` вызывается
    /// между ними: Wayland ждёт там предупреждения о новом кадре.
    pub fn present(
        &mut self,
        recorder: Recorder,
        frame: WindowFrame,
        before_present: impl FnOnce(),
    ) -> Result<()> {
        let submission = recorder.submit_to_window(frame.signals)?;
        self.slots[self.next_slot].used_by = Some(submission);
        self.next_slot = (self.next_slot + 1) % self.slots.len();
        before_present();
        let Some(chain) = &self.chain else {
            return Ok(());
        };
        let waits = [frame.signals.rendered];
        let chains = [chain.raw];
        let images = [frame.image_index];
        let info = vk::PresentInfoKHR::default()
            .wait_semaphores(&waits)
            .swapchains(&chains)
            .image_indices(&images);
        let shown = self
            .gpu
            // SAFETY: очередь под замком; картинка получена от этого же вывода.
            .with_queue(|queue| unsafe { self.swapchain.queue_present(queue, &info) });
        match shown {
            // Устаревший размер исправит следующий `acquire`; потерянная поверхность тоже
            // проявится там, и о ней скажет уже он.
            Ok(_) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::ERROR_SURFACE_LOST_KHR) => {
                Ok(())
            }
            Err(code) => {
                let error = GpuError::vulkan("показ кадра", code);
                self.gpu.note_loss(&error);
                Err(error)
            }
        }
    }

    /// Убирает очередь картинок. Вызывающий уже дождался видеокарты.
    fn destroy_chain(&self, chain: Chain) {
        // Законченные записи ещё держат картинки окна, а те обязаны уйти раньше очереди.
        if let Err(error) = self.gpu.collect() {
            eprintln!("Картинки окна освобождены с ошибкой: {error}");
        }
        let device = &self.gpu.device().raw;
        for ChainImage { texture, rendered } in chain.images {
            drop(texture);
            // SAFETY: показ закончен, сигнал больше никто не ждёт.
            unsafe { device.destroy_semaphore(rendered, None) };
        }
        // SAFETY: память картинок принадлежит самой очереди и уходит вместе с ней.
        unsafe { self.swapchain.destroy_swapchain(chain.raw, None) };
    }
}

impl Drop for WindowOutput {
    fn drop(&mut self) {
        let device = self.gpu.device().clone();
        let idle = self
            .gpu
            // SAFETY: очередь под замком.
            .with_queue(|queue| unsafe { device.raw.queue_wait_idle(queue) });
        if let Err(code) = idle {
            eprintln!("Окно закрыто с ошибкой видеокарты: {code}");
        }
        if let Some(chain) = self.chain.take() {
            self.destroy_chain(chain);
        }
        // SAFETY: очередь пуста, сигналы и поверхность больше никому не нужны.
        unsafe {
            for slot in self.slots.drain(..) {
                device.raw.destroy_semaphore(slot.acquired, None);
            }
            self.surface
                .functions
                .destroy_surface(self.surface.raw, None);
        }
    }
}

fn create_signal(gpu: &Gpu) -> Result<vk::Semaphore> {
    // SAFETY: устройство живо; сигнал освобождает владелец вывода.
    unsafe {
        gpu.device()
            .raw
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
    }
    .stage("сигнал кадра")
}
