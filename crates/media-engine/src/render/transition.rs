//! Переходы между клипами одной дорожки.
use super::{
    Assembly, FrameRenderer,
    catalog::{self, Subject},
    colour::Picture,
    fusion::Chain,
    geometry,
    layers::{Blending, Layer},
    passes::{self, TRANSPARENT},
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{BlendMode, Transition, VisualClip, VisualTrack},
};
use gpu::Image;

impl FrameRenderer {
    /// Каждая сторона перехода рисуется на своём холсте, затем эффект каталога их сводит.
    pub(super) fn draw_transition<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        transition: &Transition,
        clips: [&'timeline VisualClip; 2],
    ) -> Result<Image> {
        // У перехода свой темп: половина времени — ещё не половина пути.
        let progress = transition
            .settings
            .progress(passed(transition, assembly.scene.at));
        let sides = clips.map(|clip| {
            let side = passes::canvas(&mut assembly.graph, assembly.scene.output);
            assembly.graph.clear(side, TRANSPARENT);
            // На своём холсте смешивать не с чем: режим подействует, когда ляжет весь переход.
            self.draw_clip(assembly, side, clip, Blending::One(BlendMode::Normal))
        });
        let layer = Layer {
            picture: self.join(assembly, transition, sides, progress)?,
            mask: None,
            slots: geometry::full_canvas_slots(),
        };
        let blending = Blending::Between {
            outgoing: clips[0].blend,
            incoming: clips[1].blend,
            progress,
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
            &transition.settings.on_the_way(progress),
            transition.cost,
            subject,
        )?;
        let (joined, errors) = chain.finish(&mut self.passes, &mut assembly.graph)?;
        if errors.is_empty() {
            return Ok(joined);
        }
        for error in errors {
            assembly.report(transition.outgoing, error);
        }
        Ok(if progress < 0.5 { outgoing } else { incoming })
    }
}

/// Переход, который идёт в момент `at`, вместе с обоими клипами.
pub(super) fn active(
    track: &VisualTrack,
    at: MediaTime,
) -> Option<(&Transition, &VisualClip, &VisualClip)> {
    let transition = track
        .transitions
        .iter()
        .find(|transition| transition.range.contains(at))?;
    let find = |id| track.clips.iter().find(|clip| clip.id == id);
    Some((
        transition,
        find(transition.outgoing)?,
        find(transition.incoming)?,
    ))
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
