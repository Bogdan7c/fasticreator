//! Проект подстраивается под первое видео: размер кадра и частота берутся из него.
//!
//! Так ведёт себя Final Cut: 60-кадровая или вертикальная съёмка не должна молча превратиться
//! в горизонтальные 30 кадров. То, что человек уже выбрал сам, остаётся как есть.

use super::Project;
use crate::model::ids::MediaId;
use crate::model::media::{MediaKind, MediaSource};
use crate::model::settings::{FrameSize, ProjectSettings};

/// Меньший кадр сделал бы мелким и весь монтаж: титры и следующие, более чёткие клипы.
const SMALLEST_SHORT_SIDE: u32 = 720;
/// Больше 4K кадр проекта сам не становится: его тяжело и смотреть, и записывать.
const LARGEST_LONG_SIDE: u32 = 4096;

impl Project {
    /// Берёт у первого видео монтажа размер и частоту кадров. `true` — настройки изменились.
    pub(crate) fn match_first_clip(&mut self, media: MediaId) -> bool {
        let has_picture = self
            .clips_everywhere()
            .any(|clip| clip.stream() == MediaKind::Video && !clip.is_adjustment());
        if has_picture {
            return false;
        }
        // Картинка без движения не знает частоты, а её размер — размер снимка, а не видео.
        let Some(source) = self.media_source(media).filter(|source| !source.is_still()) else {
            return false;
        };
        let matched = matched_settings(self.project_settings(), source);
        let changed = matched != self.project_settings();
        self.set_settings(matched);
        changed
    }
}

/// Заменяет только то, что осталось от нового проекта.
fn matched_settings(current: ProjectSettings, source: &MediaSource) -> ProjectSettings {
    let initial = ProjectSettings::default();
    let mut matched = current;
    if current.frame_size() == initial.frame_size()
        && let Some(size) = source.frame_size().and_then(project_frame)
    {
        matched = matched.with_frame_size(size);
    }
    if current.frame_rate() == initial.frame_rate()
        && let Some(rate) = source.frame_rate().and_then(|rate| rate.closest_common())
    {
        matched = matched.with_frame_rate(rate);
    }
    matched
}

/// Размер проекта по кадру видео; `None` — такой кадр проекту не подходит.
fn project_frame(size: FrameSize) -> Option<FrameSize> {
    // Кодировщики принимают только чётные стороны.
    let even = |side: u32| side - side % 2;
    let (width, height) = (even(size.width()), even(size.height()));
    let suitable =
        width.min(height) >= SMALLEST_SHORT_SIDE && width.max(height) <= LARGEST_LONG_SIDE;
    suitable
        .then(|| FrameSize::new(width, height).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{Fixture, FixtureId};
    use crate::model::knowledge::Knowledge;
    use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
    use crate::model::project::{LinkPolicy, Material, SourceEdit};
    use crate::model::settings::FrameRate;
    use crate::model::time::Time;

    fn empty_project() -> Project {
        Fixture::load(FixtureId::EmptyProject).into_project()
    }

    fn video(size: (u32, u32), rate: (u32, u32)) -> MediaSourceSpec {
        let streams = MediaStreams::only(MediaKind::Video);
        let duration = Time::try_from_secs_f64(5.0).unwrap();
        MediaSourceSpec::new("clip.mp4", streams, duration)
            .with_video_frame_size(FrameSize::new(size.0, size.1).unwrap())
            .with_frame_rate(FrameRate::new(rate.0, rate.1).unwrap())
    }

    /// Настройки пустого проекта после первого видео.
    fn matched(spec: MediaSourceSpec) -> String {
        let mut project = empty_project();
        let media = project.add_source(spec).unwrap();
        project.match_first_clip(media);
        project.settings().label()
    }

    #[test]
    fn the_first_video_sets_size_and_rate() {
        assert_eq!(matched(video((1080, 1920), (60, 1))), "1080×1920 60fps");
        assert_eq!(
            matched(video((3840, 2160), (24_000, 1001))),
            "3840×2160 23.976fps"
        );
    }

    #[test]
    fn measured_rates_become_the_nearest_common_one() {
        // Телефон пишет чуть неровно: средняя частота отличается в четвёртом знаке.
        assert_eq!(
            matched(video((1920, 1080), (29_981, 1000))),
            "1920×1080 29.97fps"
        );
        // Замедленная съёмка и запись экрана с рваной частотой проект не меняют.
        assert_eq!(matched(video((1920, 1080), (240, 1))), "1920×1080 30fps");
        assert_eq!(matched(video((1920, 1080), (17, 1))), "1920×1080 30fps");
    }

    #[test]
    fn unsuitable_frames_do_not_become_the_project_frame() {
        assert_eq!(matched(video((320, 240), (25, 1))), "1920×1080 25fps");
        assert_eq!(matched(video((7680, 4320), (30, 1))), "1920×1080 30fps");
        assert_eq!(matched(video((1367, 769), (30, 1))), "1366×768 30fps");
        assert_eq!(
            matched(video((4000, 3000), (25, 1)).into_still_image()),
            "1920×1080 30fps"
        );
    }

    #[test]
    fn chosen_settings_and_a_started_edit_stay() {
        let mut project = empty_project();
        let square = FrameSize::new(1080, 1080).unwrap();
        project.set_settings(project.settings().with_frame_size(square));
        let first = project.add_source(video((1920, 1080), (50, 1))).unwrap();
        assert!(project.match_first_clip(first));
        assert_eq!(project.settings().label(), "1080×1080 50fps");
        project
            .place_material(
                Material::Media(first),
                SourceEdit::Append,
                Time::ZERO,
                LinkPolicy::PreserveLinks,
                &Knowledge::default(),
            )
            .unwrap();
        let second = project.add_source(video((1080, 1920), (24, 1))).unwrap();
        assert!(!project.match_first_clip(second));
        assert_eq!(project.settings().label(), "1080×1080 50fps");
    }
}
