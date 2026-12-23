//! Привязка: что титр, клип или маска перенимает у предмета.
use super::{Pose, Sight};
use crate::model::{
    clip_style::ClipStyle,
    ids::ObjectId,
    mask::{MaskLook, MaskParameter, MaskValues, MaskVector},
};

/// Что делать, пока предмета не видно.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WhenHidden {
    /// Плавно исчезнуть и появиться вместе с ним.
    #[default]
    Fade,
    /// Ждать там, где предмет видели последний раз.
    Wait,
    /// Плыть дальше по догадке.
    Continue,
}

/// Привязка к предмету. Собственные место, размер и поворот привязанного остаются его ручками, а
/// движение предмета прибавляется к ним.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Follow {
    pub object: ObjectId,
    /// Где предмет был в момент привязки. Тогда привязанное стояло ровно по своим ручкам.
    /// Отсчёт тот же, что у привязанного: кадр проекта или, у приклеенной к клипу маски, клип.
    pub home: Pose,
    pub position: bool,
    pub size: bool,
    pub rotation: bool,
    /// Сглаживание пути в процентах.
    pub smoothing: f32,
    pub when_hidden: WhenHidden,
}

/// Дрожь в доли пикселя убирает уже такое сглаживание, а резких движений оно ещё не смазывает.
const USUAL_SMOOTHING: f32 = 10.0;

impl Follow {
    /// Подпись или картинка рядом с предметом: едет за ним, но сама не вертится и не растёт.
    pub const fn beside(object: ObjectId, home: Pose) -> Self {
        Self {
            object,
            home,
            position: true,
            size: false,
            rotation: false,
            smoothing: USUAL_SMOOTHING,
            when_hidden: WhenHidden::Fade,
        }
    }

    /// Маска поверх предмета: повторяет его целиком.
    pub const fn covering(object: ObjectId, home: Pose) -> Self {
        Self {
            size: true,
            rotation: true,
            ..Self::beside(object, home)
        }
    }

    pub fn carry(&self, sight: &Sight) -> Carry {
        Carry {
            follow: *self,
            to: sight.pose,
            presence: sight.presence,
        }
    }
}

/// Сдвиг привязанного в один момент.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carry {
    follow: Follow,
    to: Pose,
    presence: f32,
}

/// В какую сторону считаем: от ручек к экрану или обратно.
#[derive(Clone, Copy)]
enum Way {
    ToScreen,
    ToKnobs,
}

impl Carry {
    /// Где предмет сейчас.
    pub const fn target(&self) -> Pose {
        self.to
    }

    pub const fn presence(&self) -> f32 {
        self.presence
    }

    fn growth(&self) -> f32 {
        self.to.scale / self.follow.home.scale
    }

    fn turn(&self) -> f32 {
        self.to.rotation - self.follow.home.rotation
    }

    /// Во сколько раз растёт и на сколько поворачивается само привязанное.
    fn own_change(&self, way: Way) -> (f32, f32) {
        let growth = if self.follow.size { self.growth() } else { 1.0 };
        let turn = if self.follow.rotation {
            self.turn()
        } else {
            0.0
        };
        match way {
            Way::ToScreen => (growth, turn),
            Way::ToKnobs => (1.0 / growth, -turn),
        }
    }

    /// Расстояние до предмета растёт вместе с ним всегда: иначе подпись над машиной оказалась бы
    /// на ней. Вокруг предмета привязанное ходит, только если перенимает поворот.
    fn moved(&self, place: MaskVector, way: Way) -> MaskVector {
        if !self.follow.position {
            return place;
        }
        let (_, turn) = self.own_change(way);
        let (from, to, growth) = match way {
            Way::ToScreen => (self.follow.home.place, self.to.place, self.growth()),
            Way::ToKnobs => (self.to.place, self.follow.home.place, 1.0 / self.growth()),
        };
        to.plus(place.minus(from).turned(turn).times(growth))
    }

    fn change_style(&self, style: &ClipStyle, way: Way) -> ClipStyle {
        let (growth, turn) = self.own_change(way);
        let place = self.moved(MaskVector::new(style.pos_x, style.pos_y), way);
        let mut changed = style.clone();
        changed.pos_x = place.x;
        changed.pos_y = place.y;
        changed.scale *= growth;
        changed.scale_y *= growth;
        changed.rotation += turn;
        changed
    }

    /// Вид клипа на экране.
    pub fn show_style(&self, own: &ClipStyle) -> ClipStyle {
        let mut shown = self.change_style(own, Way::ToScreen);
        shown.opacity *= self.presence;
        shown
    }

    /// Какими должны быть ручки, чтобы место, размер и поворот на экране стали как у `shown`.
    /// Прозрачность остаётся той, что дана: видимость предмета ручкой не управляется.
    pub fn knobs_for_style(&self, shown: &ClipStyle) -> ClipStyle {
        self.change_style(shown, Way::ToKnobs)
    }

    fn change_values(&self, values: &MaskValues, way: Way) -> MaskValues {
        let place = MaskVector::new(
            values.get(MaskParameter::PositionX),
            values.get(MaskParameter::PositionY),
        );
        let (growth, turn) = self.own_change(way);
        values.moved(self.moved(place, way), turn, (growth, growth, growth))
    }

    /// Вид маски на экране.
    pub fn show_mask(&self, mut own: MaskLook) -> MaskLook {
        own.values = self.change_values(&own.values, Way::ToScreen);
        let opacity = own.values.get(MaskParameter::Opacity) * self.presence;
        own.values = own.values.with(MaskParameter::Opacity, opacity);
        own
    }

    /// Ручки маски, при которых на экране она выглядит как `shown`.
    pub fn knobs_for_mask(&self, shown: &MaskValues) -> MaskValues {
        self.change_values(shown, Way::ToKnobs)
    }
}
