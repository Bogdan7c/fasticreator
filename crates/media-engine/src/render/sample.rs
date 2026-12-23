//! Эффект на готовой картинке, без монтажа: плитка каталога и проба рисуют его одинаково.
use super::{
    SCREEN_FORMAT,
    catalog::{self, Subject},
    colour::Picture,
    fusion::{Chain, RenderPace},
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
};
use crate::{
    effect_cost::EffectCost,
    error::{EngineError, Result},
    timeline::PixelSize,
};
use effect_catalog::Settings;
use gpu::{CanvasPool, Format, Gpu, Graph, Image, Load, Purpose, ShaderOrigin, Texture};

/// Момент, в котором показан эффект со своим движением: в самом начале его ещё может не быть.
const SHOWN_AT: f64 = 1.0;

/// Картинка, на которую кладут один эффект.
pub(super) struct Sample {
    pub(super) picture: Picture,
    pub(super) size: PixelSize,
    /// Сколько точек этой картинки занимает точка кадра: ручки в пикселях считают по кадру.
    pub(super) pixels_per_unit: f64,
}

impl Sample {
    /// Кладёт эффект и отдаёт результат вместе с ошибками шейдеров.
    pub(super) fn with(
        self,
        settings: &Settings,
        cost: EffectCost,
        passes: &mut Passes,
        graph: &mut Graph,
    ) -> Result<(Image, Vec<EngineError>)> {
        let mut chain = Chain::over(self.picture, self.size);
        chain.set_time(SHOWN_AT);
        let subject = Subject {
            original: Some(self.picture),
            pixels_per_unit: self.pixels_per_unit,
        };
        catalog::push(&mut chain, passes, graph, settings, cost, subject)?;
        chain.finish(passes, graph)
    }
}

/// Рисует эффекты на образцах для каталога.
pub struct SamplePainter {
    passes: Passes,
    canvases: CanvasPool,
}

impl SamplePainter {
    pub fn new(gpu: Gpu) -> Self {
        Self {
            passes: Passes::new(gpu, ShaderOrigin::Embedded, RenderPace::Offline),
            canvases: CanvasPool::default(),
        }
    }

    /// Образец из непрозрачных точек RGBA, строка за строкой.
    pub fn upload(&self, size: PixelSize, points: &[u8]) -> Result<Texture> {
        let stride = size.width as usize * 4;
        let gpu = self.passes.gpu();
        Ok(gpu.upload_texture(Purpose::Source, size.into(), Format::Rgba8, points, stride)?)
    }

    /// Образец с эффектом. `frame_width` — ширина кадра, который изображает образец: радиус в
    /// пикселях на маленькой картинке станет настолько же меньше.
    pub fn paint(
        &mut self,
        sample: &Texture,
        size: PixelSize,
        frame_width: u32,
        settings: &Settings,
        cost: EffectCost,
    ) -> Result<Texture> {
        let mut graph = Graph::default();
        let picture = Sample {
            picture: Picture::on_screen(graph.external(sample)),
            size,
            pixels_per_unit: f64::from(size.width) / f64::from(frame_width.max(1)),
        };
        let (result, failures) = picture.with(settings, cost, &mut self.passes, &mut graph)?;
        if let Some(failure) = failures.into_iter().next() {
            return Err(failure);
        }
        let gpu = self.passes.gpu();
        let shown = gpu.create_texture(Purpose::Picture, size.into(), SCREEN_FORMAT)?;
        let request = PassRequest {
            label: "Effect sample",
            shader: Shader::Screen,
            target: graph.external(&shown),
            load: Load::Clear(TRANSPARENT),
            first: result,
            second: None,
            slots: &EMPTY_SLOTS,
        };
        self.passes.add(&mut graph, request)?;
        graph.run(self.passes.gpu(), &mut self.canvases, |_| {})?;
        Ok(shown)
    }
}
