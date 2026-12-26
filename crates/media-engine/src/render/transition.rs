//! Переходы между клипами одной дорожки.
use super::{
    Assembly, Backdrop, FrameRenderer,
    catalog::{self, Subject},
    colour::Picture,
    fusion::Chain,
    layers::{Blending, Layer},
    passes::{self, TRANSPARENT},
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{BlendMode, Sides, Transition, VisualClip, VisualTrack},
};
use gpu::Image;

impl FrameRenderer {
    /// Каждая сторона перехода рисуется на своём холсте, затем эффект каталога их сводит.
    pub(super) fn draw_transition<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        transition: &Transition,
        clips: [Option<&'timeline VisualClip>; 2],
    ) -> Result<Image> {
        // У перехода свой темп: половина времени — ещё не половина пути.
        let progress = transition
            .settings
            .progress(passed(transition, assembly.scene.at));
        // Стороны лягут на кадр вместе, когда эффект их сведёт.
        let backdrop = std::mem::replace(&mut assembly.scene.backdrop, Backdrop::Unknown);
        let sides = clips.map(|clip| {
            let side = passes::canvas(&mut assembly.graph, assembly.scene.output);
            assembly.graph.clear(side, TRANSPARENT);
            // На своём холсте смешивать не с чем: режим подействует, когда ляжет весь переход.
            let blending = Blending::One(BlendMode::Normal);
            clip.map_or(side, |clip| self.draw_clip(assembly, side, clip, blending))
        });
        assembly.scene.backdrop = backdrop;
        let picture = self.join(assembly, transition, sides, progress)?;
        let layer = Layer::whole(picture, assembly.scene.output);
        let blending = match clips.map(|clip| clip.map(|clip| clip.blend)) {
            [Some(outgoing), Some(incoming)] => Blending::Between {
                outgoing,
                incoming,
                progress,
            },
            [only, None] | [None, only] => Blending::One(only.unwrap_or_default()),
        };
        layer.lay(
            &mut self.passes,
            &mut assembly.graph,
            canvas,
            assembly.scene.output,
            blending,
        )
    }

    /// Сводит стороны в одну картинку. Негодный переход показывается простой склейкой, а сбой
    /// записывается за уходящим клипом.
    fn join(
        &mut self,
        assembly: &mut Assembly<'_>,
        transition: &Transition,
        [outgoing, incoming]: [Image; 2],
        progress: f32,
    ) -> Result<Image> {
        let output = assembly.scene.output;
        let project = assembly.scene.timeline.canvas;
        let subject = Subject {
            original: Some(Picture::on_screen(outgoing)),
            incoming: Some(Picture::on_screen(incoming)),
            // Ручки заданы в пикселях проекта: в просмотре и в экспорте переход одинаковый.
            pixels_per_unit: f64::from(output.width) / f64::from(project.width.max(1)),
        };
        let mut chain = Chain::over(Picture::on_screen(outgoing), output);
        chain.set_progress(progress);
        let since_start = assembly.scene.at.saturating_sub(transition.range.start);
        chain.set_time(since_start.as_secs_f64());
        catalog::push(
            &mut chain,
            &mut self.passes,
            &mut assembly.graph,
            (&transition.settings.on_the_way(progress), transition.cost),
            subject,
            // У перехода прошлого нет: описание такого и не пропустит.
            None,
        )?;
        let (joined, errors) = chain.finish(&mut self.passes, &mut assembly.graph)?;
        if errors.is_empty() {
            return Ok(joined);
        }
        // Простая склейка, а на краю клипа — сам клип.
        let (shown, clip) = match transition.sides {
            Sides::Both { outgoing: id, .. } if progress < 0.5 => (outgoing, id),
            Sides::Both { outgoing: id, .. } => (incoming, id),
            Sides::Entrance(id) => (incoming, id),
            Sides::Exit(id) => (outgoing, id),
        };
        for error in errors {
            assembly.report(clip, error);
        }
        Ok(shown)
    }
}

/// Переход, который идёт в момент `at`, вместе со своими клипами. Если нужного клипа нет, нет и
/// перехода.
pub(crate) fn active(
    track: &VisualTrack,
    at: MediaTime,
) -> Option<(&Transition, [Option<&VisualClip>; 2])> {
    let transition = track
        .transitions
        .iter()
        .find(|transition| transition.range.contains(at))?;
    let find = |id| track.clips.iter().find(|clip| clip.id == id);
    let ids = transition.sides.clips();
    let clips = ids.map(|id| id.and_then(find));
    let is_whole = clips.iter().flatten().count() == ids.iter().flatten().count();
    is_whole.then_some((transition, clips))
}

/// Какая доля времени перехода уже прошла.
fn passed(transition: &Transition, at: MediaTime) -> f32 {
    let duration = transition.range.duration().as_secs_f64();
    let passed = at.saturating_sub(transition.range.start).as_secs_f64();
    if duration > 0.0 {
        (passed / duration).clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}
