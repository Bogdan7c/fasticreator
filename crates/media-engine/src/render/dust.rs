//! Частицы: их состояние живёт в видеопамяти между кадрами, а кадр рисуется прямо из него.
//!
//! Состояние считается отдельной отправкой до сборки кадра, поэтому запись о нём никогда не обгоняет дело. Годится
//! ли готовое, решает отпечаток истории ([`History`]): правка в прошлом сама сдвигает место, откуда считать.
mod store;

use super::{
    Assembly, Backdrop, FrameRenderer, Scene,
    geometry::{self, Room},
    passes::{Shader, TRANSPARENT, canvas},
};
use crate::{
    error::Result,
    timeline::{
        DUST_COLORS, DustColoring, DustContent, DustLook, DustPlan, DustShape, PixelSize,
        STEPS_PER_SECOND, VisualClip, VisualStyle,
    },
};
use gpu::{Draw, Image, Load, Sampler};
use std::num::NonZeroU32;
pub(super) use store::DustStore;
use store::Standing;

/// Поля те же, что у `Look` в `dust.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    canvas: [f32; 4],
    count: [u32; 4],
    clock: [f32; 4],
    size: [f32; 4],
    life: [f32; 4],
    edge: [f32; 4],
    /// Где на своём холсте картинка частицы.
    picture: [f32; 4],
    colors: [[f32; 4]; DUST_COLORS],
}

/// Столько точек холста частицы закрашивают за одну отправку: см. такой же предел у копий.
const PIXELS_IN_A_BAND: f64 = 2.0e8;

impl FrameRenderer {
    /// Холст с частицами на показанный момент.
    pub(super) fn dust_picture<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        clip: &VisualClip,
        content: &'timeline DustContent,
        room: &Room,
    ) -> Result<Image> {
        let target = canvas(&mut assembly.graph, room.size);
        let path = assembly.path_to(clip.id);
        let scene = &assembly.scene;
        let standing = self.dust.standing(
            &mut self.passes,
            (&path, content, scene.now()),
            self.frame_number,
        )?;
        let graph = &mut assembly.graph;
        let (Some(copies), Some(grains)) = (NonZeroU32::new(standing.plan.crowd), &standing.grains)
        else {
            graph.clear(target, TRANSPARENT);
            return Ok(target);
        };
        let look = content.look_at(scene.now());
        let open = clip.open_shutter(scene.at, scene.frame);
        let open = open.map_or(0.0, |open| {
            content.passed(scene.near(open.start), scene.near(open.end))
        });
        let mut parameters = Parameters::of(&look, &standing, room, open);
        let picture = if look.shape == DustShape::Picture {
            self.particle_picture(assembly, content, &look, room)?
        } else {
            None
        };
        if let Some((_, place)) = &picture {
            parameters.picture = *place;
        }
        let graph = &mut assembly.graph;
        // Без своей картинки шейдер на неё не смотрит, но место под неё в нём есть всегда.
        let picture = picture.map(|(image, _)| image).unwrap_or_else(|| {
            let nothing = canvas(graph, NOTHING);
            graph.clear(nothing, TRANSPARENT);
            nothing
        });
        graph.draw(Draw {
            label: "Particles".to_owned(),
            pipeline: self.passes.pipeline(Shader::Dust, graph.format(target))?,
            target,
            load: Load::Clear(TRANSPARENT),
            inputs: vec![picture],
            sampler: Sampler::LINEAR,
            parameters: bytemuck::bytes_of(&parameters).to_vec(),
            vertices: 4,
            copies,
            buffers: vec![grains.clone()],
            bands: bands(&look, &standing.plan, room),
        });
        Ok(target)
    }

    /// Картинка каждой частицы и её место на этом холсте: середина и половины сторон, в долях. `None` —
    /// показать нечего.
    fn particle_picture<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        content: &'timeline DustContent,
        look: &DustLook,
        room: &Room,
    ) -> Result<Option<(Image, [f32; 4])>> {
        let now = assembly.scene.now();
        let Some([x, y, width, height]) = content.picture_place(now) else {
            return Ok(None);
        };
        let longest = width.max(height);
        if longest <= 0.0 || content.picture_tracks().is_empty() {
            return Ok(None);
        }
        let project = assembly.scene.timeline.canvas;
        // Весь кадр рисуется таким маленьким, чтобы картинка вышла с самую крупную частицу: лишние точки
        // мерцали бы, а холст один на всех.
        let largest = look.size * (1.0 + look.size_random) * look.size_end.max(1.0) * NEAREST;
        let points = (largest * room.pixels_per_unit).clamp(LEAST_PICTURE, MOST_PICTURE);
        let frame = [project.width, project.height].map(f64::from);
        let ratio = (points / longest).min(MOST_CANVAS / frame[0].max(frame[1]));
        let side = |units: f64| (units * ratio).ceil().max(1.0) as u32;
        let output = PixelSize {
            width: side(frame[0]),
            height: side(frame[1]),
        };
        let outer = (assembly.scene.output, assembly.scene.backdrop);
        (assembly.scene.output, assembly.scene.backdrop) = (output, Backdrop::Unknown);
        let empty = canvas(&mut assembly.graph, output);
        assembly.graph.clear(empty, TRANSPARENT);
        let mut tracks = content.picture_tracks().iter();
        let drawn = tracks.try_fold(empty, |under, track| {
            self.draw_track(assembly, under, track)
        });
        (assembly.scene.output, assembly.scene.backdrop) = outer;
        let place = [
            x / frame[0] + 0.5,
            y / frame[1] + 0.5,
            width / frame[0] / 2.0,
            height / frame[1] / 2.0,
        ];
        Ok(Some((drawn?, place.map(|share| share as f32))))
    }
}

/// Во сколько раз ближняя частица крупнее средней: ещё ближе она мылится, и это похоже на правду.
const NEAREST: f64 = 1.5;
/// Стороны картинки частицы и её холста в точках.
const LEAST_PICTURE: f64 = 8.0;
const MOST_PICTURE: f64 = 2048.0;
const MOST_CANVAS: f64 = 4096.0;
/// Самый маленький холст.
const NOTHING: PixelSize = PixelSize {
    width: 1,
    height: 1,
};

/// Холст частиц. Эффекты заглядывают за край кадра, а копиям нужна картинка целиком: им отдан весь кадр.
pub(super) fn room(scene: &Scene<'_>, clip: &VisualClip, style: &VisualStyle) -> Room {
    let project = scene.timeline.canvas;
    let is_plain = clip.copies.is_none() && clip.effects.at(scene.now()).is_empty();
    if is_plain {
        return geometry::boundless_room(style, project, scene.output);
    }
    let frame = [f64::from(project.width), f64::from(project.height)];
    geometry::drawn_room(frame, style, project, scene.output)
}

/// На сколько полос резать холст. Оценка сверху: живы все, и каждая самая крупная.
fn bands(look: &DustLook, plan: &DustPlan, room: &Room) -> NonZeroU32 {
    let side = (look.size * (1.0 + look.size_random) * look.size_end.max(1.0)
        + (look.depth_blur + look.softness * look.size) * 2.0)
        * room.pixels_per_unit;
    let whole = f64::from(room.size.width) * f64::from(room.size.height);
    let pixels = (side * side).min(whole) * f64::from(plan.crowd);
    let count = (pixels / PIXELS_IN_A_BAND).ceil().clamp(1.0, 4096.0);
    NonZeroU32::new(count as u32).unwrap_or(NonZeroU32::MIN)
}

impl Parameters {
    fn of(look: &DustLook, standing: &Standing, room: &Room, open: f64) -> Self {
        let (width, height) = room.extent.laid();
        let short = |numbers: [f64; 4]| numbers.map(|number| number as f32);
        let passed = f64::from(standing.clock.step) / STEPS_PER_SECOND as f64;
        let shape = match look.shape {
            DustShape::Soft => 0,
            DustShape::Disc => 1,
            DustShape::Square => 2,
            DustShape::Flake => 3,
            DustShape::Ring => 4,
            DustShape::Spark => 5,
            DustShape::Picture => 6,
        };
        let coloring = match look.coloring {
            DustColoring::OverLife => 0.0,
            DustColoring::Mixed => 1.0,
        };
        Self {
            canvas: short([
                width / 2.0,
                height / 2.0,
                room.pixels_per_unit,
                passed + standing.clock.ahead,
            ]),
            count: [
                standing.plan.crowd,
                standing.born,
                standing.plan.seed,
                shape,
            ],
            clock: short([
                standing.clock.ahead,
                open,
                look.camera.max(1.0),
                look.depth / 2.0,
            ]),
            size: short([look.size, look.size_random, look.size_end, look.stretch]),
            life: short([
                look.fade_in,
                look.fade_out,
                look.spin.to_radians(),
                look.tumble,
            ]),
            edge: short([look.softness, look.depth_blur, look.opacity, coloring]),
            picture: [0.0; 4],
            colors: *look.colors,
        }
    }
}

#[cfg(test)]
#[path = "dust_tests.rs"]
mod tests;
