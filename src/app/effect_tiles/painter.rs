//! Плитка на видеокарте: образец, на нём эффект.
use super::{
    TilePainter, TileShot,
    scene::{self, View},
};
use crate::{media::FramePicture, model::lut::sample_input};
use anyhow::Context as _;
use color::Lut;
use effect_catalog::{Comparison, Effect, Role, Scene};
use gpu::Texture;
use media_engine::{
    Gpu,
    effect_cost::EffectCost,
    render::{Exhibit, FrameRenderer, RenderPace, SamplePainter},
    time::MediaTime,
    timeline::{PixelSize, Timeline},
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

    fn tools(&mut self) -> &mut Tools {
        self.tools.get_or_insert_with(|| Tools {
            painter: SamplePainter::new(self.gpu.clone()),
            views: Vec::new(),
        })
    }
}

impl TilePainter for GpuTilePainter {
    fn paint(
        &mut self,
        effect: &Arc<Effect>,
        cost: EffectCost,
    ) -> anyhow::Result<TileShot<FramePicture>> {
        let size = self.size;
        let tools = self.tools();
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

    fn paint_lut(&mut self, table: &Arc<Lut>) -> anyhow::Result<TileShot<FramePicture>> {
        let size = self.size;
        let tools = self.tools();
        let sample = tools.view(View::Scene(Scene::default()), size)?;
        let after = tools
            .painter
            .paint_lut(&sample, size, table, sample_input(table))
            .with_context(|| format!("плитка таблицы {}", table.name()))?;
        Ok(TileShot {
            before: Some(FramePicture::Gpu(sample)),
            after: FramePicture::Gpu(after),
        })
    }

    fn paint_montage(
        &mut self,
        montage: &Timeline,
        at: MediaTime,
    ) -> anyhow::Result<TileShot<FramePicture>> {
        // Рисунков единицы, и каждый рисуется один раз: держать ради них второй рендер незачем.
        let mut renderer = FrameRenderer::new(self.gpu.clone(), RenderPace::Offline);
        let frame = renderer.render(montage, at, self.size)?;
        if let Some(issue) = frame.issues.into_iter().next() {
            return Err(issue.error).context("плитка рисунка");
        }
        Ok(TileShot {
            before: None,
            after: FramePicture::Gpu(frame.texture),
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
    use crate::test_support::{lut_named, sample_effect};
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

    #[test]
    fn a_table_is_drawn_on_the_picture_it_expects() {
        let mut painter = GpuTilePainter::new(gpu(), SIZE);
        let mut shown = |name: &str| {
            let shot = painter.paint_lut(&lut_named(name)).unwrap();
            assert!(shot.before.is_some());
            let FramePicture::Gpu(after) = &shot.after else {
                unreachable!("рисовала видеокарта");
            };
            read_texture(after).at(0.5, 0.05)
        };
        let bare = scene::draw(View::Scene(Scene::default()), [SIZE.width, SIZE.height]);
        let start = ((SIZE.height * 5 / 100 * SIZE.width + SIZE.width / 2) * 4) as usize;
        let same = shown("Teal and orange");
        for (seen, asked) in same.iter().zip(&bare[start..start + 3]) {
            assert!(seen.abs_diff(*asked) <= 2, "{same:?}");
        }
        // Таблица ничего не меняет, поэтому виден сам Log, который ей дали.
        assert_ne!(shown("SLog3SGamut3.CineToLC-709"), same);
    }
}
