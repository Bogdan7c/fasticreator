//! Поза в пикселях кадра: как она ложится на ручки клипа.
use super::Pose;
use crate::model::{clip_style::ClipStyle, mask::MaskVector, settings::FrameSize};

/// Отклонение картинки от места, которое задали ручки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift {
    by: MaskVector,
    /// Во сколько раз картинка больше.
    scale: f32,
    rotation: f32,
}

impl Shift {
    /// Доли сдвига считаются от ширины и высоты кадра проекта.
    pub fn new(pose: Pose, frame: FrameSize) -> Self {
        Self {
            by: MaskVector::new(
                pose.x / 100.0 * frame.width() as f32,
                pose.y / 100.0 * frame.height() as f32,
            ),
            scale: pose.scale / 100.0,
            rotation: pose.rotation,
        }
    }

    /// Клип стоит на своём месте.
    pub fn is_none(self) -> bool {
        self.by == MaskVector::ZERO && self.scale == 1.0 && self.rotation == 0.0
    }

    /// Сдвиг и поворот без размера: у ручки размера есть нижний предел, а Pop растёт от нуля.
    pub fn place(self, mut own: ClipStyle) -> ClipStyle {
        own.pos_x += self.by.x;
        own.pos_y += self.by.y;
        own.rotation += self.rotation;
        own
    }

    pub fn apply(self, own: ClipStyle) -> ClipStyle {
        let mut shown = self.place(own);
        if self.scale != 1.0 {
            let (x, y) = (shown.scale_x() * self.scale, shown.scale_y() * self.scale);
            shown.set_scale_axes(x, y);
        }
        shown
    }

    /// Обратно к [`Self::apply`].
    pub fn undo(self, mut shown: ClipStyle) -> ClipStyle {
        shown.pos_x -= self.by.x;
        shown.pos_y -= self.by.y;
        shown.rotation -= self.rotation;
        if self.scale != 1.0 && self.scale > 0.0 {
            let (x, y) = (shown.scale_x() / self.scale, shown.scale_y() / self.scale);
            shown.set_scale_axes(x, y);
        }
        shown
    }
}

/// Клип со всеми движениями: ручки и то, чего среди них нет.
#[derive(Debug, Clone, PartialEq)]
pub struct PosedLook {
    /// Ручки; размер здесь ещё без движения.
    pub style: ClipStyle,
    /// Размер осей в долях.
    pub scale: [f32; 2],
    /// Где середина клипа: он растёт от своей точки вращения.
    pub middle: MaskVector,
    /// Видимость от нуля до единицы.
    pub opacity: f32,
}

impl PosedLook {
    pub fn new(style: ClipStyle, pose: Pose) -> Self {
        let factor = pose.scale / 100.0;
        let fixed = style.pivot_place();
        Self {
            scale: [style.scale_x(), style.scale_y()].map(|axis| axis / 100.0 * factor),
            // Точка вращения стоит, а середина приближается к ней вместе с размером.
            middle: fixed.plus(style.middle().minus(fixed).times(factor)),
            opacity: style.opacity / 100.0 * pose.opacity / 100.0,
            style,
        }
    }

    /// Где на экране точка нетронутого клипа.
    pub fn on_frame(&self, spot: MaskVector) -> MaskVector {
        let [wide, tall] = self.scale;
        let grown = MaskVector::new(spot.x * wide, spot.y * tall);
        self.middle.plus(grown.turned(self.style.rotation))
    }

    /// Обратно: какая точка клипа стоит на экране в `place`. У клипа, сжатого в точку, ответа нет.
    pub fn untouched(&self, place: MaskVector) -> Option<MaskVector> {
        let own = place.minus(self.middle).turned(-self.style.rotation);
        let [wide, tall] = self.scale;
        let spot = MaskVector::new(own.x / wide, own.y / tall);
        spot.is_finite().then_some(spot)
    }
}
