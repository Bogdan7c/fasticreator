//! Плитка на видеокарте: образец, на нём эффект.
use super::{
    TilePainter, TileShot,
    scene::{self, View},
};
use crate::media::FramePicture;
use anyhow::Context as _;
use effect_catalog::{Comparison, Effect, Role};
use gpu::Texture;
use media_engine::{
    Gpu,
    effect_cost::EffectCost,
    render::{Exhibit, SamplePainter},
    timeline::PixelSize,
};
use std::sync::Arc;

/// Кадр, который изображает образец: радиус размытия и другие ручки в пикселях считают по нему.
const FRAME_WIDTH: u32 = 1920;

pub(crate) struct GpuTilePainter {
    gpu: Gpu,
    size: PixelSize,
    /// Собирается на первой плитке: вкладку эффектов могут и не открыть.
    tools: Option<Tools>,
}

struct Tools {
    painter: SamplePainter,
    views: Vec<(View, Texture)>,
}

impl GpuTilePainter {
    pub(crate) const fn new(gpu: Gpu, size: PixelSize) -> Self {
        Self {
            gpu,
            size,
            tools: None,
        }
    }
}

impl TilePainter for GpuTilePainter {
    fn paint(
        &mut self,
        effect: &Arc<Effect>,
        cost: EffectCost,
    ) -> anyhow::Result<TileShot<FramePicture>> {
        let size = self.size;
        let tools = self.tools.get_or_insert_with(|| Tools {
            painter: SamplePainter::new(self.gpu.clone()),
            views: Vec::new(),
        });
        let tile = effect.tile();
        let sample = tools.view(View::Scene(tile.scene), size)?;
        let incoming = match effect.role() {
            Role::Clip => None,
            Role::Cut => Some(tools.view(View::NextShot, size)?),
        };
        let exhibit = Exhibit {
            picture: &sample,
            incoming: incoming.as_ref(),
            progress: tile.progress,
            size,
            frame_width: FRAME_WIDTH,
        };
        let settings = effect.tile_settings();
        let after = tools
            .painter
            .paint(exhibit, &settings, cost)
            .with_context(|| format!("плитка эффекта {}", effect.id()))?;
        let before = (tile.comparison == Comparison::BeforeAndAfter).then_some(sample);
        Ok(TileShot {
            before: before.map(FramePicture::Gpu),
            after: FramePicture::Gpu(after),
        })
    }
}

impl Tools {
    fn view(&mut self, view: View, size: PixelSize) -> anyhow::Result<Texture> {
        if let Some((_, ready)) = self.views.iter().find(|(known, _)| *known == view) {
            return Ok(ready.clone());
        }
        let points = scene::draw(view, [size.width, size.height]);
        let texture = self.painter.upload(size, &points)?;
        self.views.push((view, texture.clone()));
        Ok(texture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::sample_effect;
    use effect_catalog::built_in;
    use media_engine::test_support::{gpu, read_texture};

    const SIZE: PixelSize = PixelSize {
        width: 160,
        height: 94,
    };

    #[test]
    fn every_tile_differs_from_the_bare_scene() {
        let mut painter = GpuTilePainter::new(gpu(), SIZE);
        let own = sample_effect();
        let own = own.settings().unwrap().effect();
        let drawn = built_in::effects()
            .iter()
            .chain(built_in::transitions())
            .chain([own]);
        for effect in drawn.filter(|effect| !effect.passes().is_empty()) {
            let shot = painter.paint(effect, EffectCost::BUILT_IN).unwrap();
            let FramePicture::Gpu(after) = &shot.after else {
                unreachable!("рисовала видеокарта");
            };
            let after = read_texture(after);
            let bare = scene::draw(View::Scene(effect.tile().scene), [SIZE.width, SIZE.height]);
            let points = (0..SIZE.height).flat_map(|y| (0..SIZE.width).map(move |x| [x, y]));
            let moved = points.filter(|[x, y]| {
                let start = ((y * SIZE.width + x) * 4) as usize;
                let at = |place, length| (f64::from(place) + 0.5) / f64::from(length);
                let shown = after.at(at(*x, SIZE.width), at(*y, SIZE.height));
                let parts = shown.iter().zip(&bare[start..start + 3]);
                parts.map(|(a, b)| a.abs_diff(*b)).max() > Some(8)
            });
            let share = moved.count() * 100 / (SIZE.width * SIZE.height) as usize;
            assert!(share >= 2, "{}: изменилось {share} % точек", effect.name());
            let asked = effect.tile().comparison == Comparison::BeforeAndAfter;
            assert_eq!(shot.before.is_some(), asked);
        }
    }
}
