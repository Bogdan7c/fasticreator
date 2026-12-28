//! Начинка составного клипа на дорожке: кадры и волна того, что лежит внутри.
//!
//! Кадры берутся у файлов содержимого, а не рисуются заново: ими уже владеет таймлайн,
//! и отдельной работы видеокарте не прибавляется. Титры и эффекты в полоске не видны.

use super::clip_body::{ClipVisuals, frame_step, grid_moment, loudness_at};
use crate::config::AppTheme;
use crate::model::ids::CompoundId;
use crate::model::media::{MediaKind, PictureKey};
use crate::model::project::{
    Clip, ClipContent, MontageView, Project, SequenceId, Track, TrackKind,
};
use crate::model::time::Time;
use crate::theme::UNTINTED;
use crate::ui::source_path::SourcePath;
use crate::ui::waveform;
use egui::{Painter, Pos2, Rangef, Rect, Vec2};

pub(super) struct CompoundBody<'a> {
    pub(super) document: &'a Project,
    pub(super) visuals: &'a dyn ClipVisuals,
    pub(super) theme: &'a AppTheme,
}

/// Что лежит внутри клипа. Копия, которая поменяла картинку, показывает свою.
enum Content<'a> {
    Shared {
        document: &'a Project,
        tracks: &'a [Track],
    },
    Own(Box<Project>),
}

impl<'a> Content<'a> {
    fn of(document: &'a Project, clip: &Clip) -> Self {
        let own = clip.has_own_pictures();
        let own = own.then(|| document.content_of(clip, clip.start()));
        if let Some(own) = own.flatten() {
            return Self::Own(Box::new(own));
        }
        let inside = clip.compound().map(SequenceId::Compound);
        let montage = inside.and_then(|inside| document.montage(inside));
        Self::Shared {
            document,
            tracks: montage.map_or(&[], |montage| montage.tracks()),
        }
    }

    fn document(&self) -> &Project {
        match self {
            Self::Shared { document, .. } => document,
            Self::Own(own) => own,
        }
    }

    fn tracks(&self) -> &[Track] {
        match self {
            Self::Shared { tracks, .. } => tracks,
            Self::Own(own) => own.tracks(),
        }
    }
}

impl<'a> CompoundBody<'a> {
    /// `span` — какой кусок содержимого показывает клип, слева направо.
    pub(super) fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        clip: &Clip,
        compound: CompoundId,
        path: &SourcePath,
    ) {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        match clip.stream() {
            MediaKind::Video => self.paint_frames(&painter, rect, clip, path),
            MediaKind::Audio => {
                let gain = |x: f32| loudness_at(clip, rect, x);
                self.paint_sound(&painter, rect, compound, path, &gain);
            }
        }
    }

    fn montage(&self, compound: CompoundId) -> Option<MontageView<'a>> {
        self.document.montage(SequenceId::Compound(compound))
    }

    fn paint_frames(&self, painter: &Painter, rect: Rect, clip: &Clip, path: &SourcePath) {
        let visible = rect.intersect(painter.clip_rect());
        let width = rect.height() * self.document.settings().frame_size().aspect_ratio();
        if !visible.is_positive() || width < 1.0 {
            return;
        }
        let content = Content::of(self.document, clip);
        let share = |x: f32| f64::from(x - rect.left()) / f64::from(rect.width());
        let first = ((visible.left() - rect.left()) / width).floor() as usize;
        let last = ((visible.right() - rect.left()) / width).ceil() as usize;
        for index in first..last {
            let left = rect.left() + index as f32 * width;
            let at = path.at(share(left));
            let step = frame_step((path.at(share(left + width)) - at).abs());
            let shown = Time::try_from_secs_f64(at.max(0.0))
                .ok()
                .and_then(|at| self.picture_at(&content, at));
            let Some((content, at)) = shown else { continue };
            // Сетка моментов — у файла: соседние плитки и соседние копии просят одни кадры.
            let grid = grid_moment(at.as_secs_f64(), step);
            let Ok(at) = Time::try_from_secs_f64(grid.max(0.0)) else {
                continue;
            };
            let Some(texture) = self.visuals.frame(content, at) else {
                continue;
            };
            // Кадр другой формы вписывается в плитку, как и в самом монтаже.
            let tile = Vec2::new(width, rect.height());
            let fitted = texture.size * (tile / texture.size).min_elem();
            let center = Pos2::new(left + width / 2.0, rect.center().y);
            painter.image(
                texture.id,
                Rect::from_center_size(center, fitted),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                UNTINTED,
            );
        }
    }

    /// Файл, чья картинка лежит выше остальных в этот момент содержимого.
    fn picture_at(&self, content: &Content<'_>, at: Time) -> Option<(PictureKey, Time)> {
        let tracks = content
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Video && track.visible());
        tracks
            .flat_map(|track| track.clips())
            .filter(|clip| clip.enabled() && clip.timeline().contains(at))
            .find_map(|clip| match clip.content() {
                ClipContent::Media(media) => {
                    let source = self.document.media_source(*media)?;
                    let found = !self.visuals.is_missing(*media);
                    found.then(|| (source.picture_key(), clip.source_time_at(at)))
                }
                ClipContent::Compound(_) => {
                    let inner = Content::of(content.document(), clip);
                    self.picture_at(&inner, clip.source_time_at(at))
                }
                ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Simulation(_)
                | ClipContent::Matter
                | ClipContent::Instrument(_)
                | ClipContent::Adjustment
                | ClipContent::Group { .. }
                | ClipContent::Force => None,
            })
    }

    fn paint_sound(
        &self,
        painter: &Painter,
        rect: Rect,
        compound: CompoundId,
        path: &SourcePath,
        gain: &dyn Fn(f32) -> f32,
    ) {
        let Some(montage) = self.montage(compound) else {
            return;
        };
        if path.is_still() {
            return;
        }
        let x_of = |share: f64| rect.left() + (share * f64::from(rect.width())) as f32;
        let tracks = montage.tracks();
        let sounding = tracks.iter().filter(|track| {
            track.kind() == TrackKind::Audio && !self.document.is_silenced(track, tracks)
        });
        for (track, clip) in sounding
            .flat_map(|track| track.clips().iter().map(move |clip| (track, clip)))
            .filter(|(_, clip)| clip.enabled())
        {
            let (left, right, inner_path) = path.through(clip);
            let part = Rect::from_x_y_ranges(Rangef::new(x_of(left), x_of(right)), rect.y_range());
            if !part.intersects(painter.clip_rect()) {
                continue;
            }
            let track_gain = track.mix().volume.gain();
            let start = clip.start().as_secs_f64();
            // Снаружи клип могли замедлить: момент внутри берётся с пути, а не с ширины.
            let gain = |x: f32| {
                let share = f64::from(x - rect.left()) / f64::from(rect.width());
                let inside = (path.at(share) - start).clamp(0.0, clip.duration().as_secs_f64());
                let local = Time::try_from_secs_f64(inside).unwrap_or(Time::ZERO);
                let at = Time::from_ticks(clip.start().ticks().saturating_add(local.ticks()));
                let automatic =
                    self.visuals.levelling(clip.id(), local) * self.visuals.ducking(track.id(), at);
                gain(x) * track_gain * clip.loudness_at(local) * automatic
            };
            match clip.content() {
                ClipContent::Media(media) => {
                    let Some(source) = self.document.media_source(*media) else {
                        continue;
                    };
                    if let Some(wave) = self.visuals.waveform(source.content_key()) {
                        let color = self.theme.clip_waveform;
                        waveform::paint(painter, part, wave, &inner_path, &gain, color);
                    }
                }
                ClipContent::Compound(inner) => {
                    let painter = painter.with_clip_rect(part.intersect(painter.clip_rect()));
                    self.paint_sound(&painter, part, *inner, &inner_path, &gain);
                }
                ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Simulation(_)
                | ClipContent::Matter
                | ClipContent::Instrument(_)
                | ClipContent::Adjustment
                | ClipContent::Group { .. }
                | ClipContent::Force => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::knowledge::Knowledge;
    use crate::model::{
        media::{MediaSourceSpec, MediaStreams},
        outside::{OutsideValue, OutsideWhat, Socket},
        project::{LinkPolicy, Material, OutsideEdit, OutsideListEdit},
    };
    use crate::test_support::DirectEdits;

    /// Копия с другой картинкой и на дорожке показывает её, а не ту, что внутри.
    #[test]
    fn a_copy_shows_its_own_picture_on_the_track() {
        let mut project = Project::new(Default::default());
        let length = Time::try_from_secs_f64(4.0).unwrap();
        let mut file = |name: &str| {
            let streams = MediaStreams::only(MediaKind::Video);
            let spec = MediaSourceSpec::new(name, streams, length);
            project.add_source(spec).unwrap()
        };
        let (common, own) = (file("common.mp4"), file("own.mp4"));
        let track = project.add_track(TrackKind::Video, "V1");
        let spec = project.whole_clip(Material::Media(common), Time::ZERO);
        let inside = project.add_clip(track, spec.unwrap()).unwrap();
        let folded = project
            .fold_into_compound(&[inside], LinkPolicy::PreserveLinks)
            .unwrap();
        project.tie_together(&Knowledge::default());
        let socket = Socket {
            clip: inside,
            what: OutsideWhat::Picture,
        };
        project
            .edit_outside_list(folded.compound, OutsideListEdit::Show(socket))
            .unwrap();
        project.tie_together(&Knowledge::default());
        let copy = folded.clips[0];
        let shown = |project: &Project| {
            let content = Content::of(project, project.clip(copy).unwrap());
            let mut clips = content.tracks().iter().flat_map(|track| track.clips());
            clips.next().unwrap().media_source().unwrap()
        };
        assert_eq!(shown(&project), common);
        let id = project.face_of(folded.compound)[0].id;
        let put = OutsideEdit::Put(vec![(id, OutsideValue::Picture(own))]);
        project.edit_outside(copy, put).unwrap();
        assert_eq!(shown(&project), own);
    }
}
