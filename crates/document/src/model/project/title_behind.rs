//! Титр за вырезанным предметом: буквы видны позади него, а не поверх.
use super::{
    ClipId, ClipOpError, ClipSpec, MaskEdit, NewTrackPlace, Project, Track, TrackId, TrackKind,
};
use crate::model::knowledge::Knowledge;
use crate::model::{ids::MaskId, mask::MaskShape};

/// Что встало в монтаж.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleBehind {
    pub title: (TrackId, ClipId),
    /// Копия клипа, от которой виден один предмет. `None` — она не понадобилась: за предметом уже что-то лежит.
    pub object: Option<(TrackId, ClipId)>,
}

impl Project {
    /// Кладёт титр `text` за предмет, который вырезает маска `mask` клипа `clip`.
    ///
    /// Если ниже клипа во всю его длину что-то видно, титр встаёт прямо под него. Иначе фоном остаётся сам клип,
    /// теперь целиком, а предмет ложится поверх титра копией. Отказ на полпути оставляет документ испорченным, поэтому
    /// зовут это на копии документа.
    pub(crate) fn put_title_behind(
        &mut self,
        clip: ClipId,
        mask: MaskId,
        text: &str,
        knowledge: &Knowledge,
    ) -> Result<TitleBehind, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let is_object = known
            .masks()
            .masks()
            .iter()
            .any(|own| own.id() == mask && own.shape() == MaskShape::Object);
        if !is_object {
            return Err(ClipOpError::MaskNotFound);
        }
        let (range, copied) = (known.timeline(), known.clone());
        let home = self
            .tracks()
            .iter()
            .position(|track| track.clips().iter().any(|own| own.id() == clip))
            .ok_or(ClipOpError::ClipNotFound)?;
        let spec =
            ClipSpec::text("Title", text, range).with_text_across(self.settings().frame_size());
        let is_backdrop = |track: &Track| {
            let shows = |own: &super::Clip| {
                own.enabled() && own.start() <= range.start() && range.end() <= own.end()
            };
            track.kind() == TrackKind::Video && track.visible() && track.clips().iter().any(shows)
        };
        let below = self.tracks()[home + 1..].iter();
        if below.clone().any(is_backdrop) {
            let next = self.tracks()[home + 1].id();
            let title = self.insert_clip_on_new_track(spec, NewTrackPlace::Above(next))?;
            return Ok(TitleBehind {
                title,
                object: None,
            });
        }
        let home = self.tracks()[home].id();
        let title = self.insert_clip_on_new_track(spec, NewTrackPlace::Above(home))?;
        let track = self.add_track_at(TrackKind::Video, NewTrackPlace::Above(title.0))?;
        let mut object = copied;
        object.id = self.ids.clip();
        object.effects = object.effects.with_fresh_ids(&mut self.ids);
        object.masks = object.masks.with_fresh_ids(&mut self.ids);
        object.motions = object.motions.with_fresh_ids(&mut self.ids);
        // Звук остаётся у исходного клипа, и копия с ним не связана.
        object.link = None;
        let object = self.insert_prepared_clip(track, object)?;
        self.edit_clip_mask(clip, MaskEdit::Remove { mask }, knowledge)?;
        Ok(TitleBehind {
            title,
            object: Some((track, object)),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::model::{
        fixtures::FixtureId,
        mask::{MaskObject, MaskOwner, MaskTemplate, ObjectEdge},
        media::MediaKind,
        project::{Clip, ClipContent},
        text::TextPresentation,
    };
    use crate::test_support::fixture_project;

    /// Проект с вырезанным предметом на видеоклипе.
    fn cut_out() -> (Project, ClipId, MaskId) {
        let mut project = fixture_project(FixtureId::Demo);
        let main = project.main_track().unwrap();
        let clips = project.track(main).unwrap().clips().iter();
        let is_footage = |clip: &&Clip| {
            clip.stream() == MediaKind::Video && matches!(clip.content(), ClipContent::Media(_))
        };
        let clip = clips.into_iter().find(is_footage).unwrap().id();
        let object = MaskObject {
            shown_at: project.clip(clip).unwrap().source_start(),
            frame: Some([0.1, 0.1, 0.9, 0.9]),
            clues: Vec::new(),
            reading: None,
            edge: ObjectEdge::Soft,
            fixes: Vec::new(),
        };
        let edit = MaskEdit::Add {
            owner: MaskOwner::Clip,
            template: MaskTemplate::cut_out(object),
        };
        project
            .edit_clip_mask(clip, edit, &Knowledge::default())
            .unwrap();
        let mask = project.clip(clip).unwrap().masks().masks()[0].id();
        (project, clip, mask)
    }

    fn place_of(project: &Project, clip: ClipId) -> usize {
        let has = |track: &Track| track.clips().iter().any(|own| own.id() == clip);
        project.tracks().iter().position(has).unwrap()
    }

    #[test]
    fn the_object_stays_above_the_letters_and_the_clip_becomes_the_ground() {
        let (mut project, clip, mask) = cut_out();
        let placed = project
            .put_title_behind(clip, mask, "Dog", &Knowledge::default())
            .unwrap();
        let object = placed.object.unwrap().1;
        let places = [object, placed.title.1, clip].map(|clip| place_of(&project, clip));
        assert!(places[0] < places[1] && places[1] < places[2], "{places:?}");
        let [object, title, ground] =
            [object, placed.title.1, clip].map(|clip| project.clip(clip).unwrap());
        assert!(ground.masks().masks().is_empty());
        assert_eq!(object.masks().masks().len(), 1);
        assert_ne!(
            object.masks().masks()[0].id(),
            mask,
            "у копии свой номер маски"
        );
        assert_eq!(object.link(), None);
        for own in [object, title] {
            assert_eq!(own.timeline(), ground.timeline());
        }
        assert_eq!(object.source_start(), ground.source_start());
        assert!(matches!(title.content(), ClipContent::Text { text } if text == "Dog"));
    }

    #[test]
    fn the_letters_are_large_enough_to_be_seen_around_the_object() {
        let (mut project, clip, mask) = cut_out();
        let frame = project.settings().frame_size();
        let size = |project: &Project, clip| {
            project
                .clip(clip)
                .unwrap()
                .text_presentation()
                .unwrap()
                .style()
                .format
                .size
        };
        let long = project
            .put_title_behind(clip, mask, "YOUR TITLE", &Knowledge::default())
            .unwrap();
        let usual = TextPresentation::title()
            .fitted_to(frame)
            .style()
            .format
            .size;
        let long = size(&project, long.title.1);
        assert!(long > usual * 1.5, "{long} против обычных {usual}");
        // Одна буква не вырастает выше кадра.
        let (mut project, clip, mask) = cut_out();
        let short = project
            .put_title_behind(clip, mask, "I", &Knowledge::default())
            .unwrap();
        let short = size(&project, short.title.1);
        assert!(short > long && short < frame.height() as f32);
    }

    #[test]
    fn with_a_ground_below_the_title_goes_right_under_the_object() {
        let (mut project, clip, mask) = cut_out();
        let first = project
            .put_title_behind(clip, mask, "Dog", &Knowledge::default())
            .unwrap();
        // Предмет теперь лежит над своим же клипом: второй титр копии уже не требует.
        let object = first.object.unwrap().1;
        let mask = project.clip(object).unwrap().masks().masks()[0].id();
        let second = project
            .put_title_behind(object, mask, "Cat", &Knowledge::default())
            .unwrap();
        assert_eq!(second.object, None);
        let places = [object, second.title.1, first.title.1, clip];
        let places = places.map(|clip| place_of(&project, clip));
        assert!(places.is_sorted(), "{places:?}");
        assert_eq!(project.clip(object).unwrap().masks().masks().len(), 1);
    }

    #[test]
    fn a_mask_that_is_not_an_object_has_no_behind() {
        let (mut project, clip, _) = cut_out();
        let edit = MaskEdit::Add {
            owner: MaskOwner::Clip,
            template: MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0)),
        };
        project
            .edit_clip_mask(clip, edit, &Knowledge::default())
            .unwrap();
        let ellipse = project.clip(clip).unwrap().masks().masks()[1].id();
        let refused = project.put_title_behind(clip, ellipse, "Dog", &Knowledge::default());
        assert_eq!(refused, Err(ClipOpError::MaskNotFound));
    }
}
