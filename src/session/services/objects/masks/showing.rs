//! Каким предмет показали. Одно и то же выходит и от руки в окне, и от просьбы программы: точки и рамка кадра ложатся в документ долями картинки файла.
use crate::model::{
    ids::MaskId,
    mask::{ClueSide, MaskObject, MaskOwner, MaskTemplate, MaskVector, ObjectClue, ObjectEdge},
    project::{Clip, MaskEdit, PictureSpot},
    settings::FrameRate,
    time::Time,
};

/// Кому достанется показанное.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShownFor {
    /// Новой маске этого владельца.
    New(MaskOwner),
    /// Маске, которая уже есть.
    Known(MaskId),
}

impl ShownFor {
    /// Правка, которой предмет достаётся маске клипа. Показ меняет только показ: кадры, закрашенные кистью, и край — другие решения человека, и у прежней маски они остаются такими, какие в ней сейчас.
    /// Пока смотрели на кадр, их могли и поменять. `edge` — край, если его выбрали вместе с показом. `None` — такой маски на клипе больше нет.
    pub fn edit(
        self,
        clip: &Clip,
        object: MaskObject,
        edge: Option<ObjectEdge>,
    ) -> Option<MaskEdit> {
        Some(match self {
            Self::Known(mask) => {
                let now = clip.mask(mask)?.object()?;
                let object = MaskObject {
                    fixes: now.fixes.clone(),
                    edge: edge.unwrap_or(now.edge),
                    ..object
                };
                MaskEdit::Object { mask, object }
            }
            Self::New(owner) => {
                let object = MaskObject {
                    edge: edge.unwrap_or(object.edge),
                    ..object
                };
                let template = MaskTemplate::cut_out(object);
                let template = match clip.masks_of(owner) {
                    Some(stack) => template.joining(stack),
                    None => template,
                };
                MaskEdit::Add { owner, template }
            }
        })
    }
}

/// Почему предмет здесь не поправить точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRefined {
    /// Точка относится к кадру, где предмет показали: на другом она лежала бы на чужом месте.
    OtherFrame,
    /// Этот кадр поправлен руками, и точки его уже не меняют.
    FixedByHand,
}

/// Точка кадра. `None` — она мимо картинки.
pub fn clue_at(spot: &PictureSpot, at: MaskVector, side: ClueSide) -> Option<ObjectClue> {
    let at = spot.share_at(at)?;
    Some(ObjectClue { at, side })
}

/// Рамка между двумя углами, в любом порядке. `None` — она вся мимо картинки.
pub fn frame_between(spot: &PictureSpot, from: MaskVector, to: MaskVector) -> Option<[f32; 4]> {
    let [a, b] = [from, to].map(|corner| spot.share_near(corner));
    let frame = [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ];
    let is_visible = frame[2] - frame[0] > 0.0 && frame[3] - frame[1] > 0.0;
    is_visible.then_some(frame)
}

/// Предмет, которого ещё не показывали.
pub fn shown(spot: &PictureSpot, frame: Option<[f32; 4]>, clues: Vec<ObjectClue>) -> MaskObject {
    MaskObject {
        shown_at: spot.moment,
        frame,
        clues,
        reading: None,
        edge: ObjectEdge::default(),
        fixes: Vec::new(),
    }
}

/// Тот же предмет, к которому добавили точки.
pub fn refined(
    known: &MaskObject,
    (spot, rate): (&PictureSpot, FrameRate),
    clues: impl IntoIterator<Item = ObjectClue>,
) -> Result<MaskObject, NotRefined> {
    if !is_same_frame(known.shown_at, spot.moment, rate) {
        return Err(NotRefined::OtherFrame);
    }
    if known.is_shown_frame_fixed() {
        return Err(NotRefined::FixedByHand);
    }
    let mut object = known.clone();
    object.clues.extend(clues);
    Ok(object)
}

fn is_same_frame(a: Time, b: Time, rate: FrameRate) -> bool {
    (a.ticks() - b.ticks()).abs() < rate.frame_duration().ticks()
}
