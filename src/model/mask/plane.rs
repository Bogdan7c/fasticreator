//! Перевод места маски между её началом отсчёта и кадром проекта.
use super::{MaskAnchor, MaskVector};
use crate::model::{clip_style::ClipStyle, tracking::Pose};

/// Плоскость, в которой записаны координаты маски. Кадр отсчитывается от своей середины.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaskPlane {
    center: MaskVector,
    scale: MaskVector,
    rotation: f32,
    sin: f32,
    cos: f32,
}

impl MaskPlane {
    /// `clip` — вид клипа в тот момент, который сейчас на экране.
    pub fn new(anchor: MaskAnchor, clip: &ClipStyle) -> Self {
        match anchor {
            MaskAnchor::Clip => {
                let (sin, cos) = clip.rotation.to_radians().sin_cos();
                // Клип нулевого размера не виден, но делить на ноль всё равно нельзя.
                let scale = |percent: f32| (percent / 100.0).max(f32::EPSILON);
                Self {
                    center: MaskVector::new(clip.pos_x, clip.pos_y),
                    scale: MaskVector::new(scale(clip.scale_x()), scale(clip.scale_y())),
                    rotation: clip.rotation,
                    sin,
                    cos,
                }
            }
            MaskAnchor::Frame => Self {
                center: MaskVector::ZERO,
                scale: MaskVector::new(1.0, 1.0),
                rotation: 0.0,
                sin: 0.0,
                cos: 1.0,
            },
        }
    }

    /// Место плоскости в кадре.
    pub fn to_frame(self, place: MaskVector) -> MaskVector {
        let (x, y) = (place.x * self.scale.x, place.y * self.scale.y);
        let turned = MaskVector::new(self.cos * x - self.sin * y, self.sin * x + self.cos * y);
        turned.plus(self.center)
    }

    /// Место кадра на этой плоскости: обратный перевод.
    pub fn place_on(self, place: MaskVector) -> MaskVector {
        let MaskVector { x, y } = place.minus(self.center);
        MaskVector::new(
            (self.cos * x + self.sin * y) / self.scale.x,
            (self.cos * y - self.sin * x) / self.scale.y,
        )
    }

    /// Положение предмета с этой плоскости в кадре. У неровно растянутого клипа размер берётся
    /// средним.
    pub fn pose_to_frame(self, pose: &Pose) -> Pose {
        Pose {
            place: self.to_frame(pose.place),
            scale: pose.scale * (self.scale.x * self.scale.y).sqrt(),
            rotation: pose.rotation + self.rotation,
        }
    }

    /// Положение предмета из кадра на этой плоскости.
    pub fn pose_on(self, pose: &Pose) -> Pose {
        Pose {
            place: self.place_on(pose.place),
            scale: pose.scale / (self.scale.x * self.scale.y).sqrt(),
            rotation: pose.rotation - self.rotation,
        }
    }

    /// Во сколько раз кадр крупнее плоскости по каждой оси.
    pub(super) const fn scale(self) -> MaskVector {
        self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_returns_from_the_frame_unchanged() {
        let mut clip = ClipStyle {
            pos_x: 100.0,
            pos_y: -40.0,
            rotation: 90.0,
            ..ClipStyle::default()
        };
        clip.set_uniform_scale(false);
        clip.set_scale_axes(50.0, 200.0);
        let plane = MaskPlane::new(MaskAnchor::Clip, &clip);
        let place = MaskVector::new(100.0, 10.0);
        let shown = plane.to_frame(place);
        // Вдвое уже, вдвое выше, повёрнуто по часовой стрелке и сдвинуто.
        assert!(
            shown.minus(MaskVector::new(80.0, 10.0)).length() < 1e-3,
            "{shown:?}"
        );
        assert!(plane.place_on(shown).minus(place).length() < 1e-3);
        let still = MaskPlane::new(MaskAnchor::Frame, &clip);
        assert_eq!(still.to_frame(place), place);
    }
}
