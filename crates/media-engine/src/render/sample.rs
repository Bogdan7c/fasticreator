//! Эффект на готовой картинке, без монтажа: плитка каталога и проба рисуют его одинаково.
use super::{
    SCREEN_FORMAT,
    catalog::{self, Subject},
    colour::Picture,
    effects,
    fusion::{Chain, RenderPace},
    lut::LutCache,
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
};
use crate::{
    effect_cost::EffectCost,
    error::{EngineError, Result},
    timeline::PixelSize,
};
use color::{Lut, LutInput};
use effect_catalog::{Role, Settings};
use gpu::{CanvasPool, Format, Gpu, Graph, Image, Load, Purpose, ShaderOrigin, Texture};
use std::sync::Arc;

/// Момент, в котором показан эффект со своим движением: в самом начале его ещё может не быть.
const SHOWN_AT: f64 = 1.0;

/// Картинка, на которую кладут один эффект.
pub(super) struct Sample {
    pub(super) picture: Picture,
    /// Приходящая картинка: без неё переход показать нельзя. Остальным эффектам она не мешает.
    pub(super) incoming: Option<Picture>,
    /// На какой доле пути показан переход.
    pub(super) progress: f32,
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
        if settings.effect().role() == Role::Cut {
            chain.set_progress(self.progress);
        }
        let subject = Subject {
            original: Some(self.picture),
            incoming: self.incoming,
            pixels_per_unit: self.pixels_per_unit,
        };
        let settings = settings.on_the_way(self.progress);
        catalog::push(&mut chain, passes, graph, &settings, cost, subject)?;
        chain.finish(passes, graph)
    }
}

/// Образец и то, как его показать.
#[derive(Clone, Copy)]
pub struct Exhibit<'a> {
    pub picture: &'a Texture,
    /// Вторая сторона перехода.
    pub incoming: Option<&'a Texture>,
    /// На какой доле пути показан переход.
    pub progress: f32,
    pub size: PixelSize,
    /// Ширина кадра, который изображает образец: радиус в пикселях на маленькой картинке станет
    /// настолько же меньше.
    pub frame_width: u32,
}

/// Рисует эффекты на образцах для каталога.
pub struct SamplePainter {
    passes: Passes,
    luts: LutCache,
    canvases: CanvasPool,
}

impl SamplePainter {
    pub fn new(gpu: Gpu) -> Self {
        Self {
            passes: Passes::new(gpu, ShaderOrigin::Embedded, RenderPace::Offline),
            luts: LutCache::default(),
            canvases: CanvasPool::default(),
        }
    }

    /// Образец из непрозрачных точек RGBA, строка за строкой.
    pub fn upload(&self, size: PixelSize, points: &[u8]) -> Result<Texture> {
        let stride = size.width as usize * 4;
        let gpu = self.passes.gpu();
        Ok(gpu.upload_texture(Purpose::Source, size.into(), Format::Rgba8, points, stride)?)
    }

    /// Образец с эффектом.
    pub fn paint(
        &mut self,
        exhibit: Exhibit<'_>,
        settings: &Settings,
        cost: EffectCost,
    ) -> Result<Texture> {
        let mut graph = Graph::default();
        let size = exhibit.size;
        let mut on_screen = |texture| Picture::on_screen(graph.external(texture));
        let picture = Sample {
            picture: on_screen(exhibit.picture),
            incoming: exhibit.incoming.map(on_screen),
            progress: exhibit.progress,
            size,
            pixels_per_unit: f64::from(size.width) / f64::from(exhibit.frame_width.max(1)),
        };
        let (result, failures) = picture.with(settings, cost, &mut self.passes, &mut graph)?;
        if let Some(failure) = failures.into_iter().next() {
            return Err(failure);
        }
        self.show(graph, result, size)
    }

    /// Образец с таблицей цвета во всю силу.
    pub fn paint_lut(
        &mut self,
        picture: &Texture,
        size: PixelSize,
        table: &Arc<Lut>,
        input: LutInput,
    ) -> Result<Texture> {
        let mut graph = Graph::default();
        let picture = Picture::on_screen(graph.external(picture));
        let mut chain = Chain::over(picture, size);
        let place = (&mut self.luts, self.passes.gpu(), &mut graph);
        let step = effects::lut_step(place, table, input, 1.0)?;
        chain.push(&mut self.passes, &mut graph, step)?;
        let (result, failures) = chain.finish(&mut self.passes, &mut graph)?;
        if let Some(failure) = failures.into_iter().next() {
            return Err(failure);
        }
        self.show(graph, result, size)
    }

    /// Рисует граф и отдаёт готовую картинку в цветах экрана.
    fn show(&mut self, mut graph: Graph, result: Image, size: PixelSize) -> Result<Texture> {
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
