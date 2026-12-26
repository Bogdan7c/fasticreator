//! GPU-часть окна: видеокарта, вывод и рисование одного кадра egui.
//!
//! Видео сюда приходит обычной текстурой egui, поэтому отдельного видеопрохода нет.
use crate::{
    gpu_textures::GpuTextures,
    painter::{Finish, Painter, Screen},
};
use anyhow::{Context, Result};
use gpu::{NoFrame, Presented, Size, WindowOutput};
use media_engine::{Gpu, Validation};
use std::{sync::Arc, time::Duration};
use winit::window::Window;

/// Под интерфейсом ничего нет: кадр начинается с чёрного.
const BACKGROUND: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Почему кадр не дошёл до экрана. От причины зависит, повторять ли его.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameDropReason {
    /// Окно свёрнуто: рисовать некуда.
    ZeroSizedTarget,
    /// Система показа не отдала картинку вовремя.
    SurfaceTimeout,
    SurfaceLost,
    /// Окно изменилось: вывод не настроился заново или готовый кадр к нему уже не подошёл.
    SurfaceOutdatedRecoveryFailed,
}

impl From<NoFrame> for FrameDropReason {
    fn from(reason: NoFrame) -> Self {
        match reason {
            NoFrame::Empty => Self::ZeroSizedTarget,
            NoFrame::Timeout => Self::SurfaceTimeout,
            NoFrame::Outdated => Self::SurfaceOutdatedRecoveryFailed,
            NoFrame::SurfaceLost => Self::SurfaceLost,
        }
    }
}

/// Готовая геометрия интерфейса на один кадр.
pub(super) struct UiFrame {
    pub(super) paint_jobs: Vec<egui::ClippedPrimitive>,
    pub(super) textures_delta: egui::TexturesDelta,
    pub(super) size_in_pixels: [u32; 2],
    pub(super) pixels_per_point: f32,
}

/// Чем закончилась попытка показать кадр. Поломка приходит ошибкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DrawOutcome {
    /// Кадр принят очередью показа. Дошёл ли он до экрана, знает только [`WindowOutput::fate`].
    Shown,
    Dropped(FrameDropReason),
}

impl From<Presented> for DrawOutcome {
    fn from(presented: Presented) -> Self {
        match presented {
            Presented::Accepted(_) => Self::Shown,
            Presented::Outdated => Self::Dropped(FrameDropReason::SurfaceOutdatedRecoveryFailed),
            Presented::SurfaceLost => Self::Dropped(FrameDropReason::SurfaceLost),
        }
    }
}

/// Владелец видеокарты и вывода в окно.
pub(super) struct Renderer {
    output: WindowOutput,
    /// Движок получает копию и работает на той же видеокарте.
    gpu: Gpu,
    /// Рисовальщик общий с приложением: оно регистрирует в нём кадры видео.
    textures: Arc<GpuTextures>,
}

impl Renderer {
    pub(super) fn new(window: Arc<Window>) -> Result<Self> {
        let size = window.inner_size();
        let size = Size::new(size.width.max(1), size.height.max(1));
        let (gpu, output) = Gpu::for_window(window, size, Validation::from_environment())
            .context("Не удалось открыть видеокарту. Проверьте драйверы Vulkan")?;
        let painter = Painter::new(gpu.clone(), output.format(), Finish::Screen)
            .context("Не удалось подготовить рисование интерфейса")?;
        Ok(Self {
            output,
            gpu,
            textures: Arc::new(GpuTextures::new(painter)),
        })
    }

    /// Видеокарта для движка: та же, что рисует окно, поэтому кадры не копируются.
    pub(super) fn gpu(&self) -> Gpu {
        self.gpu.clone()
    }

    pub(super) fn textures(&self) -> Arc<GpuTextures> {
        self.textures.clone()
    }

    /// Наибольшая сторона текстуры: egui по ней ограничивает атлас шрифтов.
    pub(super) fn max_texture_side(&self) -> usize {
        self.gpu.max_texture_side() as usize
    }

    /// Нулевой размер означает свёрнутое окно: прежняя настройка остаётся.
    pub(super) fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        self.output
            .resize(Size::new(width, height))
            .context("Не удалось настроить вывод под новый размер окна")
    }

    /// Причина, по которой драйвер сбросил видеокарту. Рисовать после этого нельзя.
    pub(super) fn device_lost(&self) -> Option<String> {
        self.gpu.lost()
    }

    /// Ждёт уже отправленную работу, чтобы окно не разрушилось под ней.
    pub(super) fn wait_for_gpu_idle(&self, timeout: Duration) -> Result<()> {
        if let Some(reason) = self.device_lost() {
            anyhow::bail!("GPU device lost: {reason}");
        }
        self.gpu
            .wait_idle(timeout)
            .context("Видеокарта не завершила работу")
    }

    /// Рисует и показывает кадр. Изменения текстур применяются даже без показа: egui
    /// повторно их не пришлёт.
    pub(super) fn draw(&mut self, window: &Window, frame: UiFrame) -> Result<DrawOutcome> {
        let UiFrame {
            paint_jobs,
            mut textures_delta,
            size_in_pixels: [width, height],
            pixels_per_point,
        } = frame;
        let uploaded = self.textures.painter().upload(&textures_delta);
        let outcome = uploaded
            .context("Не удалось загрузить шрифты и значки")
            .and_then(|()| {
                let screen = Screen {
                    pixels: Size::new(width, height),
                    pixels_per_point,
                };
                self.show(window, &paint_jobs, screen)
            });
        let mut painter = self.textures.painter();
        for id in &textures_delta.free {
            painter.free(*id);
        }
        drop(painter);
        // Обе части уже применены; egui в отладочной сборке требует явной очистки.
        textures_delta.clear();
        outcome
    }

    fn show(
        &mut self,
        window: &Window,
        jobs: &[egui::ClippedPrimitive],
        screen: Screen,
    ) -> Result<DrawOutcome> {
        if screen.pixels.width == 0 || screen.pixels.height == 0 {
            return Ok(DrawOutcome::Dropped(FrameDropReason::ZeroSizedTarget));
        }
        if !screen.pixels_per_point.is_finite() || screen.pixels_per_point <= 0.0 {
            anyhow::bail!("Недопустимый масштаб интерфейса");
        }
        // Размер окна может измениться раньше события Resized, особенно в XWayland.
        self.resize(screen.pixels.width, screen.pixels.height)?;
        let geometry = self.textures.painter().prepare(jobs)?;
        let mut recorder = self.gpu.recorder()?;
        let target = match self.output.acquire()? {
            Ok(target) => target,
            Err(reason) => return Ok(DrawOutcome::Dropped(reason.into())),
        };
        let span = recorder.begin_span("Interface");
        self.textures.painter().paint(
            &mut recorder,
            target.texture(),
            BACKGROUND,
            jobs,
            &geometry,
            screen,
        )?;
        recorder.end_span(span);
        let presented = self
            .output
            .present(recorder, target, || window.pre_present_notify())?;
        self.textures.release_retired();
        // Иначе память показанных кадров копилась бы до следующего ожидания. Соседа, который уже убирает, поток
        // окна не ждёт.
        self.gpu.tidy();
        Ok(presented.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::frame_policy::{DropAction, DroppedFramePolicy};

    /// Кадр, который окно не приняло, рисуют ещё раз, а не считают показанным.
    #[test]
    fn a_refused_frame_is_drawn_again() {
        let delay = Duration::from_millis(16);
        for refused in [Presented::Outdated, Presented::SurfaceLost] {
            let DrawOutcome::Dropped(reason) = refused.into() else {
                panic!("{refused:?} назван показанным");
            };
            let mut policy = DroppedFramePolicy::new(delay, 3);
            assert_eq!(
                policy.on_dropped(reason).action,
                DropAction::RetryAfter(delay)
            );
        }
    }
}
