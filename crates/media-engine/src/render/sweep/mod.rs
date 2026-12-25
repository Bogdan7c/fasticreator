//! Смаз движения: слой, который за время кадра успел сдвинуться, выглядит снятым на камеру.
//!
//! Слой рисуется во всех местах, где он побывал, пока затвор был открыт. Эффекты, маски и
//! непрозрачность берутся на момент самого кадра: смаз — про движение, а не про смену вида.
mod pass;
mod travel;

#[cfg(test)]
mod tests;

use super::{
    Assembly, ClipPicture, FrameRenderer, Scene,
    colour::Picture,
    effects,
    fusion::Chain,
    geometry::{self, MaskSpace, Placement, Stand},
    layers::Blending,
    letters::TextMoment,
    mask,
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{
        LayerShutter, Mask, MaskAnchor, PixelSize, TextContent, VisualClip, VisualContent,
        VisualStyle,
    },
};
use gpu::Image;
use pass::{Sweeping, SweptLook};
use travel::travel;

/// Через сколько пикселей пути ставить следующее место слоя: чаще глаз не различит.
const STEP: f64 = 1.5;
/// У титра с летящими буквами каждое место — это заново набранная картинка, а не одно чтение.
const LETTER_STEP: f64 = 2.5;
const MOST_LETTER_SAMPLES: usize = 48;

/// Что делал слой, пока затвор был открыт.
pub(super) struct Exposure {
    /// Моменты, в которые слой складывается; каждый — середина своей доли выдержки.
    times: Vec<MediaTime>,
    /// Движутся и сами буквы титра: картинка на каждом месте своя.
    letters_move: bool,
}

/// Готовый слой, которому осталось лечь на холст.
pub(super) struct Finished<'a> {
    pub(super) picture: Image,
    pub(super) source_size: (f64, f64),
    pub(super) style: &'a VisualStyle,
    pub(super) ground: &'a effects::Ground,
    /// Чего касаться накидке: маска во весь холст, если она есть.
    pub(super) canvas_mask: Option<Image>,
    pub(super) own_mask: Option<Image>,
}

/// Какая маска движется с клипом, а какая стоит в кадре.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskRide {
    WithPicture,
    /// Стоит в кадре. Сюда же попадает список, где есть и те и другие: разнять его нельзя, фигуры
    /// складываются и вычитаются по порядку.
    OnCanvas,
}

fn ride(masks: &[Mask]) -> MaskRide {
    if masks.iter().all(|mask| mask.anchor == MaskAnchor::Clip) {
        MaskRide::WithPicture
    } else {
        MaskRide::OnCanvas
    }
}

impl FrameRenderer {
    /// `None` — слой стоит, прыгнул или смаз ему не нужен: рисовать его обычным путём.
    pub(super) fn exposure(
        &mut self,
        scene: &Scene<'_>,
        clip: &VisualClip,
        source: &ClipPicture<'_>,
        source_size: (f64, f64),
    ) -> Option<Exposure> {
        let LayerShutter { most_samples, .. } = clip.shutter?;
        let open = clip.open_shutter(scene.at, scene.frame)?;
        let (project, output) = (scene.timeline.canvas, scene.output);
        let content: Option<&TextContent> = match source {
            ClipPicture::Text(content) => Some(content),
            _ => None,
        };
        let mut letters = |at| {
            content.map_or_else(Vec::new, |content| {
                self.texts.letters_at(content, at, project)
            })
        };
        let found = travel(open, scene.at, |at| {
            let style = clip.style.visual_at(at);
            if content.is_none() {
                let stand = Stand::of(source_size, &style, project, output);
                return stand.corners().map(Vec::from);
            }
            // От титра видны одни буквы: по пустым углам его картинки судить нельзя.
            let onto = geometry::onto_canvas(&style, project, output);
            let middle = [project.width, project.height].map(|side| f64::from(side) / 2.0);
            let places = letters(at).into_iter();
            places
                .map(|[x, y]| onto.apply([x - middle[0], y - middle[1]]))
                .collect()
        })?;
        let letters_move =
            content.is_some() && travel(found.open, scene.at, |at| Some(letters(at))).is_some();
        let (step, most) = if letters_move {
            (LETTER_STEP, MOST_LETTER_SAMPLES.min(most_samples as usize))
        } else {
            (STEP, most_samples as usize)
        };
        let count = ((found.pixels / step).ceil() as usize).clamp(2, most.max(2));
        Some(Exposure {
            times: travel::middles(found.open, count),
            letters_move,
        })
    }

    /// Маски клипа для смазанного слоя: на картинке и на холсте.
    pub(super) fn swept_masks(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        style: &VisualStyle,
        ground: &effects::Ground,
        placement: &Placement,
    ) -> Result<[Option<Image>; 2]> {
        let masks = clip.masks.at(assembly.scene.at);
        if ride(&masks) == MaskRide::OnCanvas {
            let space = MaskSpace::on_canvas(style, assembly.scene.timeline.canvas);
            let mask = self.clip_mask(assembly, clip, &space, &ground.objects)?;
            return Ok([None, mask]);
        }
        // Пока предмет не вырезан, клип виден целиком.
        if ground.objects.awaits(&masks) {
            return Ok([None, None]);
        }
        let size = placement.screen_size;
        let place = mask::Place {
            space: &ground.space,
            size,
            source: None,
            pixels_per_unit: placement.pixels_per_unit * f64::from(size.width)
                / f64::from(placement.picture_size.width),
            objects: &ground.objects,
        };
        let (passes, graph) = (&mut self.passes, &mut assembly.graph);
        Ok([self.masks.picture(passes, graph, &masks, &place)?, None])
    }

    pub(super) fn lay_swept(
        &mut self,
        assembly: &mut Assembly<'_>,
        canvas: Image,
        clip: &VisualClip,
        layer: &Finished<'_>,
        exposure: &Exposure,
        blending: Blending,
    ) -> Result<Image> {
        let (project, output) = (assembly.scene.timeline.canvas, assembly.scene.output);
        let stands: Vec<Stand> = exposure
            .times
            .iter()
            .map(|at| {
                let style = clip.style.visual_at(*at);
                Stand::of(layer.source_size, &style, project, output)
            })
            .collect();
        let look = SweptLook {
            opacity: layer.style.opacity,
            backdrop: assembly.scene.backdrop,
            on_picture: layer.own_mask,
            on_canvas: layer.canvas_mask,
        };
        let mut sweeping = Sweeping::new((canvas, output), &stands, look, blending);
        match &clip.content {
            VisualContent::Text(content) if exposure.letters_move => {
                for (at, stand) in exposure.times.iter().zip(&stands) {
                    let picture = self.title_at(assembly, clip, content, layer, *at)?;
                    let stand = std::slice::from_ref(stand);
                    sweeping.add(&mut self.passes, &mut assembly.graph, picture, stand)?;
                }
            }
            _ => {
                let (passes, graph) = (&mut self.passes, &mut assembly.graph);
                sweeping.add(passes, graph, layer.picture, &stands)?;
            }
        }
        Ok(sweeping.finish())
    }

    /// Титр с буквами на их местах в момент `at`, вместе с эффектами клипа.
    fn title_at(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: &VisualClip,
        content: &TextContent,
        layer: &Finished<'_>,
        at: MediaTime,
    ) -> Result<Image> {
        let (project, output): (PixelSize, PixelSize) =
            (assembly.scene.timeline.canvas, assembly.scene.output);
        let title = self.texts.picture(
            &mut self.passes,
            &mut assembly.graph,
            content,
            TextMoment {
                at,
                spoken_at: assembly.scene.at,
            },
            project,
            geometry::text_raster(layer.style, project, output),
        )?;
        let mut chain = Chain::over(Picture::on_screen(title.image), title.size);
        self.apply_effects(assembly, &mut chain, clip, layer.ground)?;
        // Об эффекте, который не получился, уже сказала картинка самого кадра.
        let (picture, _) = chain.finish(&mut self.passes, &mut assembly.graph)?;
        Ok(picture)
    }
}
