//! Съёмка в другом формате едет за предметом: он остаётся в кадре, а края картинки кадра не открывают.
//!
//! Получаются обычные ключи места. Их правят руками, и повторный поиск предмета их не трогает.
use super::super::{Clip, KnobTake, Project};
use crate::model::{
    ids::{ClipId, ObjectId},
    keyframe::KeyframeParameter,
    knowledge::Knowledge,
    mask::MaskVector,
    time::Time,
};
use property::KnobValue;

impl Project {
    /// Предметы, найденные в файле клипа: за любым из них кадр может ехать.
    pub fn objects_to_keep(&self, clip: ClipId) -> Vec<(ObjectId, &str)> {
        let source = self.clip(clip).and_then(Clip::media_source);
        let objects = self.tracked_objects().iter();
        objects
            .filter(|object| Some(object.source()) == source)
            .map(|object| (object.id(), object.name()))
            .collect()
    }

    /// Места клипа, при которых предмет стоит посередине кадра. `looseness` — насколько ключам можно отойти
    /// от пути, доля высоты кадра: на столько же картинка не доходит до края.
    pub fn take_keeping(
        &self,
        clip: ClipId,
        object: ObjectId,
        looseness: f32,
        knowledge: &Knowledge,
    ) -> Option<KnobTake> {
        let object = self.tracked_objects().get(object)?;
        let on_clip = self.object_on_clip(clip, object.path(), object.outline(), knowledge)?;
        let clip = self.clip(clip)?;
        let picture = self.picture_size(clip.media_source()?)?;
        let frame = self.settings().frame_size();
        let sides = MaskVector::new(frame.width() as f32, frame.height() as f32);
        let margin = sides.y * looseness.max(0.0);
        let step = self.settings().frame_rate().frame_duration().ticks().max(1);
        let length = clip.duration().ticks();
        let samples = (0..=length / step).map(|index| {
            let local = Time::from_ticks((index * step).min(length - 1).max(0));
            let at = Time::from_ticks(clip.start().ticks() + local.ticks());
            let style = clip.evaluated_style_at(at);
            let (middle, seen) = (style.middle(), on_clip.pose_at(at).place);
            // Сколько картинки в запасе за краем кадра.
            let spare = MaskVector::new(
                (picture.x * style.scale_x() / 100.0 - sides.x) / 2.0,
                (picture.y * style.scale_y() / 100.0 - sides.y) / 2.0,
            );
            let place = |middle: f32, seen: f32, spare: f32| {
                let spare = (spare - margin).max(0.0);
                (middle - seen).clamp(-spare, spare) - middle
            };
            let moved = [
                style.pos_x + place(middle.x, seen.x, spare.x),
                style.pos_y + place(middle.y, seen.y, spare.y),
            ];
            (local, KnobValue::Vector2(moved))
        });
        Some(KnobTake {
            parameter: KeyframeParameter::Position,
            samples: samples.collect(),
        })
    }
}
