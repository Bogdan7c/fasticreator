//! Правка отдельных свойств вида клипа.
//!
//! Правка называет только то, что поменяли. Остальное остаётся таким, каким его застанет исполнение: кто-то мог изменить
//! соседнее свойство, пока эта правка собиралась.
use super::ClipStyle;
use crate::model::{
    blend::BlendMode,
    detail::DetailCare,
    difference::Property,
    keyframe::{KeyframeError, StyleParameter, exact_value, write_parameters},
    mask::MaskVector,
    wanted::Wanted,
};

/// Одно свойство вида и его новое значение.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StyleEdit {
    /// Свойство с ползунком, в тех же единицах, что и у ключей.
    Number(StyleParameter, f64),
    /// Точка, вокруг которой клип растёт и вертится.
    Pivot(MaskVector),
    /// Анимируется ли место двумя ручками вместо пути.
    SeparateAxes(bool),
    UniformScale(bool),
    Blend(BlendMode),
    Stabilize(bool),
    /// Сколько шума убрать, в процентах.
    Denoise(u8),
    Detail(DetailCare),
    AutoReframe(bool),
}

impl StyleEdit {
    /// Что правка меняет.
    pub fn property(&self) -> Property {
        match self {
            Self::Number(parameter, _) => Property::Knob(parameter.described().knob().id()),
            Self::Pivot(_) => Property::Field("pivot"),
            Self::SeparateAxes(_) => Property::Field("separate_axes"),
            Self::UniformScale(_) => Property::Field("uniform_scale"),
            Self::Blend(_) => Property::Field("blend"),
            Self::Stabilize(_) => Property::Field("stabilize"),
            Self::Denoise(_) => Property::Field("denoise"),
            Self::Detail(_) => Property::Field("detail"),
            Self::AutoReframe(_) => Property::Field("auto_reframe"),
        }
    }
}

/// Больше ста процентов не убрать.
const WHOLE: u8 = 100;

impl ClipStyle {
    /// Правки, после которых вид `before` становится этим. Одинаковое в них не попадает.
    pub fn edits_since(&self, before: &Self) -> Vec<StyleEdit> {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            scale: _,
            scale_y,
            pos_x: _,
            pos_y: _,
            pivot,
            separate_axes,
            rotation: _,
            opacity: _,
            uniform_scale,
            crop: _,
            volume: _,
            blend,
            stabilize,
            denoise,
            detail,
            auto_reframe,
        } = self;
        let mut edits = Vec::new();
        let mut note = |is_other: bool, edit: StyleEdit| edits.extend(is_other.then_some(edit));
        note(
            *uniform_scale != before.uniform_scale,
            StyleEdit::UniformScale(*uniform_scale),
        );
        note(
            *separate_axes != before.separate_axes,
            StyleEdit::SeparateAxes(*separate_axes),
        );
        for parameter in StyleParameter::ALL {
            // С закрытыми пропорциями своего размера у второй оси нет, а хранится она и под замком.
            let is_other = match parameter {
                StyleParameter::ScaleY => !uniform_scale && *scale_y != before.scale_y,
                _ => parameter.read(self) != parameter.read(before),
            };
            note(
                is_other,
                StyleEdit::Number(parameter, exact_value(parameter, self)),
            );
        }
        note(*pivot != before.pivot, StyleEdit::Pivot(*pivot));
        note(*blend != before.blend, StyleEdit::Blend(*blend));
        note(
            *stabilize != before.stabilize,
            StyleEdit::Stabilize(*stabilize),
        );
        note(*denoise != before.denoise, StyleEdit::Denoise(*denoise));
        note(*detail != before.detail, StyleEdit::Detail(*detail));
        note(
            *auto_reframe != before.auto_reframe,
            StyleEdit::AutoReframe(*auto_reframe),
        );
        edits
    }

    /// Берёт у `now` выбранные свойства. Дрожь округления, как и в записях, правкой не считается.
    pub(crate) fn take(&mut self, now: &Self, wanted: Wanted<'_>) {
        let edits = now.settled_on(self).edits_since(self).into_iter();
        let edits: Vec<_> = edits.filter(|edit| wanted.has(edit.property())).collect();
        if edits.is_empty() {
            return;
        }
        // Под замком пропорций второй оси нет, а хранится она вместе с ним.
        let takes_scale = |edit: &StyleEdit| {
            matches!(
                edit,
                StyleEdit::Number(StyleParameter::Scale | StyleParameter::ScaleY, _)
                    | StyleEdit::UniformScale(_)
            )
        };
        let taken = self.with_edits(&edits);
        debug_assert!(taken.is_ok(), "значения взяты у верного документа");
        if let Ok(taken) = taken {
            *self = taken;
        }
        if edits.iter().any(takes_scale) {
            self.scale_y = now.scale_y;
        }
    }

    /// Этот же вид после правок. Не число — отказ целиком.
    pub fn with_edits(&self, edits: &[StyleEdit]) -> Result<Self, KeyframeError> {
        let mut style = self.clone();
        let mut numbers = Vec::new();
        for edit in edits {
            match *edit {
                StyleEdit::Number(_, value) if !(value as f32).is_finite() => {
                    return Err(KeyframeError::NotFiniteValue);
                }
                StyleEdit::Pivot(place) if !(place.x.is_finite() && place.y.is_finite()) => {
                    return Err(KeyframeError::NotFiniteValue);
                }
                StyleEdit::Number(parameter, value) => numbers.push((parameter, value)),
                StyleEdit::Pivot(place) => style.pivot = place,
                StyleEdit::SeparateAxes(separate) => style.separate_axes = separate,
                StyleEdit::UniformScale(uniform) => style.set_uniform_scale(uniform),
                StyleEdit::Blend(mode) => style.blend = mode,
                StyleEdit::Stabilize(on) => style.stabilize = on,
                StyleEdit::Denoise(percent) => style.denoise = percent.min(WHOLE),
                StyleEdit::Detail(care) => style.detail = care,
                StyleEdit::AutoReframe(on) => style.auto_reframe = on,
            }
        }
        write_parameters(&mut style, &numbers);
        Ok(style)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::model::detail::DetailSize;

    /// Вид, у которого каждое свойство не такое, как обычно.
    fn all_changed() -> ClipStyle {
        let mut style = ClipStyle::default();
        style.set_uniform_scale(false);
        for (index, parameter) in StyleParameter::ALL.into_iter().enumerate() {
            parameter.write(&mut style, 11.0 + index as f32);
        }
        style.pivot = MaskVector::new(7.0, -3.0);
        style.separate_axes = true;
        style.blend = BlendMode::Multiply;
        style.stabilize = true;
        style.denoise = 35;
        style.detail = DetailCare {
            strength: 60,
            size: DetailSize::default(),
            ..DetailCare::default()
        };
        style.auto_reframe = true;
        style
    }

    #[test]
    fn edits_carry_every_property_both_ways() {
        let (usual, changed) = (ClipStyle::default(), all_changed());
        for (before, after) in [(&usual, &changed), (&changed, &usual)] {
            let edits = after.edits_since(before);
            // Под замком пропорций второй оси нет: её никто и не менял.
            let locked = usize::from(after.uniform_scale);
            let all = StyleParameter::ALL.len() + 8 - locked;
            assert_eq!(edits.len(), all, "{edits:?}");
            let edited = before.with_edits(&edits).unwrap();
            assert_eq!(edited.edits_since(after), []);
        }
        assert_eq!(changed.edits_since(&changed), []);
    }

    /// Правка одного свойства не возвращает остальные к тому, что видел её автор.
    #[test]
    fn a_neighbour_changed_meanwhile_survives() {
        let mut seen = ClipStyle::default();
        seen.set_uniform_scale(false);
        let current = all_changed();
        for edit in current.edits_since(&seen) {
            // Автор видел обычный вид и сменил одно свойство, а документ тем временем поменялся весь.
            let wanted = seen.with_edits(&[edit]).unwrap();
            let edits = wanted.edits_since(&seen);
            assert_eq!(edits.len(), 1, "{edit:?}");
            assert_eq!(current.with_edits(&edits).unwrap(), current, "{edit:?}");
        }
    }

    /// Края подрезки упираются друг в друга. Оба новых встают вместе, а не по очереди об прежние.
    #[test]
    fn crop_edges_move_together() {
        let cropped = |left, right| {
            let mut style = ClipStyle::default();
            style.set_crop(crate::model::clip_style::CropInsets::new(
                left, right, 0.0, 0.0,
            ));
            style
        };
        let (before, after) = (cropped(0.1, 0.8), cropped(0.5, 0.25));
        let edited = before.with_edits(&after.edits_since(&before)).unwrap();
        assert_eq!(edited.crop(), after.crop());
    }

    #[test]
    fn a_locked_proportion_moves_both_axes() {
        let scale = [StyleEdit::Number(StyleParameter::Scale, 40.0)];
        let mut style = ClipStyle::default().with_edits(&scale).unwrap();
        style.set_uniform_scale(false);
        assert_eq!((style.scale_x(), style.scale_y()), (40.0, 40.0));
        let stretched = [StyleEdit::Number(StyleParameter::ScaleY, 90.0)];
        let style = style.with_edits(&stretched).unwrap();
        assert_eq!((style.scale_x(), style.scale_y()), (40.0, 90.0));
    }

    #[test]
    fn what_is_not_a_number_is_refused_whole() {
        let style = ClipStyle::default();
        let refused = Err(KeyframeError::NotFiniteValue);
        let opacity = StyleEdit::Number(StyleParameter::Opacity, 10.0);
        let broken = StyleEdit::Number(StyleParameter::Rotation, f64::NAN);
        let endless = StyleEdit::Number(StyleParameter::PositionX, f64::MAX);
        assert_eq!(style.with_edits(&[opacity, broken]), refused);
        assert_eq!(style.with_edits(&[endless]), refused);
        let nowhere = StyleEdit::Pivot(MaskVector::new(f32::INFINITY, 0.0));
        assert_eq!(style.with_edits(&[nowhere]), refused);
        let most = style.with_edits(&[StyleEdit::Denoise(u8::MAX)]).unwrap();
        assert_eq!(most.denoise, 100);
    }
}
