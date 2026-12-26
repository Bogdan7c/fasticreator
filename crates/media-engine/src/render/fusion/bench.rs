//! Стенд для тестов: цепочка на готовой картинке, без видео. Такие проверки идут и на
//! программном Vulkan.
use super::*;
use crate::{
    error::EngineError,
    render::{
        colour::Picture,
        effects,
        geometry::MaskSpace,
        lut::LutCache,
        machine::MachineStore,
        mask::MaskCache,
        object_mask::Objects,
        passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
    },
    test_support::gpu,
    timeline::{MaskedEffect, PixelSize, VideoEffect},
};
use gpu::{CanvasPool, Format, Graph, Load, Purpose, ShaderOrigin, Texture};
use std::time::{Duration, Instant};

pub(in crate::render) const SIZE: PixelSize = PixelSize {
    width: 64,
    height: 36,
};

pub(in crate::render) struct Bench {
    pub(in crate::render) passes: Passes,
    picture: Texture,
    canvases: CanvasPool,
}

pub(in crate::render) struct Drawn {
    pub(in crate::render) pixels: Vec<u8>,
    /// Проходов на саму цепочку.
    pub(in crate::render) passes: usize,
    pub(in crate::render) failures: Vec<EngineError>,
    /// Отправок видеокарте на весь кадр.
    pub(in crate::render) submissions: u32,
}

impl Drawn {
    pub(in crate::render) fn largest_gap(&self, other: &Self) -> u8 {
        let channels = self.pixels.iter().zip(&other.pixels);
        channels.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    }
}

impl Bench {
    pub(in crate::render) fn new(pace: RenderPace, shaders: ShaderOrigin) -> Self {
        let gpu = gpu();
        // Плавные цвета и полупрозрачный правый край: заметны и сдвиг, и ошибка в альфе.
        let pixels: Vec<u8> = (0..SIZE.height)
            .flat_map(|y| (0..SIZE.width).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let alpha = if x < 48 { 255 } else { 128 };
                let color = [x * 4, y * 7, 255 - x * 3].map(|value| value * alpha / 255);
                [color[0] as u8, color[1] as u8, color[2] as u8, alpha as u8]
            })
            .collect();
        let stride = SIZE.width as usize * 4;
        let picture = gpu
            .upload_texture(Purpose::Source, SIZE.into(), Format::Rgba8, &pixels, stride)
            .unwrap();
        Self {
            passes: Passes::new(gpu, shaders, pace),
            picture,
            canvases: CanvasPool::default(),
        }
    }

    /// Рисует цепочку поверх картинки и читает результат.
    pub(in crate::render) fn draw(
        &mut self,
        fill: impl FnOnce(&mut Chain, &mut Passes, &mut Graph, Picture),
    ) -> Drawn {
        let gpu = self.passes.gpu().clone();
        let mut graph = Graph::default();
        let picture = Picture::on_screen(graph.external(&self.picture));
        let mut chain = Chain::over(picture, SIZE);
        fill(&mut chain, &mut self.passes, &mut graph, picture);
        let (result, failures) = chain.finish(&mut self.passes, &mut graph).unwrap();
        let screen = gpu
            .create_texture(Purpose::Picture, SIZE.into(), Format::Rgba8)
            .unwrap();
        let target = graph.external(&screen);
        let request = PassRequest {
            label: "To screen",
            shader: Shader::Screen,
            target,
            load: Load::Clear(TRANSPARENT),
            first: result,
            second: None,
            slots: &EMPTY_SLOTS,
        };
        self.passes.add(&mut graph, request).unwrap();
        let report = graph.run(&gpu, &mut self.canvases, |_| {}).unwrap();
        let pixels = crate::test_support::read_texture(&screen).tight();
        Drawn {
            pixels,
            passes: report.executed - 1,
            failures,
            submissions: report.submissions,
        }
    }

    pub(in crate::render) fn effects(&mut self, list: &[VideoEffect]) -> Drawn {
        self.draw(|chain, passes, graph, _| {
            apply(chain, passes, graph, list);
        })
    }

    pub(super) fn steps(&mut self, steps: Vec<Step>) -> Drawn {
        self.draw(|chain, passes, graph, _| {
            for step in steps {
                chain.push(passes, graph, step).unwrap();
            }
        })
    }

    /// Рисует, пока фоновая сборка не уменьшит число проходов до `passes`.
    pub(super) fn wait_for_fusion(&mut self, list: &[VideoEffect], passes: usize) -> Drawn {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let drawn = self.effects(list);
            if drawn.passes == passes {
                return drawn;
            }
            assert!(Instant::now() < deadline, "склеенный шейдер не появился");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Эффекты без масок, пиксель картинки равен пикселю проекта.
pub(super) fn apply(
    chain: &mut Chain,
    passes: &mut Passes,
    graph: &mut Graph,
    list: &[VideoEffect],
) {
    let list: Vec<_> = list.iter().cloned().map(MaskedEffect::from).collect();
    let mut tools = effects::Tools {
        passes,
        luts: &mut LutCache::default(),
        machines: &mut MachineStore::default(),
        frame: 1,
        masks: &mut MaskCache::default(),
        graph,
    };
    let ground = effects::Ground {
        pixels_per_unit: 1.0,
        sides: [SIZE.width, SIZE.height].map(f64::from),
        space: MaskSpace::whole_frame(SIZE),
        objects: Objects::default(),
    };
    effects::apply(chain, &mut tools, &list, &ground).unwrap();
}
