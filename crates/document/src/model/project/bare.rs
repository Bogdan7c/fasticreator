//! Монтаж из одного клипа: по нему физика узнаёт, какой формы его картинка.
use super::{Clip, ClipFades, LaidArea, Project, TrackKind};
use crate::model::{
    clip_style::ClipStyle,
    creative::{EffectInstance, EffectKind},
    ids::IdAllocator,
    keyframe::{ClipKeyframes, MotionPath, ParameterTracks, StyleParameter},
    mask::MaskStack,
    motion::ClipMotions,
    motion_blur::ClipBlur,
    shape::{Shape, ShapeKind, ShapeKnob},
};
use effect_catalog::built_in;
use property::KnobValue;

/// Раздел встроенных эффектов, которые меняют только цвет.
const COLOR: &str = "Color";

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
        own.effects.forget(keeps_form);
        own.fades = ClipFades::default();
        own.motions = ClipMotions::default();
        own.blur = ClipBlur::default();
        (own.follow, own.belonging, own.beside) = (None, None, None);
        (own.matte, own.copies, own.physics, own.link) = (None, None, None, None);
        own.frames = Default::default();
        let mut project = Self {
            montage: Default::default(),
            // Монтаж собирают только ради силуэта. Со счётчиком документа его номера вышли бы каждый раз другими, и по ним одно и то же падение было бы не узнать.
            ids: IdAllocator::temporary(),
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
            .tracks_mut()
            .iter_mut()
            .find(|track| track.id() == above)?;
        track.clips.push(own);
        Some(BareClip { project, zoom })
    }
}

impl Clip {
    /// Этот же клип, но ещё не поставленный посреди кадра. Куда и насколько крупно его ставят, следует из рамки картинки, а она бывает и от шрифтов компьютера: о самом монтаже это не
    /// говорит ничего.
    #[must_use]
    pub fn unplaced(&self) -> Self {
        let mut own = self.clone();
        own.style.set_scale_axes(100.0, 100.0);
        (own.style.pos_x, own.style.pos_y) = (0.0, 0.0);
        own
    }
}

/// Эффект, от которого силуэт точно не меняется: без него правка цвета не заставляет снимать все кадры заново. Про чужой
/// эффект этого не узнать, даже если он назвал себя цветным.
fn keeps_form(effect: &EffectInstance) -> bool {
    match effect.kind() {
        EffectKind::Lut(_) => true,
        EffectKind::Catalog(settings) => {
            let own = settings.effect();
            let is_ours = built_in::effect(own.id()).is_some_and(|known| known == own);
            effect.ripples().is_some() || (is_ours && own.category() == COLOR)
        }
        EffectKind::Unknown(_) => false,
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::model::{
        mask::MaskVector,
        project::ClipSpec,
        time::{Time, TimeRange},
    };
    use effect_catalog::Settings;
    use property::Id;
    use std::sync::Arc;

    /// Цвет и рябь силуэта не меняют, и снимать его заново из-за них не нужно, а ключ по цвету вырезает.
    #[test]
    fn only_effects_that_may_change_the_form_are_kept() {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T");
        let range = TimeRange::new(Time::ZERO, Time::from_ticks(1_000_000)).unwrap();
        let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range);
        let star = project.add_clip(track, star).unwrap();
        for name in ["correction", "curves", "ripples", "chroma_key", "warp"] {
            let effect = built_in::effect(Id::new(name).unwrap()).unwrap();
            let kind = EffectKind::Catalog(Settings::new(Arc::clone(effect)));
            project.add_clip_effect(star, kind).unwrap();
        }
        let area = LaidArea {
            center: MaskVector::new(0.0, 0.0),
            size: MaskVector::new(100.0, 100.0),
        };
        let bare = project.bare(project.clip(star).unwrap(), area).unwrap();
        let kept = bare.project.clip(star).unwrap().effects().instances();
        let kept = kept.iter().filter_map(|effect| effect.kind().catalog_id());
        let kept: Vec<_> = kept.map(|id| id.as_str().to_owned()).collect();
        assert_eq!(kept, ["chroma_key", "warp"]);
        let free = project.free_number();
        let again = project.bare(project.clip(star).unwrap(), area).unwrap();
        assert_eq!(
            again.project, bare.project,
            "номера у монтажа каждый раз одни"
        );
        assert_eq!(
            project.free_number(),
            free,
            "и документ своих на него не тратит"
        );
    }
}
