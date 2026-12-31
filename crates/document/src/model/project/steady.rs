//! Стабилизация в документе: у каких клипов она есть и какой ответ движка к какому клипу относится.
use super::{Clip, ClipOpError, EditOutcome, Project, Track};
use crate::model::{
    ids::{ClipId, MediaId, ObjectId},
    knowledge::{Knowledge, Question, Seen},
    media::MediaKind,
    steadiness::{Steadiness, SteadyMode, SteadyOrder, SteadyPicture, SteadyQuestion},
    time::{TICKS_PER_SECOND, Time, TimeSpan},
};

impl Clip {
    pub fn steadiness(&self) -> Option<&Steadiness> {
        self.steadiness.as_ref()
    }

    /// Та же стабилизация для этого клипа: чужого предмета на нём нет.
    pub(super) fn steadied_as(&self, copied: Steadiness) -> Option<Steadiness> {
        let is_filmed = self.stream() == MediaKind::Video && self.media_source().is_some();
        let mode = match copied.mode() {
            SteadyMode::Object(_) => SteadyMode::Smooth,
            mode => mode,
        };
        is_filmed.then(|| copied.with_mode(mode))
    }
}

/// Куски ролика, между которыми вырезано больше, выравниваются порознь: смотреть всё вырезанное ради
/// одного стыка слишком долго.
const LARGEST_CUT: Time = Time::from_ticks(10 * TICKS_PER_SECOND);

impl Track {
    /// Просьба клипа вместе с соседними кусками того же ролика. `None` — тряску убирать не просили.
    pub fn steady_order_of(&self, clip: &Clip) -> Option<SteadyOrder> {
        let steadiness = *clip.steadiness()?;
        let source = clip.media_source()?;
        let place = self.clips().iter().position(|it| it.id() == clip.id())?;
        let (before, after) = self.clips().split_at(place);
        let mut span = clip.source_range();
        // Идём от клипа в обе стороны, пока куски стоят вплотную и просят о том же.
        let mut edge = clip.start();
        for other in before.iter().rev() {
            if other.end() != edge || !continues(other, source, &steadiness, &mut span) {
                break;
            }
            edge = other.start();
        }
        let mut edge = clip.end();
        for other in &after[1..] {
            if other.start() != edge || !continues(other, source, &steadiness, &mut span) {
                break;
            }
            edge = other.end();
        }
        Some(SteadyOrder {
            source,
            steadiness,
            span,
        })
    }
}

/// Продолжает ли сосед тот же ролик. Если да, отрезок захватывает и его.
fn continues(other: &Clip, source: MediaId, steadiness: &Steadiness, span: &mut TimeSpan) -> bool {
    let range = other.source_range();
    let cut = (range.start().ticks() - span.end().ticks())
        .max(span.start().ticks() - range.end().ticks());
    let is_same = other.media_source() == Some(source)
        && other.steadiness() == Some(steadiness)
        && cut <= LARGEST_CUT.ticks();
    if is_same {
        *span = TimeSpan::new(span.start().min(range.start()), span.end().max(range.end()));
    }
    is_same
}

impl Project {
    /// Просьба клипа открытого монтажа.
    pub fn steady_order_of(&self, clip: ClipId) -> Option<SteadyOrder> {
        let mut tracks = self.tracks().iter();
        tracks.find_map(|track| track.steady_order_of(track.clip(clip)?))
    }

    /// Снят ли клип камерой: у картинки, титра и слоя тряски не бывает. Стоп-кадр тоже остаётся
    /// выправленным: иначе он прыгал бы рядом с соседями.
    pub fn can_be_steadied(&self, clip: &Clip) -> bool {
        let source = clip.media_source().and_then(|id| self.media_source(id));
        clip.stream() == MediaKind::Video
            && source.is_some_and(|source| !source.is_still() && source.frame_size().is_some())
    }

    /// Просит убрать тряску клипа или оставляет его как снят.
    pub(crate) fn set_clip_steadiness(
        &mut self,
        clip: ClipId,
        steadiness: Option<Steadiness>,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        if steadiness.is_some() && !self.can_be_steadied(known) {
            return Err(ClipOpError::TrackKindMismatch);
        }
        if let Some(SteadyMode::Object(object)) = steadiness.map(|it| it.mode()) {
            self.ensure_object_on(known, object)?;
        }
        let clip = self.editable_clip_mut(clip)?;
        if clip.steadiness == steadiness {
            return Ok(EditOutcome::Unchanged);
        }
        clip.steadiness = steadiness;
        Ok(EditOutcome::Changed)
    }

    /// Держаться можно только за предмет того же файла.
    fn ensure_object_on(&self, clip: &Clip, object: ObjectId) -> Result<(), ClipOpError> {
        let object = self
            .objects
            .get(object)
            .ok_or(ClipOpError::ObjectNotFound)?;
        (clip.media_source() == Some(object.source()))
            .then_some(())
            .ok_or(ClipOpError::FollowRejected)
    }

    /// Просьбы всех клипов проекта, каждая один раз.
    pub fn steady_orders(&self) -> Vec<SteadyOrder> {
        let mut orders: Vec<SteadyOrder> = Vec::new();
        let montages = self.sequences();
        let tracks = montages.flat_map(|(_, montage)| montage.tracks());
        let clips = tracks.flat_map(|track| track.clips().iter().map(move |clip| (track, clip)));
        for order in clips.filter_map(|(track, clip)| track.steady_order_of(clip)) {
            if !orders.contains(&order) {
                orders.push(order);
            }
        }
        orders
    }

    /// Просьба вместе с тем, от чего зависит ответ. `None` — файла или предмета в документе нет.
    pub fn steady_question(&self, order: SteadyOrder) -> Option<SteadyQuestion> {
        let held = match order.steadiness.mode() {
            SteadyMode::Object(object) => Some(self.objects.get(object)?.path().clone()),
            SteadyMode::Smooth | SteadyMode::Tripod => None,
        };
        let source = self.media_source(order.source)?;
        Some(SteadyQuestion {
            order,
            file: source.content_key(),
            profile: source.color().profile(),
            held,
        })
    }

    /// Вопросы всех клипов проекта, каждый один раз.
    pub fn steady_questions(&self) -> Vec<SteadyQuestion> {
        let orders = self.steady_orders().into_iter();
        orders
            .filter_map(|order| self.steady_question(order))
            .collect()
    }

    /// Куда стабилизация сдвигает картинку клипа, который стоит на одной из этих дорожек.
    pub(super) fn steady_picture(
        &self,
        tracks: &[Track],
        clip: &Clip,
        knowledge: &Knowledge,
    ) -> Seen<SteadyPicture> {
        let question = || {
            clip.steadiness()?;
            let track = tracks
                .iter()
                .find(|track| track.clip(clip.id()).is_some())?;
            self.steady_question(track.steady_order_of(clip)?)
        };
        // Тряску убирать не просили или убирать её не у чего.
        let Some(question) = question() else {
            return Seen::default();
        };
        let told = knowledge.steady_pictures().told(&question);
        let SteadyOrder { source, span, .. } = question.order;
        knowledge.admit(told, || Question::Camera { source, span })
    }
}

#[cfg(test)]
#[path = "steady_tests.rs"]
mod tests;
