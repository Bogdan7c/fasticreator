//! Привязка: что титр, клип или маска перенимает у предмета.
use super::{Corners, Outline, Pose, Sight, surface};
use crate::model::{
    clip_style::ClipStyle,
    ids::ObjectId,
    inherit::inherits,
    mask::{MaskLook, MaskParameter, MaskValues, MaskVector},
    time::Time,
};
use projection::Projection;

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

essence::essence! {
    enum WhenHidden { Fade, Wait, Continue }
}

/// Привязка к предмету. Собственные место, размер и поворот привязанного остаются его ручками, а
/// движение предмета прибавляется к ним.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Follow {
    pub object: ObjectId,
    /// Где предмет был в момент привязки. Тогда привязанное стояло ровно по своим ручкам.
    /// Отсчёт тот же, что у привязанного: кадр проекта или, у приклеенной к клипу маски, клип.
    pub home: Pose,
    /// Где тогда стояли углы его рамки.
    pub home_corners: Corners,
    pub position: bool,
    pub size: bool,
    pub rotation: bool,
    /// Лежит на поверхности предмета: место, размер, поворот и наклон берутся у неё вместе, а
    /// три ручки выше ни на что не влияют. Маски этого пока не умеют.
    pub surface: bool,
    /// Рука или прохожий перед поверхностью закрывают и то, что на ней лежит.
    pub goes_behind: bool,
    /// Привязанное выглядит снятым вместе с поверхностью: тот же смаз, та же мягкость, тот же свет.
    pub matches_footage: bool,
    /// Сглаживание пути в процентах.
    pub smoothing: f32,
    pub when_hidden: WhenHidden,
}

essence::essence! {
    struct Follow {
        object, home, home_corners, position, size, rotation, surface, goes_behind, matches_footage,
        smoothing, when_hidden,
    }
}

inherits!(Follow { object, home, home_corners, position, size, rotation, surface, goes_behind, matches_footage, smoothing, when_hidden; });

/// Поверхность под привязанным в один момент.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchedSight {
    /// Кадр файла.
    pub moment: Time,
    /// Углы на экране.
    pub corners: Corners,
    pub goes_behind: bool,
    pub matches_footage: bool,
}

/// Дрожь в доли пикселя убирает уже такое сглаживание, а резких движений оно ещё не смазывает.
pub const USUAL_SMOOTHING: f32 = 10.0;

impl Follow {
    /// Подпись или картинка рядом с предметом: едет за ним, но сама не вертится и не растёт.
    pub const fn beside(object: ObjectId, home: Pose, home_corners: Corners) -> Self {
        Self {
            object,
            home,
            home_corners,
            position: true,
            size: false,
            rotation: false,
            surface: false,
            goes_behind: false,
            matches_footage: false,
            smoothing: USUAL_SMOOTHING,
            when_hidden: WhenHidden::Fade,
        }
    }

    /// Маска поверх предмета: повторяет его целиком.
    pub const fn covering(object: ObjectId, home: Pose, home_corners: Corners) -> Self {
        Self {
            size: true,
            rotation: true,
            ..Self::beside(object, home, home_corners)
        }
    }

    /// Нужно ли разглядывать поверхность кадр за кадром.
    pub const fn watches_surface(&self) -> bool {
        self.surface && (self.goes_behind || self.matches_footage)
    }

    pub fn carry(&self, sight: &Sight) -> Carry {
        let laid = self
            .surface
            .then(|| sight.surface.laid_from(self.home_corners));
        Carry {
            follow: *self,
            to: sight.pose,
            corners: sight.surface.shown,
            laid: laid.flatten(),
            flat: self
                .surface
                .then(|| sight.surface.flat_from(self.home_corners))
                .flatten(),
            presence: sight.presence,
            shown_surface: sight.surface.corners(),
            moment: sight.moment,
        }
    }
}

/// Сдвиг привязанного в один момент.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carry {
    follow: Follow,
    to: Pose,
    corners: Corners,
    /// Как плоская картинка ложится на поверхность. `None` — едет без наклона.
    laid: Option<Projection>,
    /// Плоское место этой поверхности: прямоугольник, который она накрывает ровно по углам.
    flat: Option<Corners>,
    presence: f32,
    /// Углы поверхности на экране и кадр файла, на котором она так стоит.
    shown_surface: Option<Corners>,
    moment: Time,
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

    /// Где сейчас углы его рамки.
    pub const fn target_corners(&self) -> Corners {
        self.corners
    }

    /// Перевод кадра, который кладёт привязанное на поверхность. Ручки описывают плоскую картинку
    /// до него.
    pub fn laid(&self) -> Projection {
        self.laid.unwrap_or(Projection::STILL)
    }

    /// Кадр файла и углы поверхности на экране, если привязанному нужно знать, что на ней видно.
    pub fn watched(&self) -> Option<WatchedSight> {
        let is_watched = self.follow.watches_surface() && self.laid.is_some();
        Some(WatchedSight {
            moment: self.moment,
            corners: self.shown_surface.filter(|_| is_watched)?,
            goes_behind: self.follow.goes_behind,
            matches_footage: self.follow.matches_footage,
        })
    }

    /// Плоское место поверхности в отсчёте ручек. `None` — привязанное на ней не лежит.
    pub fn flat_place(&self) -> Option<Outline> {
        self.flat?.straightened()
    }

    /// Куда предмет увёл место, стоявшее в кадре в `place`.
    pub fn show_place(&self, place: MaskVector) -> MaskVector {
        self.moved(place, Way::ToScreen)
    }

    /// И обратно: где место стояло бы без предмета, если на экране оно в `place`.
    pub fn place_for_shown(&self, place: MaskVector) -> MaskVector {
        self.moved(place, Way::ToKnobs)
    }

    /// Насколько видно привязанное: предмет мог скрыться.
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
        if self.laid.is_some() {
            return style.clone();
        }
        let (growth, turn) = self.own_change(way);
        let place = self.moved(style.pivot_place(), way);
        let mut changed = style.clone();
        // Точка вращения едет за предметом, а растёт и вертится клип вокруг неё.
        changed.put_pivot(place);
        changed.scale *= growth;
        changed.scale_y *= growth;
        changed.rotation += turn;
        changed
    }

    /// Вид без привязки, ближе всего к нынешнему: наклон ручками не повторить, а место, размер и
    /// поворот середины сохраняются.
    pub fn released_style(&self, own: &ClipStyle) -> ClipStyle {
        let mut released = self.change_style(own, Way::ToScreen);
        let near = self
            .laid
            .and_then(|laid| surface::flattened(&laid, own.middle()));
        if let Some(near) = near {
            released.scale *= near.scale;
            released.scale_y *= near.scale;
            released.rotation += near.rotation;
            released.put_middle(near.place);
        }
        released
    }

    /// Вид клипа на экране. Наклон, если он есть, добавляет [`Self::laid`].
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
        own.presence *= self.presence;
        own
    }

    /// Ручки маски, при которых на экране она выглядит как `shown`.
    pub fn knobs_for_mask(&self, shown: &MaskValues) -> MaskValues {
        self.change_values(shown, Way::ToKnobs)
    }
}
