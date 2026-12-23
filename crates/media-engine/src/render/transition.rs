//! Переходы между клипами одной дорожки.
use super::{
    Assembly, FrameRenderer,
    colour::Picture,
    effects,
    fusion::Chain,
    geometry,
    layers::{Blending, Layer},
    passes::{self, EMPTY_SLOTS, PassRequest, Shader, TRANSPARENT},
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{BlendMode, Transition, TransitionKind, VisualClip, VisualTrack},
};
use gpu::{Image, Load};

/// Самое сильное размытие перехода Blur в долях ширины кадра.
const WIDEST_BLUR: f64 = 0.05;

impl FrameRenderer {
    /// Каждая сторона перехода рисуется на своём холсте, затем шейдер их смешивает.
    pub(super) fn draw_transition<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        canvas: Image,
        transition: &Transition,
        clips: [&'timeline VisualClip; 2],
    ) -> Result<Image> {
        let progress = progress(transition, assembly.scene.at);
        let mut sides = clips.map(|clip| {
            let side = passes::canvas(&mut assembly.graph, assembly.scene.output);
            assembly.graph.clear(side, TRANSPARENT);
            // На своём холсте смешивать не с чем: режим подействует, когда ляжет весь переход.
            self.draw_clip(assembly, side, clip, Blending::One(BlendMode::Normal))
        });
        if transition.kind == TransitionKind::Blur {
            for side in &mut sides {
                *side = self.soften(assembly, *side, progress)?;
            }
        }
        let mixed = passes::canvas(&mut assembly.graph, assembly.scene.output);
        let mut slots = EMPTY_SLOTS;
        slots[0] = [
            number(transition.kind),
            progress,
            assembly.scene.output.width as f32 / assembly.scene.output.height.max(1) as f32,
            0.0,
        ];
        self.passes.add(
            &mut assembly.graph,
            PassRequest {
                label: "Transition",
                shader: Shader::Transition,
                target: mixed,
                load: Load::Clear(TRANSPARENT),
                first: sides[0],
                second: Some(sides[1]),
                slots: &slots,
            },
        )?;
        let layer = Layer {
            picture: mixed,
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

    /// Размывает сторону перехода Blur: сильнее всего она размыта на его середине.
    fn soften(&mut self, assembly: &mut Assembly<'_>, side: Image, progress: f32) -> Result<Image> {
        let size = assembly.scene.output;
        let share = (std::f64::consts::PI * f64::from(progress)).sin();
        let radius = f64::from(size.width) * WIDEST_BLUR * share;
        let mut chain = Chain::over(Picture::on_screen(side), size);
        for step in effects::blur(size, radius) {
            chain.push(&mut self.passes, &mut assembly.graph, step)?;
        }
        let (soft, errors) = chain.finish(&mut self.passes, &mut assembly.graph)?;
        errors.into_iter().next().map_or(Ok(soft), Err)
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

fn progress(transition: &Transition, at: MediaTime) -> f32 {
    let duration = transition.range.duration().as_secs_f64();
    let passed = at.saturating_sub(transition.range.start).as_secs_f64();
    if duration > 0.0 {
        (passed / duration).clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}

/// Номер перехода в `transition.wgsl`.
fn number(kind: TransitionKind) -> f32 {
    match kind {
        TransitionKind::CrossDissolve => 0.0,
        TransitionKind::FadeThroughBlack => 1.0,
        TransitionKind::FadeThroughWhite => 2.0,
        TransitionKind::WipeLeft => 3.0,
        TransitionKind::WipeRight => 4.0,
        TransitionKind::SlideLeft => 5.0,
        TransitionKind::SlideRight => 6.0,
        TransitionKind::PushUp => 7.0,
        TransitionKind::CircleOpen => 8.0,
        TransitionKind::ZoomIn => 9.0,
        TransitionKind::Blur => 10.0,
    }
}
