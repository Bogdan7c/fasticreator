//! «Принадлежит»: один клип едет, растёт и поворачивается вместе с другим.
//!
//! Ручки принадлежащего клипа при этом не меняются: они по-прежнему говорят, где он стоял бы, пока
//! родитель не сдвинулся с места, на котором его привязали.
use crate::model::weight::weighs;
use crate::model::{clip_style::ClipStyle, ids::ClipId, mask::MaskVector, motion::PosedLook};

/// Меньше такой доли родителя обратно уже не пересчитать: делить пришлось бы почти на ноль.
const LEAST_RATIO: f32 = 1e-4;

/// Как клип стоит в кадре.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stance {
    /// Середина самого клипа. Не точка вращения: её двигают, не трогая картинки.
    pub middle: MaskVector,
    /// Размер осей в долях.
    pub scale: [f32; 2],
    /// Градусы по часовой стрелке.
    pub rotation: f32,
}

essence::essence! {
    struct Stance { middle, scale, rotation }
}

impl Stance {
    pub fn of_style(style: &ClipStyle) -> Self {
        Self {
            middle: style.middle(),
            scale: [style.scale_x(), style.scale_y()].map(|percent| percent / 100.0),
            rotation: style.rotation,
        }
    }

    pub fn of_look(look: &PosedLook) -> Self {
        Self {
            middle: look.middle,
            scale: look.scale,
            rotation: look.style.rotation,
        }
    }

    /// Какая точка самого клипа стоит в кадре в `place`.
    pub fn untouched(&self, place: MaskVector) -> MaskVector {
        let own = place.minus(self.middle).turned(-self.rotation);
        MaskVector::new(own.x / self.scale[0], own.y / self.scale[1])
    }

    pub fn is_sound(&self) -> bool {
        let numbers = [
            self.middle.x,
            self.middle.y,
            self.scale[0],
            self.scale[1],
            self.rotation,
        ];
        numbers.iter().all(|number| number.is_finite())
            && self.scale.iter().all(|scale| *scale > 0.0)
    }
}

/// Кому клип принадлежит.
#[derive(Debug, Clone, PartialEq)]
pub struct Belonging {
    /// Родитель; разрезанный — всеми своими кусками. Пустым список не бывает.
    pub pieces: Vec<ClipId>,
    /// Как родитель стоял, когда клип к нему привязали.
    pub home: Stance,
}

essence::essence! {
    struct Belonging { pieces, home }
}

/// Куда родитель увёл принадлежащее ему к этому моменту.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hitch {
    home: Stance,
    now: Stance,
    /// Видимость, которую родитель передаёт. Передаёт её только группа.
    presence: f32,
}

impl Hitch {
    pub const fn new(home: Stance, now: Stance, presence: f32) -> Self {
        Self {
            home,
            now,
            presence,
        }
    }

    fn ratio(&self) -> [f32; 2] {
        [0, 1].map(|axis| (self.now.scale[axis] / self.home.scale[axis]).max(0.0))
    }

    /// Во сколько раз растёт сам клип. Сплющенный родитель детей не сплющивает: буквы на вытянутой
    /// плашке остаются буквами.
    fn growth(&self) -> f32 {
        let [across, down] = self.ratio();
        (across * down).sqrt()
    }

    fn turn(&self) -> f32 {
        self.now.rotation - self.home.rotation
    }

    /// Куда уехала точка кадра.
    pub fn show_place(&self, place: MaskVector) -> MaskVector {
        let [across, down] = self.ratio();
        let own = place.minus(self.home.middle).turned(-self.home.rotation);
        let grown = MaskVector::new(own.x * across, own.y * down);
        self.now.middle.plus(grown.turned(self.now.rotation))
    }

    /// И обратно.
    pub fn place_for_shown(&self, place: MaskVector) -> MaskVector {
        let [across, down] = self.ratio().map(|ratio| ratio.max(LEAST_RATIO));
        let own = place.minus(self.now.middle).turned(-self.now.rotation);
        let shrunk = MaskVector::new(own.x / across, own.y / down);
        self.home.middle.plus(shrunk.turned(self.home.rotation))
    }

    /// Вид клипа на экране.
    pub fn show_style(&self, own: &ClipStyle) -> ClipStyle {
        let mut shown = own.clone();
        shown.put_pivot(self.show_place(own.pivot_place()));
        let growth = self.growth();
        shown.scale *= growth;
        shown.scale_y *= growth;
        shown.rotation += self.turn();
        shown.opacity *= self.presence;
        shown
    }

    /// И обратно: какие ручки поставят клип на экране так, как в `shown`.
    pub fn knobs_for_style(&self, shown: &ClipStyle) -> ClipStyle {
        let mut own = shown.clone();
        own.put_pivot(self.place_for_shown(shown.pivot_place()));
        let growth = self.growth().max(LEAST_RATIO);
        own.scale /= growth;
        own.scale_y /= growth;
        own.rotation -= self.turn();
        // Погасший родитель спрятал и ребёнка: какой была его своя видимость, на экране не узнать.
        if self.presence > 0.0 {
            own.opacity /= self.presence;
        }
        own
    }

    /// То же вместе с появлением и уходом: у родителя, который растёт из точки, размер бывает и нулём.
    pub fn show_look(&self, own: PosedLook) -> PosedLook {
        let growth = self.growth();
        PosedLook {
            middle: self.show_place(own.middle),
            scale: own.scale.map(|axis| axis * growth),
            opacity: own.opacity * self.presence,
            style: self.show_style(&own.style),
        }
    }
}

weighs!(Belonging {
    heap: [],
    lists: [pieces],
    plain: [home],
    shared: [],
});

#[cfg(test)]
mod tests {
    use super::*;

    fn stance(middle: (f32, f32), scale: f32, rotation: f32) -> Stance {
        Stance {
            middle: MaskVector::new(middle.0, middle.1),
            scale: [scale; 2],
            rotation,
        }
    }

    fn near(one: MaskVector, other: (f32, f32)) {
        let other = MaskVector::new(other.0, other.1);
        assert!(one.minus(other).length() < 0.01, "{one:?} вместо {other:?}");
    }

    /// Родитель повернулся на четверть и вырос вдвое: точка справа от него оказалась снизу и вдвое
    /// дальше.
    #[test]
    fn a_child_goes_around_its_parent() {
        let hitch = Hitch::new(
            stance((100.0, 0.0), 1.0, 0.0),
            stance((0.0, 50.0), 2.0, 90.0),
            0.5,
        );
        near(hitch.show_place(MaskVector::new(130.0, 0.0)), (0.0, 110.0));
        let mut own = ClipStyle {
            rotation: 10.0,
            ..ClipStyle::default()
        };
        own.put_middle(MaskVector::new(130.0, 0.0));
        let shown = hitch.show_style(&own);
        near(shown.middle(), (0.0, 110.0));
        assert_eq!((shown.scale_x(), shown.rotation), (200.0, 100.0));
        assert_eq!(shown.opacity, 50.0);
        let back = hitch.knobs_for_style(&shown);
        near(back.middle(), (130.0, 0.0));
        assert!((back.scale_x() - 100.0).abs() < 0.01 && (back.rotation - 10.0).abs() < 0.01);
        assert_eq!(back.opacity, 100.0);
    }

    /// Точка вращения ребёнка стоит не в середине, а места всё равно сходятся.
    #[test]
    fn a_child_with_its_own_pivot_comes_back_too() {
        let hitch = Hitch::new(
            stance((-40.0, 10.0), 1.5, 20.0),
            stance((200.0, -30.0), 0.5, -35.0),
            1.0,
        );
        let own = ClipStyle {
            pivot: MaskVector::new(60.0, -25.0),
            pos_x: 12.0,
            pos_y: 7.0,
            ..ClipStyle::default()
        };
        let back = hitch.knobs_for_style(&hitch.show_style(&own));
        near(
            back.pivot_place(),
            (own.pivot_place().x, own.pivot_place().y),
        );
        near(back.middle(), (own.middle().x, own.middle().y));
    }

    /// Плашку вытянули вдвое по ширине: текст отъехал дальше, но не расплющился.
    #[test]
    fn a_stretched_parent_does_not_squash_its_children() {
        let wide = Stance {
            scale: [4.0, 1.0],
            ..stance((0.0, 0.0), 1.0, 0.0)
        };
        let hitch = Hitch::new(stance((0.0, 0.0), 1.0, 0.0), wide, 1.0);
        near(hitch.show_place(MaskVector::new(10.0, 10.0)), (40.0, 10.0));
        let shown = hitch.show_style(&ClipStyle::default());
        assert_eq!(shown.scale_x(), shown.scale_y());
    }
}
