//! GPU-часть окна: видеокарта, вывод и рисование одного кадра egui.
//!
//! Видео сюда приходит обычной текстурой egui, поэтому отдельного видеопрохода нет.
use crate::{
    gpu_textures::GpuTextures,
    painter::{Finish, Painter, Screen},
};
use anyhow::{Context, Result};
use gpu::{FrameFate, NoFrame, PresentTicket, Presented, Size, WindowOutput};
use media_engine::{Gpu, Validation};
use std::{sync::Arc, time::Duration};
use trace::FrameTrace;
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
    /// Окно изменилось, и вывод настроить заново не вышло: свободной картинки нет или окно снова не приняло кадр.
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
    /// Кадр превью, впервые видимый в этом кадре окна.
    pub(super) carries: Option<FrameTrace>,
}

/// Чем закончилась попытка показать кадр. Поломка приходит ошибкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DrawOutcome {
    /// Кадр принят очередью показа. Что он был на экране, это не значит: см. [`WindowOutput::fate`].
    Queued,
    Dropped(FrameDropReason),
}

/// Сколько раз подряд рисовать один кадр, если окно меняется, пока он готовится. Второй раз идёт уже в заново
/// настроенный вывод; отказ и там значит, что настройка не помогла.
const TRIES_PER_FRAME: usize = 2;

/// Рисует, пока окно не примет кадр. `draw` делает одну попытку; внутренняя ошибка — рисовать сейчас некуда.
///
/// Отказ от готового кадра наверх не уходит: это не пропуск до отправки и не поломка вывода, а повод сразу
/// нарисовать его заново.
fn draw_until_accepted(
    mut draw: impl FnMut() -> Result<std::result::Result<Presented, NoFrame>>,
) -> Result<DrawOutcome> {
    for _ in 0..TRIES_PER_FRAME {
        match draw()? {
            Ok(Presented::Accepted(_)) => return Ok(DrawOutcome::Queued),
            Ok(Presented::Outdated) => {}
            Ok(Presented::SurfaceLost) => {
                return Ok(DrawOutcome::Dropped(FrameDropReason::SurfaceLost));
            }
            Err(reason) => return Ok(DrawOutcome::Dropped(reason.into())),
        }
    }
    Ok(DrawOutcome::Dropped(
        FrameDropReason::SurfaceOutdatedRecoveryFailed,
    ))
}

/// Владелец видеокарты и вывода в окно.
pub(super) struct Renderer {
    output: WindowOutput,
    /// Движок получает копию и работает на той же видеокарте.
    gpu: Gpu,
    /// Рисовальщик общий с приложением: оно регистрирует в нём кадры видео.
    textures: Arc<GpuTextures>,
    /// Метка кадра превью, ещё не ушедшая на экран: брошенный кадр окна её не теряет.
    carries: Option<FrameTrace>,
    /// Последний кадр, который приняла очередь показа.
    accepted: Option<PresentTicket>,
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
            carries: None,
            accepted: None,
        })
    }

    pub(super) const fn accepted(&self) -> Option<PresentTicket> {
        self.accepted
    }

    /// Что стало с принятым кадром. О чём видеокарта не ответила, то показанным не считают.
    pub(super) fn fate(&self, frame: PresentTicket) -> FrameFate {
        self.output.fate(frame).unwrap_or(FrameFate::Dropped)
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
            carries,
        } = frame;
        self.carries = carries.or(self.carries);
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
        let carries = self.carries;
        let mut accepted = self.accepted;
        let outcome = draw_until_accepted(|| {
            let mut recorder = self.gpu.recorder()?;
            let mut target = match self.output.acquire()? {
                Ok(target) => target,
                Err(reason) => return Ok(Err(reason)),
            };
            if let Some(frame) = carries {
                target.carry(frame);
            }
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
            if let Presented::Accepted(frame) = presented {
                accepted = Some(frame);
            }
            Ok(Ok(presented))
        })?;
        self.accepted = accepted;
        if outcome == DrawOutcome::Queued {
            self.carries = None;
        }
        self.textures.release_retired();
        // Иначе память показанных кадров копилась бы до следующего ожидания. Соседа, который уже убирает, поток
        // окна не ждёт.
        self.gpu.tidy();
        Ok(outcome)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::shell::frame_policy::{DropAction, DroppedFramePolicy};

    /// Рисует кадр по-настоящему, но ответы окна на первые попытки подменяет `refusals`. Возвращает исход и число
    /// нарисованных кадров.
    fn draw_against(refusals: &[Presented]) -> (DrawOutcome, usize) {
        let (gpu, mut output) =
            Gpu::with_headless_output(Size::new(16, 16), Validation::Strict).unwrap();
        let mut drawn = 0;
        let outcome = draw_until_accepted(|| {
            let mut recorder = gpu.recorder()?;
            let target = output.acquire()?.unwrap();
            recorder.clear(target.texture(), BACKGROUND);
            let presented = output.present(recorder, target, || {})?;
            let answer = refusals.get(drawn).copied().unwrap_or(presented);
            drawn += 1;
            Ok(Ok(answer))
        })
        .unwrap();
        drop(output);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        (outcome, drawn)
    }

    /// Окно изменилось, пока кадр рисовался: человек видит тот же кадр со второй попытки, а журнал и счётчик
    /// отказов об этом не слышат.
    #[test]
    fn a_frame_the_window_outgrew_is_drawn_again_at_once() {
        assert_eq!(draw_against(&[]), (DrawOutcome::Queued, 1));
        assert_eq!(
            draw_against(&[Presented::Outdated]),
            (DrawOutcome::Queued, 2)
        );
    }

    /// Непринятый кадр показанным не называют: его рисуют в следующий раз.
    #[test]
    fn a_frame_refused_for_good_is_not_shown() {
        let delay = Duration::from_millis(16);
        let refusals = [
            (
                &[Presented::Outdated; 2][..],
                FrameDropReason::SurfaceOutdatedRecoveryFailed,
                2,
            ),
            (&[Presented::SurfaceLost], FrameDropReason::SurfaceLost, 1),
        ];
        for (refusals, reason, tries) in refusals {
            assert_eq!(
                draw_against(refusals),
                (DrawOutcome::Dropped(reason), tries)
            );
            let mut policy = DroppedFramePolicy::new(delay, 3);
            assert_eq!(
                policy.on_dropped(reason).action,
                DropAction::RetryAfter(delay)
            );
        }
    }

    /// Рисовать некуда: повтор тут же ничего не изменит, поэтому решает хозяин окна.
    #[test]
    fn without_a_target_the_frame_waits() {
        let mut tries = 0;
        let outcome = draw_until_accepted(|| {
            tries += 1;
            Ok(Err(NoFrame::Timeout))
        });
        assert_eq!(
            (outcome.unwrap(), tries),
            (DrawOutcome::Dropped(FrameDropReason::SurfaceTimeout), 1)
        );
    }
}
