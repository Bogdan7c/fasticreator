//! Вывод в окно: очередь картинок, которые система показа меняет в такт экрану.
use crate::{
    device::{SurfaceParts, SurfaceSource},
    error::{GpuError, Result, Stage},
    journal,
    queue::{Gpu, Readiness, Submission, WindowSignals},
    recorder::Recorder,
    texture::{Format, Memory, Origin, Size, Texture},
    validation::Validation,
};
use ash::{khr, vk};
use fates::{Followed, MOST_FOLLOWED};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use trace::FrameTrace;

mod fates;
#[cfg(test)]
mod story_tests;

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

/// Чем кончилась передача кадра на показ. Принятый кадр на экране ещё не был.
#[must_use = "непринятый кадр человек не увидит"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    /// Очередь показа приняла кадр. Что с ним стало дальше, говорит [`WindowOutput::fate`].
    Accepted(PresentTicket),
    /// Окно изменилось, пока кадр рисовался: на экран он не попадёт.
    Outdated,
    SurfaceLost,
}

/// Номер кадра в очереди показа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentTicket {
    /// Какой по счёту настройке вывода отдан кадр: у каждой своя очередь.
    chain: u64,
    number: u64,
}

/// Что известно о кадре, который приняла очередь показа. Ответа «показан» здесь нет: ожидание показа в Vulkan
/// (`VK_KHR_present_wait`) этого не доказывает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameFate {
    /// Ещё ждёт своей очереди.
    Queued,
    /// Система показа с ним закончила. Обычно он был на экране, но кадр перекрытого окна она выбрасывает с тем же
    /// ответом, поэтому считать его увиденным нельзя.
    Completed,
    /// До экрана не дошёл: окно изменилось раньше.
    Dropped,
    /// Драйвер о показе не сообщает, или вывод с тех пор настроен заново.
    Unknown,
}

/// Картинка окна, в которую можно рисовать.
pub struct WindowFrame {
    texture: Texture,
    image_index: u32,
    signals: WindowSignals,
    /// Кадр монтажа, который здесь показывают впервые.
    carries: FrameTrace,
}

impl WindowFrame {
    pub fn texture(&self) -> &Texture {
        &self.texture
    }

    /// Говорит, что в этой картинке окна впервые виден такой кадр монтажа. Дальше его судьбу — отправлен, принят,
    /// пройден, неизвестно — журнал пишет под его номером. Повторять это для того же кадра не надо.
    pub fn carry(&mut self, frame: FrameTrace) {
        self.carries = frame;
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
    /// Сколько раз вывод настраивали.
    chains: u64,
    /// Сколько кадров отдано на показ.
    presented: u64,
    /// Очередь показа отвергла кадр: нынешняя настройка больше не годится, и брать у неё картинки незачем.
    is_outdated: bool,
    /// Чья судьба ещё не известна. Пусто, пока никто не говорит, какие кадры показывает окно.
    followed: VecDeque<Followed>,
    swapchain: khr::swapchain::Device,
    surface: SurfaceParts,
    gpu: Gpu,
    /// Последнее поле: окно закрывается после поверхности. `None` — вывод без окна.
    _window: Option<Arc<dyn WindowTarget>>,
}

/// Сигнал «картинка свободна» нельзя занять снова, пока его не дождалась прежняя отправка.
struct Slot {
    acquired: vk::Semaphore,
    used_by: Option<Submission>,
}

struct Chain {
    number: u64,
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
        let source = SurfaceSource::Window {
            display: window.display_handle().map_err(no_window)?.as_raw(),
            window: window.window_handle().map_err(no_window)?.as_raw(),
        };
        Self::with_output(source, Some(window), size, validation)
    }

    /// Вывод без окна и экрана: кадр проходит весь путь показа, но смотреть на него некому. Только для проверок.
    #[cfg(feature = "readback")]
    pub fn with_headless_output(
        size: Size,
        validation: Validation,
    ) -> Result<(Self, WindowOutput)> {
        Self::with_output(SurfaceSource::Headless, None, size, validation)
    }

    fn with_output(
        source: SurfaceSource,
        window: Option<Arc<dyn WindowTarget>>,
        size: Size,
        validation: Validation,
    ) -> Result<(Self, WindowOutput)> {
        let (gpu, surface) = Self::open(validation, Some(&source))?;
        let surface = surface.ok_or_else(|| GpuError::failed("поверхность окна", "не создана"))?;
        let output = WindowOutput::new(gpu.clone(), surface, window, size)?;
        Ok((gpu, output))
    }
}

impl WindowOutput {
    fn new(
        gpu: Gpu,
        surface: SurfaceParts,
        window: Option<Arc<dyn WindowTarget>>,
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
            chains: 0,
            presented: 0,
            is_outdated: false,
            followed: VecDeque::with_capacity(MOST_FOLLOWED),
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
        self.is_outdated = false;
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
        self.chains += 1;
        let mut chain = Chain {
            number: self.chains,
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
        self.settle_fates();
        let began = journal::began(&journal::WINDOW_WAIT);
        let answer = self.acquire_image();
        if let Some(began) = began {
            journal::window_waited(&answer, began);
        }
        answer
    }

    fn acquire_image(&mut self) -> Result<std::result::Result<WindowFrame, NoFrame>> {
        for attempt in 0..2 {
            if self.chain.is_none() || self.is_outdated {
                self.rebuild()?;
            }
            let Some(chain) = &self.chain else {
                return Ok(Err(NoFrame::Empty));
            };
            let slot = &mut self.slots[self.next_slot];
            if let Some(submission) = slot.used_by {
                // Чужую память поток окна здесь не освобождает: её уберёт отправка этого кадра.
                match self.gpu.wait_for(submission, PATIENCE)? {
                    Readiness::Ready => slot.used_by = None,
                    Readiness::Late => return Ok(Err(NoFrame::Timeout)),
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
                        carries: FrameTrace::UNKNOWN,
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
    ) -> Result<Presented> {
        let submission = recorder.submit_to_window(frame.signals)?;
        let carries = frame.carries;
        journal::present_sent(carries, self.gpu.numbered(submission));
        self.slots[self.next_slot].used_by = Some(submission);
        self.next_slot = (self.next_slot + 1) % self.slots.len();
        before_present();
        let Some(chain) = &self.chain else {
            journal::present_answered(carries, Presented::Outdated);
            return Ok(Presented::Outdated);
        };
        self.presented += 1;
        let ticket = PresentTicket {
            chain: chain.number,
            number: self.presented,
        };
        let waits = [frame.signals.rendered];
        let chains = [chain.raw];
        let images = [frame.image_index];
        let numbers = [ticket.number];
        let mut numbered = vk::PresentIdKHR::default().present_ids(&numbers);
        let mut info = vk::PresentInfoKHR::default()
            .wait_semaphores(&waits)
            .swapchains(&chains)
            .image_indices(&images);
        if self.gpu.device().present_reports.is_some() {
            info = info.push_next(&mut numbered);
        }
        let answer = self
            .gpu
            // SAFETY: очередь под замком; картинка получена от этого же вывода.
            .with_queue(|queue| unsafe { self.swapchain.queue_present(queue, &info) });
        let presented = self.note_answer(answer, ticket, carries)?;
        if carries.frame.is_some() && presented == Presented::Accepted(ticket) {
            self.follow(Followed {
                ticket,
                frame: carries,
            });
        }
        Ok(presented)
    }

    fn note_answer(
        &mut self,
        answer: std::result::Result<bool, vk::Result>,
        ticket: PresentTicket,
        carries: FrameTrace,
    ) -> Result<Presented> {
        let presented = accepted(answer, ticket).inspect_err(|error| self.gpu.note_loss(error))?;
        journal::present_answered(carries, presented);
        self.is_outdated = presented == Presented::Outdated;
        Ok(presented)
    }

    /// Что стало с кадром после очереди показа. Не ждёт.
    pub fn fate(&self, ticket: PresentTicket) -> Result<FrameFate> {
        let device = self.gpu.device();
        let (Some(reports), Some(chain)) = (&device.present_reports, &self.chain) else {
            return Ok(FrameFate::Unknown);
        };
        // Спрашивать прежнюю настройку вывода уже нельзя: она уничтожена.
        if chain.number != ticket.chain {
            return Ok(FrameFate::Unknown);
        }
        const NO_WAIT: u64 = 0;
        // SAFETY: очередь картинок жива, а кадр с этим номером ей уже отдан.
        let answer = unsafe { reports.wait_for_present(chain.raw, ticket.number, NO_WAIT) };
        fate(answer).inspect_err(|error| self.gpu.note_loss(error))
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

/// Ответ очереди показа. «Размер уже не совсем тот» — тоже согласие: такой кадр показывают.
fn accepted(
    answer: std::result::Result<bool, vk::Result>,
    ticket: PresentTicket,
) -> Result<Presented> {
    match answer {
        Ok(_) => Ok(Presented::Accepted(ticket)),
        Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(Presented::Outdated),
        Err(vk::Result::ERROR_SURFACE_LOST_KHR) => Ok(Presented::SurfaceLost),
        Err(code) => Err(GpuError::vulkan("показ кадра", code)),
    }
}

fn fate(answer: std::result::Result<(), vk::Result>) -> Result<FrameFate> {
    match answer {
        // Согласие здесь значит лишь, что номер кадра пройден. Mesa на Wayland поднимает его одинаково и для
        // показанного кадра (`presented`), и для выброшенного (`discarded`).
        Ok(()) | Err(vk::Result::SUBOPTIMAL_KHR) => Ok(FrameFate::Completed),
        Err(vk::Result::TIMEOUT) => Ok(FrameFate::Queued),
        Err(vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::ERROR_SURFACE_LOST_KHR) => {
            Ok(FrameFate::Dropped)
        }
        Err(code) => Err(GpuError::vulkan("судьба кадра", code)),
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    const TICKET: PresentTicket = PresentTicket {
        chain: 1,
        number: 7,
    };

    #[test]
    fn a_refused_frame_is_never_called_accepted() {
        let accepted = |answer| accepted(answer, TICKET);
        assert_eq!(accepted(Ok(false)), Ok(Presented::Accepted(TICKET)));
        assert_eq!(accepted(Ok(true)), Ok(Presented::Accepted(TICKET)));
        assert_eq!(
            accepted(Err(vk::Result::ERROR_OUT_OF_DATE_KHR)),
            Ok(Presented::Outdated)
        );
        assert_eq!(
            accepted(Err(vk::Result::ERROR_SURFACE_LOST_KHR)),
            Ok(Presented::SurfaceLost)
        );
        assert!(matches!(
            accepted(Err(vk::Result::ERROR_DEVICE_LOST)),
            Err(GpuError::Lost(_))
        ));
    }

    /// Отвергнутый кадр означает новую настройку вывода, даже если прежняя ещё согласна раздавать картинки.
    #[test]
    fn a_refused_frame_renews_the_output() {
        let (gpu, mut output) =
            Gpu::with_headless_output(Size::new(16, 16), Validation::Strict).unwrap();
        let show = |output: &mut WindowOutput| {
            let frame = output.acquire().unwrap().unwrap();
            let mut recorder = gpu.recorder().unwrap();
            recorder.clear(frame.texture(), [0.0; 4]);
            output.present(recorder, frame, || {}).unwrap()
        };
        let Presented::Accepted(before) = show(&mut output) else {
            panic!("вывод не менялся");
        };
        let outdated = Err(vk::Result::ERROR_OUT_OF_DATE_KHR);
        let refused = output.note_answer(outdated, before, FrameTrace::UNKNOWN);
        assert_eq!(refused, Ok(Presented::Outdated));
        let Presented::Accepted(after) = show(&mut output) else {
            panic!("новая настройка годится");
        };
        assert_eq!((before.chain, after.chain), (1, 2));
        // Дальше вывод служит как обычно.
        let Presented::Accepted(next) = show(&mut output) else {
            panic!("настройка та же");
        };
        assert_eq!(next.chain, after.chain);
        drop(output);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_completed_frame_is_not_called_shown() {
        assert_eq!(fate(Ok(())), Ok(FrameFate::Completed));
        assert_eq!(fate(Err(vk::Result::TIMEOUT)), Ok(FrameFate::Queued));
        assert_eq!(
            fate(Err(vk::Result::ERROR_OUT_OF_DATE_KHR)),
            Ok(FrameFate::Dropped)
        );
    }
}
