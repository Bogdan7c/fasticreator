//! Какой прямоугольник у клипа видно, пока его ручки не тронуты.
//!
//! У титра это буквы, у фигуры — она сама, у файла — его картинка, у составного клипа — весь кадр. Буквы ставит тот же
//! набор, что рисует кадр, поэтому ответ живёт в движке.
use super::titles::letters_area;
use crate::model::{
    mask::MaskVector,
    project::{Clip, ClipContent, LaidArea, Project},
    time::Time,
};

/// `None` — у клипа нет картинки: это звук или пустой титр.
pub(crate) fn untouched_area(document: &Project, clip: &Clip, at: Time) -> Option<LaidArea> {
    match clip.content() {
        ClipContent::Text { .. } => letters_area(clip, at, document.settings().frame_size()),
        ClipContent::Shape(_) => clip.shape_area(at),
        ClipContent::Compound(_) => Some(whole_frame(document)),
        ClipContent::Media(_) | ClipContent::Adjustment => document.untouched_area(clip.id()),
    }
}

fn whole_frame(document: &Project) -> LaidArea {
    let frame = document.settings().frame_size();
    LaidArea {
        center: MaskVector::ZERO,
        size: MaskVector::new(frame.width() as f32, frame.height() as f32),
    }
}

/// То же, но без обрезанного: углы и стороны того, что действительно видно.
pub(crate) fn visible_area(document: &Project, clip: &Clip, at: Time) -> Option<LaidArea> {
    let area = match (untouched_area(document, clip, at), clip.content()) {
        (Some(area), _) => area,
        // Файл ещё не разобран или пропал: пока мерой ему служит сам кадр.
        (None, ClipContent::Media(_)) => whole_frame(document),
        (None, _) => return None,
    };
    let crop = clip.evaluated_style_at(at).crop();
    let frame = document.settings().frame_size();
    // Обрезка отсчитывается от краёв кадра, а картинка бывает уже него.
    let kept = |center: f32, size: f32, frame: f32, (before, after): (f32, f32)| {
        let start = (center - size / 2.0).max(frame * (before - 0.5));
        let end = (center + size / 2.0).min(frame * (0.5 - after));
        (end > start).then_some(((start + end) / 2.0, end - start))
    };
    let across = (crop.left(), crop.right());
    let down = (crop.top(), crop.bottom());
    let (x, width) = kept(area.center.x, area.size.x, frame.width() as f32, across)?;
    let (y, height) = kept(area.center.y, area.size.y, frame.height() as f32, down)?;
    Some(LaidArea {
        center: MaskVector::new(x, y),
        size: MaskVector::new(width, height),
    })
}
