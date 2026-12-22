//! Слои звуковых эффектов: один слой меняет общий звук всех дорожек под ним.
//!
//! Эффектам нужен звук вперёд, поэтому слой держит под собой свою стопку читателей.
use super::{
    Faults, GAIN_STEP, Scene, Stack,
    effects::{EffectRun, Heard, Request},
    passed_share,
};
use crate::{error::Result, time::MediaTime, timeline::AudioLayer};

/// Место слоя в стопке: высота дорожки и порядок на ней.
type Position = (usize, usize);

/// Докуда слышна стопка дорожек.
#[derive(Clone, Copy)]
pub(super) enum Ceiling {
    /// Весь монтаж.
    Open,
    /// Всё, что лежит под этим слоем.
    Under(Position),
}

impl Ceiling {
    pub(super) fn covers_clip(self, height: usize) -> bool {
        match self {
            Self::Open => true,
            Self::Under((layer_height, _)) => height < layer_height,
        }
    }

    fn covers_layer(self, position: Position) -> bool {
        match self {
            Self::Open => true,
            Self::Under(layer) => position < layer,
        }
    }
}

/// Кусок, на всём протяжении которого сверху лежит один и тот же слой.
pub(super) struct Stretch<'a> {
    pub(super) end: i64,
    pub(super) layer: Option<(Position, &'a AudioLayer)>,
}

pub(super) fn next_stretch<'a>(
    scene: Scene<'a>,
    ceiling: Ceiling,
    at: i64,
    end: i64,
    faults: &Faults,
) -> Stretch<'a> {
    let mut stretch = Stretch { end, layer: None };
    for (index, layer) in scene.timeline.audio_layers.iter().enumerate() {
        let position = (layer.height, index);
        if !ceiling.covers_layer(position) || faults.is_broken(layer.id) {
            continue;
        }
        let (from, to) = scene.samples(layer.range);
        for edge in [from, to] {
            if edge > at {
                stretch.end = stretch.end.min(edge);
            }
        }
        let is_topmost = stretch.layer.is_none_or(|(topmost, _)| position > topmost);
        if (from..to).contains(&at) && is_topmost {
            stretch.layer = Some((position, layer));
        }
    }
    stretch
}

/// Слой, который сейчас звучит.
#[derive(Default)]
pub(super) struct OpenLayer {
    beneath: Stack,
    effects: EffectRun,
}

impl OpenLayer {
    /// Стопка дорожек под слоем.
    pub(super) fn beneath(&mut self) -> &mut Stack {
        &mut self.beneath
    }

    /// Записывает в `target` звук под слоем, изменённый его эффектами.
    pub(super) fn read(
        &mut self,
        scene: Scene<'_>,
        position: Position,
        layer: &AudioLayer,
        start: i64,
        target: &mut [f32],
        faults: &mut Faults,
    ) -> Result<()> {
        let request = Request {
            format: scene.format,
            effects: &layer.effects,
            origin: MediaTime::ZERO,
            start,
            length: target.len(),
        };
        let beneath = &mut self.beneath;
        let heard = self.effects.read(&request, |at, portion| {
            beneath.render(scene, Ceiling::Under(position), at, portion, faults);
            Ok(())
        })?;
        blend(scene, layer, start, &heard, target);
        Ok(())
    }
}

/// Смешивает исходный звук с обработанным: по краям слоя его сила нарастает и убывает.
fn blend(scene: Scene<'_>, layer: &AudioLayer, start: i64, heard: &Heard, target: &mut [f32]) {
    let rate = scene.format.sample_rate;
    let step = GAIN_STEP * scene.channels();
    for (index, block) in target.chunks_mut(step).enumerate() {
        let at = MediaTime::from_samples(start + (index * GAIN_STEP) as i64, rate);
        let gain = layer.style.gain_at(at);
        let strength = strength_at(layer, at);
        let part = index * step..index * step + block.len();
        let before = &heard.untouched[part.clone()];
        let after = &heard.processed[part];
        for ((sum, before), after) in block.iter_mut().zip(before).zip(after) {
            *sum = before + (after * gain - before) * strength;
        }
    }
}

fn strength_at(layer: &AudioLayer, at: MediaTime) -> f32 {
    let inside = at.saturating_sub(layer.range.start);
    let left = layer.range.end.saturating_sub(at);
    (passed_share(inside, layer.fade_in) * passed_share(left, layer.fade_out)) as f32
}
