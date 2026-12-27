//! Профиль цвета файлов документа.
use super::{EditOutcome, Project};
use crate::model::ids::MediaId;
use crate::model::media::{MediaOpError, MediaSource};
use crate::model::source_color::SourceColor;
use std::path::Path;

impl Project {
    /// Назначает профиль сразу всем названным файлам или не меняет ни одного.
    pub(crate) fn set_source_color(
        &mut self,
        sources: &[MediaId],
        color: SourceColor,
    ) -> Result<EditOutcome, MediaOpError> {
        for id in sources {
            let source = self.media.get(*id).ok_or(MediaOpError::SourceNotFound)?;
            if !source.streams().video {
                return Err(MediaOpError::NoPicture);
            }
        }
        let mut outcome = EditOutcome::Unchanged;
        for id in sources {
            let source = self
                .media
                .get_mut(*id)
                .ok_or(MediaOpError::SourceNotFound)?;
            if source.color() != color {
                source.set_color(color);
                outcome = EditOutcome::Changed;
            }
        }
        Ok(outcome)
    }

    /// Файлы с картинкой из той же папки диска, что и `media`, вместе с ним самим: съёмка одного
    /// дня обычно лежит рядом и снята одинаково.
    pub fn sources_in_same_folder(&self, media: MediaId) -> Vec<MediaId> {
        let folder = |source: &MediaSource| {
            let path = Path::new(source.asset_path()?);
            path.parent().map(Path::to_owned)
        };
        let Some(wanted) = self.media.get(media).and_then(folder) else {
            return Vec::new();
        };
        let beside =
            self.media.sources().iter().filter(|source| {
                source.streams().video && folder(source).as_ref() == Some(&wanted)
            });
        beside.map(MediaSource::id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
    use crate::model::time::Time;
    use color::Profile;

    const LOG: SourceColor = SourceColor::Profile(Profile::SLog3Cine);

    fn add(project: &mut Project, path: &str, kind: MediaKind) -> MediaId {
        let length = Time::try_from_secs_f64(3.0).unwrap();
        let spec = MediaSourceSpec::new("file", MediaStreams::only(kind), length).with_path(path);
        project.add_source(spec).unwrap()
    }

    #[test]
    fn a_profile_is_set_for_every_file_or_for_none() {
        let mut project = Project::new(Default::default());
        let video = add(&mut project, "/day/a.mp4", MediaKind::Video);
        let sound = add(&mut project, "/day/a.wav", MediaKind::Audio);
        let lost = MediaId::from_value(999);
        for (other, error) in [
            (sound, MediaOpError::NoPicture),
            (lost, MediaOpError::SourceNotFound),
        ] {
            let result = project.set_source_color(&[video, other], LOG);
            assert_eq!(result, Err(error));
            let color = project.media_source(video).unwrap().color();
            assert_eq!(color, SourceColor::AsRecorded);
        }
        let set = |project: &mut Project| project.set_source_color(&[video], LOG).unwrap();
        assert_eq!(set(&mut project), EditOutcome::Changed);
        assert_eq!(set(&mut project), EditOutcome::Unchanged);
        assert_eq!(project.media_source(video).unwrap().color(), LOG);
    }

    #[test]
    fn a_folder_is_the_folder_on_the_disk() {
        let mut project = Project::new(Default::default());
        let first = add(&mut project, "/day/a.mp4", MediaKind::Video);
        let second = add(&mut project, "/day/b.mp4", MediaKind::Video);
        add(&mut project, "/day/c.wav", MediaKind::Audio);
        add(&mut project, "/day/later/d.mp4", MediaKind::Video);
        assert_eq!(project.sources_in_same_folder(first), [first, second]);
        assert_eq!(project.sources_in_same_folder(MediaId::from_value(99)), []);
    }
}
