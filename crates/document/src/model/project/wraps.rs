//! Плашка по размеру текста: какие титры фигура облегает и где они стоят в её точках.
//!
//! Модель знает титры, а буквы меряет движок: он набирает их тем же набором, каким рисует кадр.
use super::{
    Clip, ClipContent, ClipOpError, ClipSights, EditOutcome, LaidArea, NewTrackPlace, Project,
    leaning::Aspect,
};
use crate::model::{
    belonging::Stance,
    clip_style::ClipStyle,
    ids::ClipId,
    keyframe::KeyframeParameter,
    knowledge::Knowledge,
    mask::MaskVector,
    shape::{Shape, ShapeKnob},
    time::Time,
};
use property::KnobValue;

/// Ближе этого, в точках проекта, места считаются одним.
const SAME_PLACE: f32 = 0.01;

/// Кегль, под который подобран заводской отступ: у букв крупнее и отступ больше.
const USUAL_TEXT: f32 = 48.0;

/// Титр, который плашка облегает.
#[derive(Debug, Clone)]
pub struct WrappedTitle<'a> {
    pub clip: &'a Clip,
    /// Когда его мерить. Титр, которого сейчас нет на экране, меряют в ближайшем его кадре: плашка не
    /// прыгает от того, что вторая строка появляется позже первой.
    pub moment: Time,
    style: ClipStyle,
    frame: Counted<'a>,
}

/// От чего отсчитано место титра.
#[derive(Debug, Clone)]
enum Counted<'a> {
    /// Титр едет вместе с плашкой: от места, где плашка стояла при привязке.
    Home(&'a Stance),
    /// Сам по себе: от кадра, и плашку надо вычесть.
    Frame(Box<ClipStyle>),
}

impl WrappedTitle<'_> {
    /// Где в точках плашки стоит точка титра `place`.
    pub fn on_plate(&self, place: MaskVector) -> MaskVector {
        let place = self.style.on_frame(place);
        match &self.frame {
            Counted::Home(home) => home.untouched(place),
            Counted::Frame(plate) => plate.untouched(place),
        }
    }
}

/// Рамка плашки до правки того, что она облегает, и после: и ту и другую меряет движок.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FittedFrames {
    pub before: LaidArea,
    pub after: LaidArea,
}

impl Clip {
    /// Титры, которые фигура облегает в момент `at`. Пусто — у неё свой размер.
    pub fn wrapped_at<'a>(&'a self, at: Time, sights: &'a ClipSights) -> Vec<WrappedTitle<'a>> {
        let views = sights.wrapped.iter();
        let titles = views.filter_map(|view| view.piece_at(at));
        titles
            .filter(|title| title.clip.enabled())
            .map(|title| {
                let last = Time::from_ticks(title.clip.end().ticks() - 1);
                let moment = at.clamp(title.clip.start(), last);
                // Титр, который стоит на плашке, меряют от неё самой, а остальных ловят по кадру.
                let is_carried = title.sights.carried_up_to == Some(self.id());
                let home = is_carried
                    .then(|| title.clip.home_on(self.id(), moment, &title.sights))
                    .flatten();
                WrappedTitle {
                    clip: &title.clip,
                    moment,
                    // Плашка сама ждёт этого ответа, поэтому её движения здесь нет.
                    style: title.style_at(moment),
                    frame: home.map_or_else(
                        || Counted::Frame(Box::new(self.shown_style_at(at, sights))),
                        Counted::Home,
                    ),
                }
            })
            .collect()
    }

    /// Отступ плашки от текста в момент `at`: по ширине и по высоте.
    pub fn padding_at(&self, at: Time) -> MaskVector {
        let value = self
            .shape()
            .and_then(|shape| shape.value_at(ShapeKnob::Padding.id(), self.local_time(at)));
        match value.as_ref().and_then(KnobValue::vector) {
            Some(&[across, down]) => MaskVector::new(across, down),
            _ => MaskVector::ZERO,
        }
    }

    /// Точка вращения в середине рамки остаётся в середине и у новой рамки. На экране ничего не едет.
    fn keep_pivot_centered(&mut self, frames: FittedFrames) {
        let pivot = self.style.pivot;
        if pivot.minus(frames.before.center).length() < SAME_PLACE {
            let shown = self.style.middle();
            self.style.pivot = frames.after.center;
            let now = self.style.middle();
            self.shift_place(shown.minus(now));
        }
    }

    /// Оставляет фигуре тот размер, который у неё сейчас: дальше его меняет рука.
    fn settle_size(&mut self, frame: LaidArea) {
        let shown = self.style.on_frame(frame.center);
        if let Some(shape) = self.shape_mut() {
            for (knob, side) in ShapeKnob::SIZE
                .into_iter()
                .zip([frame.size.x, frame.size.y])
            {
                shape.set_constant(knob.id(), &side.into());
            }
        }
        // Своя рамка фигуры стоит серединой в нуле клипа.
        self.style.pivot = self.style.pivot.minus(frame.center);
        let now = self.style.on_frame(MaskVector::ZERO);
        self.shift_place(shown.minus(now));
    }
}

impl Project {
    /// Титры, которые эта фигура могла бы облегать: они видны с ней в одно время.
    pub fn titles_for(&self, plate: ClipId) -> Vec<&Clip> {
        let Some(plate) = self.clip(plate) else {
            return Vec::new();
        };
        // Титр, который сам ждёт размера этой плашки, вышел бы с ней кругом.
        let waiting = self.waiting_for((Aspect::Size, plate.id()), None);
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        clips
            .filter(|clip| matches!(clip.content(), ClipContent::Text { .. }))
            .filter(|clip| clip.start() < plate.end() && plate.start() < clip.end())
            // Плашка, которая едет за своим же титром, меряла бы саму себя.
            .filter(|clip| !self.members_of(clip.id()).contains(&plate.id()))
            .filter(|clip| {
                let asked = [(Aspect::Place, clip.id()), (Aspect::Size, clip.id())];
                asked.iter().all(|node| !waiting.contains(node))
            })
            .collect()
    }

    /// Отступ под размер букв. `None` — его уже выбрал человек.
    fn usual_padding(
        &self,
        plate: ClipId,
        titles: &[ClipId],
        at: Time,
        knowledge: &Knowledge,
    ) -> Option<KnobValue> {
        let clip = self.clip(plate)?;
        let shape = clip.shape()?;
        let knob = ShapeKnob::Padding.id();
        let factory = Shape::fitting(shape.kind(), self.settings().frame_size());
        let is_chosen = shape.constant(knob) != factory.constant(knob)
            || clip.moves(KeyframeParameter::Shape(knob));
        let grown = |clip: &Clip| {
            clip.shown_style_at(at, &self.sights_of(clip.id(), knowledge))
                .scale_y()
        };
        let sizes = titles.iter().filter_map(|title| {
            let title = self.clip(*title)?;
            let style = title.text_presentation()?.style_at(title.local_time(at));
            Some(style.format.size * grown(title) / grown(clip))
        });
        let largest = sizes.filter(|size| size.is_finite()).reduce(f32::max)?;
        let usual = shape.knob(knob)?.default();
        (!is_chosen).then(|| usual.map(|part| (part * largest / USUAL_TEXT).round()))
    }

    /// Опускает плашку под титры, если она лежит на них: иначе текст, ради которого её рисовали, не виден.
    fn put_beneath(&mut self, plate: ClipId, titles: &[ClipId]) -> Result<(), ClipOpError> {
        let row = |clip: ClipId| {
            let mut tracks = self.tracks().iter();
            tracks.position(|track| track.clip(clip).is_some())
        };
        let lowest = titles.iter().filter_map(|title| row(*title)).max();
        // Строки считаются сверху: чем больше номер, тем ниже дорожка.
        let (Some(lowest), Some(own)) = (lowest, row(plate)) else {
            return Ok(());
        };
        if own > lowest {
            return Ok(());
        }
        let place = self
            .tracks()
            .get(lowest + 1)
            .map_or(NewTrackPlace::Bottom, |next| {
                NewTrackPlace::Above(next.id())
            });
        let start = self.clip(plate).ok_or(ClipOpError::ClipNotFound)?.start();
        self.move_clip_to_new_track(plate, start, place).map(|_| ())
    }

    /// Велит фигуре облегать эти титры, а без них — остаться того размера, который у неё сейчас.
    /// Титры, которые ничьи, дальше едут вместе с ней, а отпущенные ею — сами по себе.
    pub(crate) fn wrap_titles(
        &mut self,
        plate: ClipId,
        titles: &[ClipId],
        frames: FittedFrames,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        self.editable_track_of(plate)?;
        let known = self.clip(plate).ok_or(ClipOpError::ClipNotFound)?;
        let shape = known.shape().ok_or(ClipOpError::ShapeExpected)?;
        let offered = self.titles_for(plate);
        let suits = |title: &ClipId| offered.iter().any(|clip| clip.id() == *title);
        if !shape.kind().holds_text() || !titles.iter().all(suits) {
            return Err(ClipOpError::ParentRejected);
        }
        let old = shape.wraps().to_vec();
        let is_kept = |pieces: &[ClipId]| titles.iter().any(|title| pieces.contains(title));
        let mut wraps: Vec<Vec<ClipId>> = old.clone();
        wraps.retain(|pieces| is_kept(pieces));
        for title in titles {
            if !wraps.iter().any(|pieces| pieces.contains(title)) {
                wraps.push(vec![*title]);
            }
        }
        if wraps == old {
            return Ok(EditOutcome::Unchanged);
        }
        let released = old.iter().filter(|pieces| !is_kept(pieces)).flatten();
        for title in released.copied().collect::<Vec<_>>() {
            let is_ours = self
                .clip(title)
                .and_then(Clip::belonging)
                .is_some_and(|own| own.pieces.contains(&plate));
            if is_ours {
                self.set_clip_parent(title, None, seen_at, knowledge)?;
            }
        }
        // Дальше порядок решает рука: плашку, которую подняли нарочно, никто не опускает.
        if old.is_empty() {
            self.put_beneath(plate, titles)?;
        }
        let padding = old
            .is_empty()
            .then(|| self.usual_padding(plate, titles, seen_at, knowledge))
            .flatten();
        self.change_clip_shape(plate, |clip| {
            let is_free = wraps.is_empty();
            if let Some(shape) = clip.shape_mut() {
                shape.set_wraps(wraps);
                if let Some(padding) = padding {
                    shape.set_constant(ShapeKnob::Padding.id(), &padding);
                }
            }
            if is_free {
                clip.settle_size(frames.before);
            } else {
                clip.keep_pivot_centered(frames);
            }
        })?;
        let nobodys: Vec<ClipId> = titles
            .iter()
            .copied()
            .filter(|title| {
                self.clip(*title)
                    .is_some_and(|clip| clip.belonging().is_none() && clip.follow().is_none())
            })
            .collect();
        let goes_whole = self.can_adopt(&nobodys, plate);
        for title in nobodys {
            if goes_whole || self.can_belong(title, plate) {
                self.give_parent(title, Some(plate), seen_at, knowledge)?;
            }
        }
        Ok(EditOutcome::Changed)
    }
}

impl Shape {
    /// Титр скопировали вместе с плашкой: копия облегает копию.
    pub(super) fn move_wraps(&mut self, copy_of: impl Fn(ClipId) -> Option<ClipId>) {
        self.change_wraps(|pieces| {
            let copies: Vec<ClipId> = pieces.iter().copied().filter_map(&copy_of).collect();
            if !copies.is_empty() {
                *pieces = copies;
            }
        });
    }

    /// Титр разрезали: плашка облегает ту половину, которая на экране.
    pub(super) fn share_wraps(&mut self, left: ClipId, right: ClipId) {
        self.change_wraps(|pieces| {
            if pieces.contains(&left) {
                pieces.push(right);
            }
        });
    }

    pub(super) fn drop_lost_wraps(&mut self, is_known: impl Fn(&ClipId) -> bool) {
        self.change_wraps(|pieces| pieces.retain(&is_known));
    }
}

#[cfg(test)]
#[path = "wraps_tests.rs"]
mod tests;
