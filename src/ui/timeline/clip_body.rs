//! Начинка клипов: кадры видео и форма волны вместо декоративных рисунков.
//!
//! Рисуется только видимая часть клипа. Чего ещё нет в кэше, панель запоминает
//! как пожелание, а запросы движку отправляет владелец кэша после отрисовки.
use super::{compound_body::CompoundBody, notes_on_clip};
use crate::model::ids::{ClipId, MediaId, TrackId};
use crate::model::sound_care::SoundRole;
use crate::theme::{AppTheme, UNTINTED};
use crate::{
    media::payload::Waveform,
    model::{
        media::{MediaContentKey, MediaKind, PictureKey},
        project::{Clip, ClipContent, Project},
        time::Time,
    },
    ui::source_path::SourcePath,
    ui::waveform,
};
use egui::{Align2, FontId, Painter, Pos2, Rect, load::SizedTexture};

/// Кадры берутся на сетке с шагом в степень двойки: соседние масштабы таймлайна
/// пользуются одними и теми же картинками. Мельче этого шага полоска не бывает.
const FINEST_FRAME_STEP: f64 = 1.0 / 32.0;
/// Уже этой ширины подпись не помещается, хватает цвета.
const MISSING_LABEL_WIDTH: f32 = 70.0;

/// Картинки и волны, которые видит таймлайн.
pub trait ClipVisuals {
    /// Кадр источника или ближайший уже готовый, пока нужный рисуется.
    fn frame(&self, picture: PictureKey, at: Time) -> Option<SizedTexture>;
    fn waveform(&self, content: MediaContentKey) -> Option<&Waveform>;
    /// Файл материала не найден: показать и проиграть нечего.
    fn is_missing(&self, media: MediaId) -> bool;
    /// Во сколько раз выравнивание голоса меняет звук клипа в момент от его начала.
    fn levelling(&self, clip: ClipId, local: Time) -> f32;
    /// Во сколько раз дорожка тише в этот момент, потому что уступает речи.
    fn ducking(&self, track: TrackId, at: Time) -> f32;
    /// Чем занята звуковая дорожка. `None` — на ней пусто.
    fn role(&self, track: TrackId) -> Option<SoundRole>;
}

/// Клип без файла красный и подписан: иначе он выглядит как обычный, а в просмотре чернота.
fn paint_missing(painter: &Painter, rect: Rect, theme: &AppTheme) {
    painter.rect_filled(rect, 2.0, theme.clip_missing);
    let visible = rect.intersect(painter.clip_rect());
    if visible.width() > MISSING_LABEL_WIDTH {
        painter.text(
            visible.center(),
            Align2::CENTER_CENTER,
            "Missing file",
            FontId::proportional(11.0),
            theme.clip_label,
        );
    }
}

/// Во сколько раз клип, который занимает `rect`, меняет размах волны под точкой `x`.
pub(super) fn loudness_at(clip: &Clip, rect: Rect, x: f32) -> f32 {
    clip.loudness_at(local_time_at(clip, rect, x))
}

/// Момент от начала клипа под точкой `x`.
fn local_time_at(clip: &Clip, rect: Rect, x: f32) -> Time {
    let share = f64::from(x - rect.left()) / f64::from(rect.width());
    Time::from_ticks((share.clamp(0.0, 1.0) * clip.duration().ticks() as f64) as i64)
}

/// Клип на экране.
pub(super) struct ClipBody<'a> {
    pub(super) clip: &'a Clip,
    pub(super) track: TrackId,
    pub(super) document: &'a Project,
    pub(super) visuals: &'a dyn ClipVisuals,
    pub(super) theme: &'a AppTheme,
}

impl ClipBody<'_> {
    /// `rect` — место начинки во всю длину клипа, даже если часть за краем панели.
    pub(super) fn paint(&self, painter: &Painter, rect: Rect) {
        let path = SourcePath::of_clip(self.clip);
        let media = match self.clip.content() {
            ClipContent::Media(media) => media,
            ClipContent::Compound(compound) if rect.is_positive() => {
                let body = CompoundBody {
                    document: self.document,
                    visuals: self.visuals,
                    theme: self.theme,
                };
                return body.paint(painter, rect, self.clip, *compound, &path);
            }
            ClipContent::Instrument(_) if rect.is_positive() => {
                return notes_on_clip::paint(painter, rect, self.document, self.clip, self.theme);
            }
            _ => return,
        };
        let Some(source) = self.document.media_source(*media) else {
            return;
        };
        if !rect.is_positive() {
            return;
        }
        if self.visuals.is_missing(*media) {
            paint_missing(painter, rect, self.theme);
            return;
        }
        match self.clip.stream() {
            MediaKind::Video => {
                let aspect = source
                    .frame_size()
                    .unwrap_or(self.document.settings().frame_size())
                    .aspect_ratio();
                self.paint_frames(painter, rect, &path, (source.picture_key(), aspect));
            }
            MediaKind::Audio => {
                if let Some(wave) = self.visuals.waveform(source.content_key()) {
                    let gain = |x: f32| {
                        let local = local_time_at(self.clip, rect, x);
                        self.clip.loudness_at(local) * self.automatic_gain(local)
                    };
                    let color = self.theme.clip_waveform;
                    waveform::paint(painter, rect, wave, &path, &gain, color);
                }
            }
        }
    }

    /// Что с громкостью делает автоматика: волна показывает звук таким, каким он слышен.
    fn automatic_gain(&self, local: Time) -> f32 {
        let at = Time::from_ticks(self.clip.start().ticks().saturating_add(local.ticks()));
        self.visuals.levelling(self.clip.id(), local) * self.visuals.ducking(self.track, at)
    }

    fn paint_frames(
        &self,
        painter: &Painter,
        rect: Rect,
        path: &SourcePath,
        (picture, aspect): (PictureKey, f32),
    ) {
        let visible = rect.intersect(painter.clip_rect());
        let width = rect.height() * aspect;
        if !visible.is_positive() || width < 1.0 {
            return;
        }
        let share = |x: f32| f64::from(x - rect.left()) / f64::from(rect.width());
        // Кадры привязаны к началу клипа: при прокрутке они едут вместе с ним.
        let first = ((visible.left() - rect.left()) / width).floor() as usize;
        let last = ((visible.right() - rect.left()) / width).ceil() as usize;
        for index in first..last {
            let left = rect.left() + index as f32 * width;
            // На медленном участке соседние плитки ближе друг к другу во времени файла.
            let at = path.at(share(left));
            let step = frame_step((path.at(share(left + width)) - at).abs());
            let Ok(at) = Time::try_from_secs_f64(grid_moment(at, step)) else {
                continue;
            };
            let Some(texture) = self.visuals.frame(picture, at.max(Time::ZERO)) else {
                continue;
            };
            // Последний кадр обрезается краем клипа, а не вылезает за него.
            let right = (left + width).min(rect.right());
            painter.image(
                texture.id,
                Rect::from_x_y_ranges(left..=right, rect.y_range()),
                Rect::from_min_max(Pos2::ZERO, Pos2::new((right - left) / width, 1.0)),
                UNTINTED,
            );
        }
    }
}

/// Шаг плиток считается вычитанием: погрешность не должна раздробить сетку ровно на границе.
const STEP_SLACK: f64 = 1e-6;

/// Момент сетки, которому принадлежит `at`.
pub(super) fn grid_moment(at: f64, step: f64) -> f64 {
    (at / step + STEP_SLACK).floor() * step
}

/// Самый крупный шаг сетки, при котором соседние кадры полоски ещё различаются.
pub(super) fn frame_step(seconds_per_frame: f64) -> f64 {
    let step = 2.0_f64.powf((seconds_per_frame.max(FINEST_FRAME_STEP).log2() + STEP_SLACK).floor());
    step.max(FINEST_FRAME_STEP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind},
        time::TimeRange,
    };
    use crate::test_support::DirectEdits;
    use egui::vec2;
    use std::cell::RefCell;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    #[derive(Default)]
    struct Recorder(RefCell<Vec<f64>>);

    impl ClipVisuals for Recorder {
        fn frame(&self, _picture: PictureKey, at: Time) -> Option<SizedTexture> {
            self.0.borrow_mut().push(at.as_secs_f64());
            None
        }
        fn waveform(&self, _content: MediaContentKey) -> Option<&Waveform> {
            None
        }
        fn is_missing(&self, _media: MediaId) -> bool {
            false
        }

        fn levelling(&self, _clip: ClipId, _local: Time) -> f32 {
            1.0
        }

        fn ducking(&self, _track: TrackId, _at: Time) -> f32 {
            1.0
        }

        fn role(&self, _track: TrackId) -> Option<SoundRole> {
            None
        }
    }

    /// Какие моменты файла просит клип с 10-й по 30-ю секунду на двойной скорости.
    fn requested(rect: Rect, window: Rect) -> Vec<f64> {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Video, "V1");
        let source = project
            .add_source(MediaSourceSpec::new(
                "clip",
                MediaStreams::only(MediaKind::Video),
                seconds(60.0),
            ))
            .unwrap();
        let clip = project
            .add_clip(
                track,
                ClipSpec::media(
                    "clip",
                    source,
                    TimeRange::new(Time::ZERO, seconds(10.0)).unwrap(),
                    seconds(10.0),
                    Speed::from_multiplier(2.0).unwrap(),
                ),
            )
            .unwrap();
        let visuals = Recorder::default();
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let body = ClipBody {
                clip: project.clip(clip).unwrap(),
                track,
                document: &project,
                visuals: &visuals,
                theme: &AppTheme::default(),
            };
            body.paint(&ui.ctx().debug_painter().with_clip_rect(window), rect);
        });
        output.textures_delta.clear();
        visuals.0.into_inner()
    }

    #[test]
    fn strip_follows_trim_and_speed_on_a_shared_grid() {
        // Кадр 16:9 высотой 45 точек шириной 80: на 800 точек приходится десять кадров.
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 45.0));
        let times = requested(rect, rect);
        assert_eq!(
            times,
            (0..10)
                .map(|n| 10.0 + 2.0 * f64::from(n))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn only_visible_frames_are_requested() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(80_000.0, 45.0));
        let window = Rect::from_min_size(Pos2::new(40_000.0, 0.0), vec2(400.0, 45.0));
        let times = requested(rect, window);
        assert!(times.len() <= 6, "{times:?}");
        assert!(
            times.iter().all(|at| (19.9..20.2).contains(at)),
            "{times:?}"
        );
    }

    #[test]
    fn neighbouring_zoom_levels_share_frames() {
        assert_eq!(frame_step(3.0), 2.0);
        assert_eq!(frame_step(2.1), 2.0);
        assert_eq!(frame_step(0.3), 0.25);
        assert_eq!(frame_step(0.0001), FINEST_FRAME_STEP);
    }
}
