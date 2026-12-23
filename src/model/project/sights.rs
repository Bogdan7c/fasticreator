//! Где в кадре проекта предмет, за которым едут клип и его маски.
//!
//! Предмет принадлежит файлу, а не клипу. Поэтому титр спрашивает не «где клип, к которому меня
//! прикрепили», а «какой клип сейчас показывает этот предмет»: ролик можно разрезать, вырезать из
//! него паузы и переставить куски — титр останется при предмете.
use super::{Clip, ClipMotion, Project, Track};
use crate::model::{
    clip_style::ClipStyle,
    creative::EffectStack,
    ids::{ClipId, ObjectId},
    mask::{Mask, MaskAnchor, MaskLook, MaskPlane, MaskStack},
    media::MediaKind,
    time::{TICKS_PER_SECOND, Time, TimeRange},
    tracking::{Absence, Carry, Follow, Pose, Sight, TrackedObject, WhenHidden},
};
use std::sync::Arc;

/// Клип с предметом, до которого дальше этого, на привязанное не влияет.
const NEARBY: Time = Time::from_ticks(TICKS_PER_SECOND);
/// За сколько привязанное гаснет перед тем, как предмет скроется, и загорается после. Это время
/// монтажа: замедленный клип не должен растягивать исчезновение.
const FADE: Time = Time::from_ticks(TICKS_PER_SECOND / 5);

/// Клип, который показывает предмет.
#[derive(Debug, Clone, PartialEq)]
struct Stage {
    /// Без эффектов и масок: месту предмета они безразличны.
    clip: Clip,
    /// Клип с предметом и сам может за чем-нибудь ехать.
    sights: ClipSights,
}

/// Все клипы рядом с привязанным, где предмет виден. Ближний слой стоит раньше.
#[derive(Debug, Clone, PartialEq)]
struct ObjectView {
    object: Arc<TrackedObject>,
    /// Ширина картинки файла в кадре проекта, пока клип не тронут.
    picture_width: f32,
    stages: Vec<Stage>,
    /// Предмет показывает сам владелец масок. Тогда за краями клипа, в переходе, предмет виден.
    is_own: bool,
}

/// Предметы, за которыми едут один клип и его маски. Считается один раз на правку документа, а
/// спрашивают на каждый кадр.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipSights {
    carrier: Option<Arc<ObjectView>>,
    masks: Vec<Arc<ObjectView>>,
}

impl Stage {
    /// Сколько тиков монтажа от момента `at` до ближайшего кадра, где предмета не видно. Ноль —
    /// его не видно уже сейчас, `None` — виден всегда.
    fn ticks_to_absence(
        &self,
        mut absences: impl Iterator<Item = Absence>,
        at: Time,
    ) -> Option<i64> {
        let source = self.clip.frame_moment_at(at);
        if self.clip.motion() == ClipMotion::Hold {
            // Стоп-кадр: предмет на нём либо есть всё время, либо его нет.
            let is_absent = absences.any(|absence| {
                absence.from <= source && absence.until.is_none_or(|until| source < until)
            });
            return is_absent.then_some(0);
        }
        // Скорость клипа и ход назад уже учтены в пересчёте на время монтажа.
        let away_from = |moment: Time| {
            let shown_at = self.clip.timeline_time_of(moment);
            shown_at.ticks().saturating_sub(at.ticks()).saturating_abs()
        };
        let distances = absences.map(|absence| match absence.until {
            _ if source < absence.from => away_from(absence.from),
            Some(until) if source >= until => away_from(until),
            Some(_) | None => 0,
        });
        distances.min()
    }
}

/// Насколько видно привязанное, когда до исчезновения предмета осталось столько тиков монтажа.
/// Гаснет оно заранее, чтобы к исчезновению предмета уже ничего не висело.
fn presence_beyond(ticks: i64) -> f32 {
    (ticks as f32 / FADE.ticks() as f32).clamp(0.0, 1.0)
}

impl ObjectView {
    /// Предмет в кадре проекта в момент монтажа `at`. `None` — рядом его никто не показывает.
    fn sight_at(&self, at: Time, smoothing: f32, hidden: WhenHidden) -> Option<Sight> {
        let away = |stage: &Stage| {
            let (start, end) = (stage.clip.start(), stage.clip.end());
            let before = start.ticks() - at.ticks();
            before.max(at.ticks() - end.ticks() + 1).max(0)
        };
        let stage = self.stages.iter().min_by_key(|stage| away(stage))?;
        let source = stage.clip.frame_moment_at(at);
        let path = self.object.path();
        let pose = path.shown_pose(source, smoothing, hidden);
        let on_picture = Pose {
            place: pose.place.times(self.picture_width),
            ..pose
        };
        let look = stage.clip.shown_style_at(at, &stage.sights);
        let mut sight = Sight {
            pose: MaskPlane::new(MaskAnchor::Clip, &look).pose_to_frame(&on_picture),
            presence: 1.0,
        };
        if hidden == WhenHidden::Fade {
            let left = stage.ticks_to_absence(path.absences(), at);
            sight.presence = left.map_or(1.0, presence_beyond);
            if !self.is_own && away(stage) > 0 {
                // Клип с предметом кончился: подпись под чужой картинкой ни к чему.
                let left = FADE.ticks() - away(stage);
                sight.presence = sight.presence.min(presence_beyond(left));
            }
        }
        Some(sight)
    }
}

impl Clip {
    /// Предмет, за которым едет клип.
    pub const fn follow(&self) -> Option<&Follow> {
        self.follow.as_ref()
    }

    /// Что привязка делает с клипом в момент `at`. `None` — клип стоит сам по себе.
    pub fn carry_at(&self, at: Time, sights: &ClipSights) -> Option<Carry> {
        let follow = self.follow.as_ref()?;
        let view = sights.carrier.as_ref()?;
        let sight = view.sight_at(at, follow.smoothing, follow.when_hidden)?;
        Some(follow.carry(&sight))
    }

    /// Вид клипа на экране: ручки, ключи и движение предмета вместе.
    pub fn shown_style_at(&self, at: Time, sights: &ClipSights) -> ClipStyle {
        let own = self.evaluated_style_at(at);
        self.carry_at(at, sights)
            .map_or_else(|| own.clone(), |carry| carry.show_style(&own))
    }

    /// Что привязка делает с маской в момент `at`.
    pub fn mask_carry_at(&self, mask: &Mask, at: Time, sights: &ClipSights) -> Option<Carry> {
        let follow = mask.follow()?;
        let mut views = sights.masks.iter();
        let view = views.find(|view| view.object.id() == follow.object)?;
        let mut sight = view.sight_at(at, follow.smoothing, follow.when_hidden)?;
        let look = self.shown_style_at(at, sights);
        sight.pose = MaskPlane::new(mask.settings().anchor, &look).pose_on(&sight.pose);
        Some(follow.carry(&sight))
    }

    /// Вид маски в момент монтажа `at` вместе с движением предмета.
    pub fn shown_mask_at(&self, mask: &Mask, at: Time, sights: &ClipSights) -> MaskLook {
        let own = mask.look_at(self.local_time(at));
        match self.mask_carry_at(mask, at, sights) {
            Some(carry) => carry.show_mask(own),
            None => own,
        }
    }
}

impl Project {
    /// Предметы, за которыми едет клип открытого монтажа.
    pub fn sights_of(&self, clip: super::ClipId) -> ClipSights {
        self.clip(clip)
            .map(|clip| self.sights_among(&self.tracks, clip))
            .unwrap_or_default()
    }

    /// То же для клипа любого монтажа: `tracks` — дорожки, среди которых он стоит.
    pub fn sights_among(&self, tracks: &[Track], clip: &Clip) -> ClipSights {
        self.sights_seen_by(tracks, clip, &mut Vec::new())
    }

    /// `ancestors` — клипы, которые ждут этого ответа. Два клипа, едущие друг за другом, иначе
    /// спрашивали бы без конца.
    fn sights_seen_by(
        &self,
        tracks: &[Track],
        clip: &Clip,
        ancestors: &mut Vec<ClipId>,
    ) -> ClipSights {
        let mut sights = ClipSights::default();
        ancestors.push(clip.id());
        if let Some(follow) = clip.follow() {
            let view = self.view_of_others(tracks, clip, follow.object, ancestors);
            sights.carrier = view.map(Arc::new);
        }
        let mut wanted: Vec<ObjectId> = Vec::new();
        for (_, mask) in clip.all_masks() {
            if let Some(follow) = mask.follow()
                && !wanted.contains(&follow.object)
            {
                wanted.push(follow.object);
            }
        }
        for object in wanted {
            let view = self.view_for_masks(tracks, clip, object, &sights, ancestors);
            sights.masks.extend(view.map(Arc::new));
        }
        ancestors.pop();
        sights
    }

    /// Предмет для маски. На клипе с файлом она знает только предметы этого файла: общая правка
    /// несёт маску и на клипы с другими файлами, а там её предмета нет.
    fn view_for_masks(
        &self,
        tracks: &[Track],
        clip: &Clip,
        object: ObjectId,
        own: &ClipSights,
        ancestors: &mut Vec<ClipId>,
    ) -> Option<ObjectView> {
        let Some(media) = clip.media_source() else {
            return self.view_of_others(tracks, clip, object, ancestors);
        };
        let known = self.objects.get(object)?;
        (known.source() == media).then_some(())?;
        Some(ObjectView {
            object: known.clone(),
            picture_width: self.picture_width(known)?,
            stages: vec![Stage::new(clip, own.clone())],
            is_own: true,
        })
    }

    /// Предмет на других клипах: сначала под этим, от ближнего к дальнему, затем над ним.
    fn view_of_others(
        &self,
        tracks: &[Track],
        clip: &Clip,
        object: ObjectId,
        ancestors: &mut Vec<ClipId>,
    ) -> Option<ObjectView> {
        let object = self.objects.get(object)?;
        let own = tracks
            .iter()
            .position(|track| track.clip(clip.id()).is_some())?;
        // Верхняя дорожка в списке первая.
        let (above, below) = tracks.split_at(own);
        let near = nearby(clip.timeline());
        let shows = |other: &&Clip| {
            other.media_source() == Some(object.source())
                && other.stream() == MediaKind::Video
                && other.enabled()
                && other.start() < near.1
                && near.0 < other.end()
        };
        let mut stages = Vec::new();
        for track in below.iter().chain(above.iter().rev()) {
            for other in track.clips().iter().filter(shows) {
                if !ancestors.contains(&other.id()) {
                    let sights = self.sights_seen_by(tracks, other, ancestors);
                    stages.push(Stage::new(other, sights));
                }
            }
        }
        (!stages.is_empty()).then_some(ObjectView {
            object: object.clone(),
            picture_width: self.picture_width(object)?,
            stages,
            is_own: false,
        })
    }
}

impl Stage {
    fn new(clip: &Clip, sights: ClipSights) -> Self {
        let mut clip = clip.clone();
        clip.effects = EffectStack::default();
        clip.masks = MaskStack::default();
        Self {
            clip,
            sights: ClipSights {
                masks: Vec::new(),
                ..sights
            },
        }
    }
}

fn nearby(range: TimeRange) -> (Time, Time) {
    let near = NEARBY.ticks();
    (
        Time::from_ticks(range.start().ticks().saturating_sub(near)),
        Time::from_ticks(range.end().ticks().saturating_add(near)),
    )
}

#[cfg(test)]
#[path = "sights_tests.rs"]
mod tests;
