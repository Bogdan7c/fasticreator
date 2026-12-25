//! Клип, вырезанный картинкой другого клипа.
use super::{
    Assembly, Backdrop, ClipPath, FrameRenderer,
    mask::MASK_FORMAT,
    passes::{EMPTY_SLOTS, PassRequest, Shader, TRANSPARENT, canvas},
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{LayerMatte, MatteReading, VisualClip},
};
use gpu::{Image, Load};

/// Какая картинка-маска уже нарисована в этом кадре. Одну и ту же просят несколько клипов, а второй
/// раз читать её файл незачем.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MatteName {
    inside: ClipPath,
    clips: Vec<u64>,
    at: MediaTime,
}

/// Маски этого кадра: их единицы, поэтому хватает списка.
#[derive(Default)]
pub(super) struct DrawnMattes(Vec<(MatteName, Image)>);

impl FrameRenderer {
    /// Маска слоя `mask` вместе с картинкой, которой клип вырезан. Вырезать нечем — маска прежняя.
    pub(super) fn matted<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        clip: &'timeline VisualClip,
        mask: Option<Image>,
    ) -> Result<Option<Image>> {
        let Some(matte) = clip.matte.as_deref() else {
            return Ok(mask);
        };
        let picture = self.matte_picture(assembly, matte)?;
        let output = assembly.scene.output;
        let target = assembly.graph.canvas(output.into(), MASK_FORMAT);
        let mut slots = EMPTY_SLOTS;
        slots[0] = [
            f32::from(mask.is_some()),
            f32::from(matte.reading == MatteReading::Brightness),
            f32::from(matte.is_inverted),
            0.0,
        ];
        let request = PassRequest {
            label: "Matte",
            shader: Shader::Matte,
            target,
            load: Load::Clear(TRANSPARENT),
            first: picture,
            second: mask,
            slots: &slots,
        };
        self.passes.add(&mut assembly.graph, request)?;
        Ok(Some(target))
    }

    /// Картинка-маска на своём пустом холсте.
    fn matte_picture<'timeline>(
        &mut self,
        assembly: &mut Assembly<'timeline>,
        matte: &'timeline LayerMatte,
    ) -> Result<Image> {
        let clips = matte.tracks.iter().flat_map(|track| &track.clips);
        let name = MatteName {
            inside: assembly.scene.inside.clone(),
            clips: clips.map(|clip| clip.id).collect(),
            at: assembly.scene.at,
        };
        let mut drawn = assembly.mattes.0.iter();
        if let Some((_, picture)) = drawn.find(|(known, _)| *known == name) {
            return Ok(*picture);
        }
        let mut picture = canvas(&mut assembly.graph, assembly.scene.output);
        assembly.graph.clear(picture, TRANSPARENT);
        // Под маской не чёрный кадр, а пустота.
        let backdrop = std::mem::replace(&mut assembly.scene.backdrop, Backdrop::Unknown);
        let laid = matte.tracks.iter().try_fold(picture, |under, track| {
            self.draw_track(assembly, under, track)
        });
        assembly.scene.backdrop = backdrop;
        picture = laid?;
        assembly.mattes.0.push((name, picture));
        Ok(picture)
    }
}
