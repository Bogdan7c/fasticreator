//! Накидка на слое: рука, которая проходит перед поверхностью, закрывает и то, что на ней лежит, а
//! само оно выглядит снятым вместе с ней.
use super::{
    geometry::shader_rows,
    mask::MASK_FORMAT,
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
    settle::{Footage, Settling, light_texture},
};
use crate::{
    error::{EngineError, Result},
    timeline::{PixelSize, Veil, VeilSight},
    veils::{Laid, SIDE, laid_on, whole_view},
};
use gpu::{Format, Graph, Image, Load, Purpose, Size, Texture};
use projection::{Projection, Quad};
use std::{collections::HashMap, sync::Arc};

/// Накидку, которой ещё нет, ищем на диске не на каждом кадре.
const FRAMES_BETWEEN_LOOKS: u32 = 15;

struct Known {
    veil: Arc<Veil>,
    /// `None` — её ещё не посчитали.
    laid: Option<Laid>,
    /// Сколько кадров назад её искали.
    looked: u32,
    /// Последний показанный кадр. Внутренний `None` — на нём не закрыто ничего.
    shown: Option<(usize, Option<Texture>)>,
    /// Свет последнего показанного кадра. Внутренний `None` — обычный.
    lit: Option<(usize, Option<Texture>)>,
}

/// Открытые накидки по клипам.
#[derive(Default)]
pub(super) struct VeilCache {
    known: HashMap<u64, Known>,
    /// Накидка, которую не прочесть, и клип под нею.
    trouble: Option<(u64, EngineError)>,
    /// Кадр идёт в готовый файл, и клип без своей накидки в нём — ошибка.
    is_strict: bool,
}

impl VeilCache {
    /// Дальше накидки обязаны быть готовы на каждом кадре.
    pub(super) const fn demand_ready(&mut self) {
        self.is_strict = true;
    }

    pub(super) const fn is_strict(&self) -> bool {
        self.is_strict
    }

    pub(super) fn clear(&mut self) {
        self.known.clear();
    }

    /// На какой клип и почему накидка в этом кадре не легла, хотя и была. Второй раз о том же не говорят.
    pub(super) const fn take_trouble(&mut self) -> Option<(u64, EngineError)> {
        self.trouble.take()
    }

    /// Ждут ли накидку этого клипа: её искали и не нашли. Если закрытое на его поверхности узнать не по чему, ждать нечего.
    pub(super) fn awaits(&self, clip: u64) -> bool {
        self.known
            .get(&clip)
            .is_some_and(|known| known.laid.is_none())
    }

    /// Маска клипа вместе с тем, что его закрывает. Нечему закрывать — маска прежняя.
    pub(super) fn covered(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        (clip, veil, sight): (u64, &Arc<Veil>, &VeilSight),
        mask: Option<Image>,
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Option<Image>> {
        let Some(cover) = self.cover_at(passes, clip, veil, sight)? else {
            return Ok(mask);
        };
        let (width, height) = (f64::from(project.width), f64::from(project.height));
        let on_canvas = whole_view(&sight.on_frame)
            .map(|view| view.map(|[x, y]| [x / width + 0.5, y / height + 0.5]));
        let square = Quad([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        let Some(to_view) = on_canvas.and_then(|view| Projection::between(&view, &square)) else {
            return Ok(mask);
        };
        let cover = graph.external(&cover);
        let target = graph.canvas(output.into(), MASK_FORMAT);
        let mut slots = EMPTY_SLOTS;
        slots[..3].copy_from_slice(&shader_rows(&to_view));
        slots[3][0] = if mask.is_some() { 1.0 } else { 0.0 };
        let request = PassRequest {
            label: "Veil",
            shader: Shader::Veil,
            target,
            load: Load::Clear(TRANSPARENT),
            first: cover,
            second: mask,
            slots: &slots,
        };
        passes.add(graph, request)?;
        Ok(Some(target))
    }

    /// Холст с одним этим клипом, каким его сняла бы камера. Накидки ещё нет — холст прежний.
    pub(super) fn settled(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        (clip, veil, sight): (u64, &Arc<Veil>, &VeilSight),
        layer: Image,
        (project, output): (PixelSize, PixelSize),
    ) -> Result<Image> {
        let Some((known, frame)) = self.known_at(clip, veil, sight) else {
            return Ok(layer);
        };
        let Some(Laid::Ready(open)) = &known.laid else {
            return Ok(layer);
        };
        let light = match &known.lit {
            Some((lit, texture)) if *lit == frame => texture.clone(),
            _ => {
                let gains = open.gains(frame);
                let texture = gains.map(|gains| light_texture(passes.gpu(), &gains));
                texture.transpose()?
            }
        };
        let footage = Footage {
            frames: &veil.frames,
            frame,
            shutter: open.shutter,
            softness: open.softness(frame),
            light: light.clone(),
        };
        known.lit = Some((frame, light));
        let settling = Settling::new(&footage, sight, project, output);
        settling.apply(passes, graph, layer, output)
    }

    /// Открытая накидка клипа и номер её кадра. `None` — её ещё не посчитали или не будет вовсе.
    fn known_at(
        &mut self,
        clip: u64,
        veil: &Arc<Veil>,
        sight: &VeilSight,
    ) -> Option<(&mut Known, usize)> {
        let known = self.known.entry(clip).or_insert_with(|| Known::new(veil));
        if !Arc::ptr_eq(&known.veil, veil) {
            if known.veil == *veil {
                // Монтаж собрали заново: возможно, как раз потому, что накидка готова.
                known.veil = veil.clone();
                known.looked = FRAMES_BETWEEN_LOOKS;
            } else {
                *known = Known::new(veil);
            }
        }
        if known.laid.is_none() {
            known.looked += 1;
            if known.looked >= FRAMES_BETWEEN_LOOKS {
                known.looked = 0;
                known.laid = laid_on(veil).unwrap_or_else(|error| {
                    self.trouble = Some((clip, error));
                    None
                });
            }
        }
        let Some(Laid::Ready(open)) = &known.laid else {
            return None;
        };
        let frame = open.frame_at(sight.moment)?;
        Some((known, frame))
    }

    fn cover_at(
        &mut self,
        passes: &Passes,
        clip: u64,
        veil: &Arc<Veil>,
        sight: &VeilSight,
    ) -> Result<Option<Texture>> {
        let Some((known, frame)) = self.known_at(clip, veil, sight) else {
            return Ok(None);
        };
        if let Some((shown, texture)) = &known.shown
            && *shown == frame
        {
            return Ok(texture.clone());
        }
        let size = Size {
            width: SIDE as u32,
            height: SIDE as u32,
        };
        let gpu = passes.gpu();
        let cover = match &known.laid {
            Some(Laid::Ready(open)) => open.cover(frame),
            _ => None,
        };
        let texture = cover
            .map(|cover| gpu.upload_texture(Purpose::Table, size, Format::R8, &cover, SIDE))
            .transpose()?;
        known.shown = Some((frame, texture.clone()));
        Ok(texture)
    }
}

impl Known {
    fn new(veil: &Arc<Veil>) -> Self {
        Self {
            veil: veil.clone(),
            laid: None,
            looked: FRAMES_BETWEEN_LOOKS,
            shown: None,
            lit: None,
        }
    }
}
