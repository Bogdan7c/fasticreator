//! Память, открытая процессору, при рисовании: занято то место, из которого видеокарта рисует на самом деле.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Strict, Toil, WAIT, open};
use gpu::*;

/// Заливает холст цветом, который лежит в начале подключённого места.
const PAINTING: &str = "
@group(0) @binding(0) var reading: sampler;
var<immediate> strength: f32;
@group(0) @binding(1) var<storage, read> colours: array<vec4f>;
@vertex fn place(@builtin(vertex_index) corner: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32(corner & 1u), f32(corner >> 1u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn paint() -> @location(0) vec4f { return colours[0] * strength; }";

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

fn to_bytes(colour: [f32; 4]) -> Vec<u8> {
    colour.iter().flat_map(|part| part.to_ne_bytes()).collect()
}

struct Lab {
    painting: Pipeline,
    toil: Toil,
    screen: Texture,
    /// Два места с цветами.
    colours: HostInput,
    /// Шаг между местами.
    step: u64,
    gpu: Strict,
}

impl Lab {
    fn open() -> Self {
        let gpu = open();
        let painting = gpu
            .create_pipeline(&PipelineSpec {
                label: "заливка",
                wgsl: PAINTING,
                vertex_entry: "place",
                fragment_entry: "paint",
                vertices: None,
                topology: Topology::TriangleStrip,
                blend: Blend::Replace,
                target: Format::Rgba8,
            })
            .unwrap();
        let step = gpu.part_step().next_multiple_of(16);
        Self {
            painting,
            toil: Toil::new(&gpu),
            screen: gpu
                .create_texture(Purpose::Picture, Size::new(1, 1), Format::Rgba8)
                .unwrap(),
            colours: gpu.create_host_input(Purpose::Table, step * 2).unwrap(),
            step,
            gpu,
        }
    }

    fn write(&self, place: u64, colour: [f32; 4]) -> HostAccess {
        let offset = place * self.step;
        self.colours
            .write(&self.gpu, offset, &to_bytes(colour))
            .unwrap()
    }

    fn part(&self, place: u64) -> Buffer {
        let from = place * self.step;
        self.colours.buffer().part(from..from + 16).unwrap()
    }

    /// Рисует цветом с места `bound`, но не сразу: сначала видеокарта долго занята другим.
    fn paint_late(&self, prepared: &Buffer, bound: &Buffer) -> Submission {
        let mut recorder = self.gpu.recorder().unwrap();
        self.toil.record(8_000_000, |pass| recorder.dispatch(pass));
        recorder.prepare_buffers(&[prepared]);
        let mut pass = recorder.pass(&self.screen, Load::Clear([0.0; 4]), &[]);
        pass.set_pipeline(&self.painting);
        pass.set_parameters(&1.0f32.to_ne_bytes()).unwrap();
        pass.bind_buffers(&[bound]).unwrap();
        pass.draw(4);
        drop(pass);
        recorder.submit().unwrap()
    }
}

/// Подготовить можно одно место, а рисовать из соседнего: память у них одна. Занято то, из которого рисуют.
#[test]
fn the_place_that_is_drawn_from_is_busy() {
    let lab = Lab::open();
    for place in [0, 1] {
        assert_eq!(lab.write(place, RED), HostAccess::Done);
    }
    let submission = lab.paint_late(&lab.part(0), &lab.part(1));
    assert_eq!(lab.write(1, GREEN), HostAccess::Busy);
    assert!(!lab.gpu.is_finished(submission).unwrap());
    assert_eq!(
        lab.gpu.wait_for(submission, WAIT).unwrap(),
        Readiness::Ready
    );
    let painted = lab.gpu.read_texture(&lab.screen).unwrap();
    assert_eq!(painted.bytes, [255, 0, 0, 255]);
    assert_eq!(lab.write(1, GREEN), HostAccess::Done);
}
