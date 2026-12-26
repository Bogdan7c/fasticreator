//! Эффект на готовой картинке, без монтажа: плитка каталога и проба рисуют его одинаково.
use super::{
    SCREEN_FORMAT,
    catalog::{self, Recall, Subject},
    colour::Picture,
    effects,
    fusion::{Chain, RenderPace},
    lut::LutCache,
    machine::{MachineStore, Need},
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
};
use crate::{
    effect_cost::EffectCost,
    error::{EngineError, Result},
    timeline::{Past, PastClock, PixelSize, StillPast},
};
use color::{Lut, LutInput};
use effect_catalog::{Role, Settings};
use gpu::{CanvasPool, Format, Gpu, Graph, Image, Load, Purpose, ShaderOrigin, Texture};
use property::KnobValue;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Момент, в котором показан эффект со своим движением: в самом начале его ещё может не быть.
const SHOWN_AT: f64 = 1.0;
/// Дальше образец не считают, каким бы длинным ни был разбег: плитку ждёт весь каталог.
const MOST_STEPS: u32 = 240;

/// Картинка, на которую кладут один эффект.
pub(super) struct Sample {
    pub(super) picture: Picture,
    /// Приходящая картинка: без неё переход показать нельзя. Остальным эффектам она не мешает.
    pub(super) incoming: Option<Picture>,
    /// На какой доле пути показан переход.
    pub(super) progress: f32,
    pub(super) size: PixelSize,
    /// Стороны того же образца в точках кадра.
    pub(super) sides: [f64; 2],
    /// Сколько точек этой картинки занимает точка кадра: ручки в пикселях считают по кадру.
    pub(super) pixels_per_unit: f64,
}

impl Sample {
    /// Кладёт эффект и отдаёт результат вместе с ошибками шейдеров.
    pub(super) fn with(
        self,
        (settings, cost): (&Settings, EffectCost),
        passes: &mut Passes,
        machines: &mut MachineStore,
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
        let past = still(&settings);
        let need = past.as_ref().map(|past| Need {
            past,
            cost,
            sides: self.sides,
            frame: 1,
        });
        let standing = need.map(|need| machines.standing(passes, settings.effect(), need));
        let recall = standing.transpose()?.flatten().map(|standing| Recall {
            store: machines,
            standing,
        });
        let what = (&settings, cost);
        catalog::push(&mut chain, passes, graph, what, subject, recall)?;
        chain.finish(passes, graph)
    }
}

/// Прошлое эффекта с памятью, в котором ручки всегда стояли так, как сейчас.
pub(super) fn still(settings: &Settings) -> Option<Past> {
    let machine = settings.effect().machine()?;
    let mut warm_up = 0.0;
    if let Some(knob) = machine.warm_up() {
        let value = settings.value(knob).and_then(KnobValue::number);
        warm_up = f64::from(value.unwrap_or_default().max(0.0));
    }
    let done = (SHOWN_AT + warm_up) * f64::from(machine.steps_per_second());
    let mut mark = DefaultHasher::new();
    (
        settings.effect().fingerprint(),
        format!("{:?}", settings.values()),
    )
        .hash(&mut mark);
    Some(Past(Arc::new(StillPast {
        settings: settings.clone(),
        clock: PastClock {
            done: (done as u32).clamp(1, MOST_STEPS),
            part: 0.0,
        },
        steps_per_second: machine.steps_per_second(),
        print: mark.finish(),
    })))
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
    machines: MachineStore,
    canvases: CanvasPool,
}

impl SamplePainter {
    pub fn new(gpu: Gpu) -> Self {
        Self {
            passes: Passes::new(gpu, ShaderOrigin::Embedded, RenderPace::Offline),
            luts: LutCache::default(),
            machines: MachineStore::default(),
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
        let pixels_per_unit = f64::from(size.width) / f64::from(exhibit.frame_width.max(1));
        let picture = Sample {
            sides: [size.width, size.height].map(|side| f64::from(side) / pixels_per_unit),
            picture: on_screen(exhibit.picture),
            incoming: exhibit.incoming.map(on_screen),
            progress: exhibit.progress,
            size,
            pixels_per_unit,
        };
        let what = (settings, cost);
        let place = (&mut self.passes, &mut self.machines);
        let (result, failures) = picture.with(what, place.0, place.1, &mut graph)?;
        // Плитки рисуют редко, и держать их расчёт в видеопамяти незачем.
        self.machines.clear();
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
