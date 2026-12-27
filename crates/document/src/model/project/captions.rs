//! Субтитры, сделанные из речи: появляются и меняют вид все сразу.
use super::{
    Clip, ClipContent, ClipOpError, ClipSpec, EditOutcome, GapPolicy, LinkPolicy, MotionEdit,
    Project, Track, TrackKind, titles::motions_of,
};
use crate::model::{
    clip_style::ClipStyle,
    ids::{ClipId, TrackId},
    knowledge::Knowledge,
    motion::{ClipMotions, Motion, MotionKind},
    text::{SubtitleOrigin, TextEdit, TextKind, TextPresentation, WordTimes},
    time::TimeRange,
};

/// Подпись, которую ещё не поставили на монтаж.
#[derive(Debug, Clone, PartialEq)]
pub struct Caption {
    pub text: String,
    pub timeline: TimeRange,
    pub words: WordTimes,
}

/// Общий вид всех субтитров.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptionDress {
    pub text: TextPresentation,
    pub motions: Vec<MotionKind>,
    /// Место на кадре, размер и прозрачность.
    pub place: ClipStyle,
}

/// Правка вида, общая для всех субтитров.
#[derive(Debug, Clone, PartialEq)]
pub enum CaptionEdit {
    Text(TextEdit),
    /// Движения `sample` правятся, и остальные получают такие же.
    Motion {
        sample: ClipId,
        edit: MotionEdit,
    },
    /// Субтитр `sample` получает `style`, а остальные — только то, что у него при этом меняется:
    /// подвинутый отдельно останется на своём месте, когда всем меняют прозрачность.
    Place {
        sample: ClipId,
        style: ClipStyle,
    },
}

impl Clip {
    /// Субтитр ли это, сделанный из речи.
    pub fn is_caption(&self) -> bool {
        let automatic = TextKind::Subtitle {
            origin: SubtitleOrigin::Automatic,
        };
        self.text_presentation()
            .is_some_and(|text| text.kind() == automatic)
    }
}

impl Project {
    /// Субтитры из речи в открытом монтаже.
    pub fn captions(&self) -> impl Iterator<Item = &Clip> {
        let clips = self.tracks().iter().flat_map(|track| track.clips());
        clips.filter(|clip| clip.is_caption())
    }

    /// Все субтитры, которые видит зритель, и набранные руками тоже: место и текст.
    pub fn visible_subtitles(&self) -> impl Iterator<Item = (TimeRange, &str)> {
        let tracks = self.tracks().iter().filter(|track| track.visible());
        let clips = tracks.flat_map(|track| track.clips());
        clips.filter(|clip| clip.enabled()).filter_map(|clip| {
            let is_subtitle = matches!(clip.text_presentation()?.kind(), TextKind::Subtitle { .. });
            match clip.content() {
                ClipContent::Text { text } if is_subtitle => Some((clip.timeline(), &**text)),
                _ => None,
            }
        })
    }

    /// Вид нынешних субтитров: новые переймут его. `None` — субтитров ещё нет.
    pub fn caption_dress(&self) -> Option<CaptionDress> {
        let sample = self.captions().next()?;
        let text = sample.text_presentation()?;
        Some(CaptionDress {
            // Ключи и время слов у каждого субтитра свои.
            text: TextPresentation::new(text.kind(), text.style().clone()),
            motions: sample.motions().kinds(),
            place: sample.style().clone(),
        })
    }

    /// Ставит субтитры одной дорожкой вместо прежних. Набранные руками не трогает.
    pub(crate) fn place_captions(
        &mut self,
        captions: Vec<Caption>,
        dress: &CaptionDress,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let old: Vec<ClipId> = self.captions().map(Clip::id).collect();
        let home = old.first().and_then(|clip| self.track_of_clip(*clip));
        let home = home.map(Track::id);
        if captions.is_empty() && old.is_empty() {
            return Ok(EditOutcome::Unchanged);
        }
        self.delete_clips(&old, GapPolicy::Keep, LinkPolicy::IgnoreLinks, knowledge)?;
        if captions.is_empty() {
            return Ok(EditOutcome::Changed);
        }
        let track = self.track_for_captions(home, &captions)?;
        for caption in captions {
            let mut spec = ClipSpec::caption(&caption.text, caption.timeline, caption.words);
            if let Some(text) = &mut spec.text_presentation {
                text.dress_like(&dress.text);
            }
            spec.motions = dress.motions.clone();
            let clip = self.add_clip(track, spec)?;
            self.editable_clip_mut(clip)?.style = dress.place.clone();
        }
        Ok(EditOutcome::Changed)
    }

    /// Прежняя дорожка, если на ней ничего не мешает, иначе новая поверх всего.
    fn track_for_captions(
        &mut self,
        home: Option<TrackId>,
        captions: &[Caption],
    ) -> Result<TrackId, ClipOpError> {
        let home = home.and_then(|home| self.track(home));
        let is_free = |track: &&Track| {
            let mut places = captions.iter().map(|caption| caption.timeline);
            track.clips().is_empty() || places.all(|place| track.is_free_at(place))
        };
        if let Some(track) = home.filter(is_free) {
            return Ok(track.id());
        }
        let place = self.place_for_new_track(TrackKind::Text);
        self.add_track_at(TrackKind::Text, place)
    }

    /// Меняет вид всех субтитров открытого монтажа. Запертые дорожки остаются как есть.
    pub(crate) fn edit_captions(
        &mut self,
        edits: &[CaptionEdit],
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let mut outcome = EditOutcome::Unchanged;
        for edit in edits {
            let changed = match edit {
                // Буквы у каждого субтитра свои.
                CaptionEdit::Text(edit) if edit.is_about_letters() => EditOutcome::Unchanged,
                CaptionEdit::Text(edit) => {
                    let changed = self.change_captions(|clip| clip.edit_text(edit.clone()))?;
                    match motions_of(edit) {
                        Some(motions) => {
                            let list = motions.into_iter();
                            let list = list.map(|kind| Motion::new(self.ids.motion(), kind));
                            let list = ClipMotions::new(list.collect());
                            changed.or(self.move_captions_like(&list)?)
                        }
                        None => changed,
                    }
                }
                CaptionEdit::Motion { sample, edit } => {
                    self.edit_clip_motion(*sample, edit.clone(), knowledge)?;
                    let sample = self.clip(*sample).ok_or(ClipOpError::ClipNotFound)?;
                    let motions = sample.motions.clone();
                    self.move_captions_like(&motions)?
                }
                CaptionEdit::Place { sample, style } => {
                    let before = self.clip(*sample).ok_or(ClipOpError::ClipNotFound)?;
                    let before = before.style.clone();
                    if before == *style {
                        continue;
                    }
                    self.change_captions(|clip| Ok(clip.follow_place(&before, style)))?
                }
            };
            if changed == EditOutcome::Changed {
                outcome = changed;
            }
        }
        Ok(outcome)
    }

    /// Ставит всем субтитрам одни и те же движения.
    fn move_captions_like(&mut self, motions: &ClipMotions) -> Result<EditOutcome, ClipOpError> {
        let mut ids = self.ids.clone();
        let count = self
            .captions()
            .filter(|one| !one.motions.same_as(motions))
            .count();
        let copies: Vec<_> = (0..count)
            .map(|_| motions.with_fresh_ids(&mut ids))
            .collect();
        self.ids = ids;
        let mut copies = copies.into_iter();
        let mut outcome = EditOutcome::Unchanged;
        let tracks = self.tracks_mut().iter_mut().filter(|track| !track.locked);
        let clips = tracks.flat_map(|track| &mut track.clips);
        for clip in clips.filter(|one| one.is_caption() && !one.motions.same_as(motions)) {
            if let Some(copy) = copies.next() {
                clip.motions = copy;
                outcome = EditOutcome::Changed;
            }
        }
        Ok(outcome)
    }

    fn change_captions(
        &mut self,
        change: impl Fn(&mut Clip) -> Result<EditOutcome, ClipOpError>,
    ) -> Result<EditOutcome, ClipOpError> {
        let mut outcome = EditOutcome::Unchanged;
        let tracks = self.tracks_mut().iter_mut().filter(|track| !track.locked);
        let clips = tracks.flat_map(|track| &mut track.clips);
        for clip in clips.filter(|clip| clip.is_caption()) {
            if change(clip)? == EditOutcome::Changed {
                outcome = EditOutcome::Changed;
            }
        }
        Ok(outcome)
    }
}

impl Clip {
    fn follow_place(&mut self, before: &ClipStyle, after: &ClipStyle) -> EditOutcome {
        let changed = self.style.with_changes(before, after);
        if self.style == changed {
            return EditOutcome::Unchanged;
        }
        self.style = changed;
        EditOutcome::Changed
    }
}

#[cfg(test)]
#[path = "captions_tests.rs"]
mod tests;
