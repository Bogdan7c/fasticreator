//! Монтаж из одного клипа: по нему физика узнаёт, какой формы его картинка.
use super::{Clip, ClipFades, LaidArea, Project, TrackKind};
use crate::model::{
    clip_style::ClipStyle,
    keyframe::{ClipKeyframes, MotionPath, ParameterTracks, StyleParameter},
    mask::MaskStack,
    motion::ClipMotions,
    motion_blur::ClipBlur,
    shape::{Shape, ShapeKind, ShapeKnob},
};
use property::KnobValue;

/// Картинка клипа отдельно от всего, что двигает её по кадру.
#[derive(Debug, Clone)]
pub struct BareClip {
    /// Монтаж из двух дорожек: сверху сам клип, под ним белый лист во весь кадр.
    pub project: Project,
    /// Во сколько раз точка картинки клипа здесь больше обычной.
    pub zoom: f32,
}

/// Доля кадра, которую занимает картинка: у самого края контур обрезался бы.
const ROOM: f32 = 0.94;

impl Project {
    /// Клип стоит посреди кадра и занимает его почти целиком, какой бы мелкой ни была его картинка `area`: так контур
    /// выходит одинаково точным и у значка, и у снимка.
    pub fn bare(&self, clip: &Clip, area: LaidArea) -> Option<BareClip> {
        let frame = self.settings().frame_size();
        let sides = [
            frame.width() as f32 / area.size.x,
            frame.height() as f32 / area.size.y,
        ];
        let zoom = sides[0].min(sides[1]) * ROOM;
        if !zoom.is_finite() || zoom <= 0.0 {
            return None;
        }
        let mut own = clip.clone();
        if clip.is_brittle() {
            own.silhouette = MaskStack::default();
        }
        let mut style = ClipStyle {
            crop: clip.style.crop,
            ..ClipStyle::default()
        };
        style.set_scale_axes(zoom * 100.0, zoom * 100.0);
        // Масштаб не бывает каким угодно: мелкий значок займёт меньше места.
        let zoom = style.scale / 100.0;
        (style.pos_x, style.pos_y) = (-area.center.x * zoom, -area.center.y * zoom);
        own.style = style;
        let kept = own.keyframes.iter().filter(|(knob, _)| cuts(*knob));
        let kept = kept.map(|(knob, track)| (knob, track.clone()));
        own.keyframes =
            ClipKeyframes::new(ParameterTracks::from_tracks(kept), MotionPath::default());
        own.fades = ClipFades::default();
        own.motions = ClipMotions::default();
        own.blur = ClipBlur::default();
        (own.follow, own.belonging, own.beside) = (None, None, None);
        (own.matte, own.copies, own.physics, own.link) = (None, None, None, None);
        own.frames = Default::default();
        let mut project = Self {
            tracks: Vec::new(),
            markers: Vec::new(),
            transitions: Vec::new(),
            ..self.clone()
        };
        let range = clip.timeline();
        let above = project.add_track(TrackKind::Text, "");
        let sheet = project.add_track(TrackKind::Text, "");
        let mut shape = Shape::fitting(ShapeKind::Rectangle, frame);
        for (knob, side) in ShapeKnob::SIZE
            .into_iter()
            .zip([frame.width(), frame.height()])
        {
            shape.set_constant(knob.id(), &KnobValue::Number(side as f32));
        }
        let white = KnobValue::Color([1.0; 4]);
        shape.set_constant(ShapeKnob::FillColor.id(), &white);
        project
            .add_clip(sheet, super::ClipSpec::shape(shape, range))
            .ok()?;
        let track = project
            .tracks
            .iter_mut()
            .find(|track| track.id() == above)?;
        track.clips.push(own);
        Some(BareClip { project, zoom })
    }
}

/// Обрезка форму меняет, а место, размер и прозрачность — нет.
const fn cuts(parameter: StyleParameter) -> bool {
    use StyleParameter as Style;
    matches!(
        parameter,
        Style::CropLeft | Style::CropRight | Style::CropTop | Style::CropBottom
    )
}
