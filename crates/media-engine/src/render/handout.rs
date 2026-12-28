//! Готовый кадр для чужой программы: единственное место, где картинка целиком уходит в память процессора.
//!
//! Читать видеопамять процессором в редакторе нельзя (`gpu.read_texture` есть только у тестов), и этот путь того правила не
//! отменяет. Он уже: берёт только кадр, который нарисовал [`FrameRenderer`](super::FrameRenderer), только не больше
//! разрешённого и только по просьбе того, кто живёт в другом процессе. Проигрыватель и окно сюда не заходят: своего
//! `Handout` у них нет, а их кадр остаётся в видеопамяти.
use super::RenderedFrame;
use crate::error::{EngineError, Result};
use gpu::{ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice};
use std::{num::NonZeroU64, sync::Arc, time::Duration};

/// Байтов на одну точку отданной картинки.
const POINT: u64 = 4;
/// Сторона рабочей группы шейдера.
const GROUP: u32 = 8;
/// Дольше исправная видеокарта одну картинку не переписывает. Не настройка: это не темп, а сторож от повисшего драйвера, из
/// которого поток клиентов иначе не вышел бы никогда. Обычное ожидание — миллисекунды.
const PATIENCE: Duration = Duration::from_secs(20);

/// Сколько точек разрешено отдать одной картинкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MostPoints(pub NonZeroU64);

/// Переписывает кадры в память. Собирают его, когда кадр попросили впервые.
pub struct Handout {
    gpu: Gpu,
    pack: ComputePipeline,
}

impl Handout {
    pub fn build(gpu: &Gpu) -> Result<Self> {
        let pack = gpu.create_compute_pipeline(&ComputeSpec {
            label: "handout.wgsl",
            wgsl: include_str!("shaders/handout.wgsl"),
            entry: "main",
        })?;
        Ok(Self {
            gpu: gpu.clone(),
            pack,
        })
    }

    /// Точки кадра строками сверху вниз, без пропусков, по четыре байта на каждую. Ждёт видеокарту, поэтому зовут это из потока,
    /// который никого не держит.
    pub fn take(&self, frame: &RenderedFrame, most: MostPoints) -> Result<Arc<[u8]>> {
        let size = frame.size;
        let points = u64::from(size.width) * u64::from(size.height);
        if points > most.0.get() {
            return Err(EngineError::InvalidRequest(format!(
                "картинка на {points} точек больше разрешённых {}",
                most.0
            )));
        }
        let packed = self.gpu.create_storage(Purpose::Picture, points * POINT)?;
        let mut recorder = self.gpu.recorder()?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.pack,
            textures: &[&frame.texture],
            buffers: &[&packed],
            parameters: &[],
            groups: [size.width.div_ceil(GROUP), size.height.div_ceil(GROUP), 1],
        })?;
        let whole = Slice {
            buffer: &packed,
            offset: 0,
        };
        let download = recorder.download(whole, points * POINT)?;
        let submission = recorder.submit()?;
        Ok(download.read(&self.gpu, submission, PATIENCE)?.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        render::{FrameRenderer, RenderPace},
        test_support::{clip, gpu, quadrants, range, segment, timeline},
        time::MediaTime,
        timeline::{PixelSize, Timeline, VisualContent, VisualStyle},
    };

    /// Четыре разноцветные четверти: перепутанные строки, стороны или каналы видно сразу.
    fn striped() -> Timeline {
        let content = VisualContent::Media(segment(quadrants(), 0.0));
        let mut shown = clip(1, content, VisualStyle::default());
        shown.range = range(0.0, 1.0);
        timeline(vec![vec![shown]])
    }

    #[test]
    fn the_taken_picture_is_the_frame_itself() {
        let gpu = gpu();
        let timeline = striped();
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let handout = Handout::build(&gpu).unwrap();
        // Стороны не кратны рабочей группе: последние точки тоже доходят.
        for (width, height) in [(64, 40), (37, 21), (1, 1)] {
            let size = PixelSize { width, height };
            let frame = renderer.render(&timeline, MediaTime::ZERO, size).unwrap();
            let most = MostPoints(NonZeroU64::new(64 * 40).unwrap());
            let taken = handout.take(&frame, most).unwrap();
            assert_eq!(*taken, *gpu.read_texture(&frame.texture).unwrap().bytes);
        }
    }

    #[test]
    fn a_picture_above_the_limit_is_refused() {
        let gpu = gpu();
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let size = PixelSize {
            width: 64,
            height: 40,
        };
        let frame = renderer.render(&striped(), MediaTime::ZERO, size).unwrap();
        let handout = Handout::build(&gpu).unwrap();
        let most = MostPoints(NonZeroU64::new(64 * 40 - 1).unwrap());
        let refused = handout.take(&frame, most);
        assert!(matches!(refused, Err(EngineError::InvalidRequest(_))));
    }
}
