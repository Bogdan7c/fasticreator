//! Движения клипа без ключей: появление, уход и то, что идёт всё время.
use super::{
    Around, Wire,
    amounts::{Degrees, DegreesPerSecond, Hertz, Percent, PercentPerSecond, Pixels},
    effects::Effect,
    field,
    ids::{MotionRef, TrackRef},
    is_default,
    keys::{Easing, no_shift},
    mirror,
    time::{Length, Shift, is_zero, zero},
};
use crate::fault::Fault;
use document::model::{
    ear::{Ear as ModelEar, EarParameter, EarSource},
    keyframe::TimeShift,
    motion::{Cycle as ModelCycle, DrawStyle as ModelDraw, Subject},
    project::MotionEdit as ModelEdit,
    time::Time,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mirror! {
    /// Край клипа, у которого стоит движение.
    enum Edge = document::model::motion::Edge {
        /// Появление.
        In,
        /// Уход.
        Out,
    }
}

mirror! {
    /// На какие части делится то, что движется.
    enum MotionUnit = document::model::motion::TextUnit {
        Letter,
        Word,
        Line,
        Whole,
        /// Деталь графики.
        Part,
        /// Копия клипа.
        Copy,
    }
}

mirror! {
    /// В каком порядке движутся части.
    enum MoveOrder = document::model::motion::MoveOrder {
        Forward,
        Backward,
        FromCenter,
        ToCenter,
        Random,
        LeftToRight,
        TopToBottom,
    }
}

mirror! {
    /// Отклонение от обычного места. Доли считаются от своей меры: у титра это кегль, у картинки — ширина и высота
    /// кадра проекта.
    struct Pose = document::model::motion::Pose {
        /// Сдвиг вправо.
        x: Percent,
        /// Сдвиг вниз.
        y: Percent,
        scale: Percent,
        /// По часовой стрелке.
        rotation: Degrees,
        /// Ширина мягкого края.
        blur: Percent,
        opacity: Percent,
        /// Какая часть линии фигуры нарисована.
        drawn: Percent,
    }
}

mirror! {
    enum Leaves = document::model::motion::Leaves {
        /// Проступает заливка.
        Fill,
        /// Одни линии: заливки нет до конца клипа.
        Lines,
    }
}

mirror! {
    /// Как движение обходится с линиями и заливкой, если рисует их.
    struct DrawStyle = document::model::motion::DrawStyle {
        /// Что остаётся, когда линии нарисованы.
        leaves: Leaves,
        /// На какой доле прорисовки начинает проступать заливка.
        fill_from: Percent,
        /// Толщина линии у детали, у которой своей обводки нет.
        pen: Pixels,
    }
}

fn usual_draw() -> DrawStyle {
    DrawStyle::write(&ModelDraw::USUAL)
}

fn is_usual_draw(draw: &DrawStyle) -> bool {
    *draw == usual_draw()
}

mirror! {
    /// Появление или уход.
    struct Movement = document::model::motion::Movement {
        /// Откуда клип приходит или куда уходит.
        pose: Pose,
        unit: MotionUnit,
        order: MoveOrder,
        /// Время на всё движение, сколько бы частей ни было.
        duration: Length,
        /// 0 — части движутся строго по одной, 100 — все вместе.
        overlap: Percent,
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        easing: Easing,
        #[serde(default = "usual_draw", skip_serializing_if = "is_usual_draw")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        draw: DrawStyle,
    }
}

mirror! {
    enum CycleKind = document::model::motion::CycleKind {
        Pulse,
        Wave,
        Swing,
        Shake,
        Blink,
    }
}

mirror! {
    /// Что делать с краем кадра, который показался из-под сдвинутой картинки.
    #[derive(Copy, Default)]
    enum Edges = document::model::motion::Edges {
        /// Картинка чуть увеличена: пустоты за её краем не видно.
        Covered,
        #[default]
        Bare,
    }
}

mirror! {
    /// На что откликаться.
    enum Hears = document::model::ear::Hears {
        /// На удары: ровный гул клип не двигает.
        Beats,
        /// На громкость.
        Loudness,
    }
}

/// Как движение слушает звук.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ear {
    /// Чей звук слушать. Не названо — всё, что звучит в том же монтаже.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<TrackRef>,
    pub low: Hertz,
    pub high: Hertz,
    pub hears: Hears,
    /// Громкость, ниже которой клип стоит.
    pub quiet: Percent,
    /// За сколько отклик затихает.
    pub fade: Length,
    /// Насколько движение отстаёт от звука. Отрицательное — опережает.
    #[serde(default = "no_shift", skip_serializing_if = "is_no_shift")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub delay: Shift,
    /// На сколько каждая следующая буква, слово или строка отвечает позже предыдущей.
    #[serde(default = "zero::<Length>", skip_serializing_if = "is_zero")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub spread: Length,
}

fn is_no_shift(shift: &Shift) -> bool {
    *shift == no_shift()
}

impl Wire for Ear {
    type Model = ModelEar;

    /// Числа проходят через пределы ручек, как и в окне.
    fn read(self, around: &Around<'_>) -> Result<ModelEar, Fault> {
        let track = field!(around, self.track, "track");
        let from = track.map_or(EarSource::Everything, EarSource::Track);
        let low = field!(around, self.low, "low");
        let high = field!(around, self.high, "high");
        let mut ear = ModelEar::new(from, (low, high));
        ear.hears = self.hears.read(around)?;
        EarParameter::Low.write(&mut ear, low);
        EarParameter::High.write(&mut ear, high);
        EarParameter::Quiet.write(&mut ear, field!(around, self.quiet, "quiet"));
        let (fade, spread): (Time, Time) = (
            field!(around, self.fade, "fade"),
            field!(around, self.spread, "spread"),
        );
        let delay: TimeShift = field!(around, self.delay, "delay");
        // Ручка хранит секунды одинарной точностью: время, которое ей подходит, остаётся точным.
        if !pressed(&mut ear, EarParameter::Fade, fade.as_secs_f64()) {
            ear.fade = fade;
        }
        if !pressed(&mut ear, EarParameter::Spread, spread.as_secs_f64()) {
            ear.spread = spread;
        }
        if !pressed(&mut ear, EarParameter::Delay, delay.as_secs_f64()) {
            ear.delay = delay;
        }
        Ok(ear)
    }

    fn write(model: &ModelEar) -> Self {
        Self {
            track: match &model.from {
                EarSource::Track(track) => Some(TrackRef::write(track)),
                EarSource::Everything => None,
            },
            low: Hertz(model.low),
            high: Hertz(model.high),
            hears: Hears::write(&model.hears),
            quiet: Percent(model.quiet),
            fade: Wire::write(&model.fade),
            delay: Shift::write(&model.delay),
            spread: Wire::write(&model.spread),
        }
    }
}

/// Ставит ручке время за её пределами — оно прижимается к краю. `false` — время ей подходит, и ставить его надо точно.
fn pressed(ear: &mut ModelEar, parameter: EarParameter, seconds: f64) -> bool {
    let is_far = !parameter.described().limits().contains(seconds as f32);
    if is_far {
        parameter.write(ear, seconds as f32);
    }
    is_far
}

/// То, что повторяется, пока клип на экране.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cycle {
    pub kind: CycleKind,
    pub unit: MotionUnit,
    /// Сто — заметно, но читаемо.
    pub strength: Percent,
    /// Время одного повтора.
    pub period: Length,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub edges: Edges,
    /// Чем движение слушает звук. Не названо — повторяется само.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ear: Option<Ear>,
    /// Кто из копий клипа начинает. Не названо — как обычно у такого движения.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<MoveOrder>,
    /// За сколько волна доходит до последней копии. Не названо — как обычно у такого движения.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossing: Option<Length>,
}

impl Wire for Cycle {
    type Model = ModelCycle;

    fn read(self, around: &Around<'_>) -> Result<ModelCycle, Fault> {
        let kind = self.kind.read(around)?;
        let usual = ModelCycle::new(kind, Subject::Picture);
        Ok(ModelCycle {
            kind,
            unit: self.unit.read(around)?,
            strength: field!(around, self.strength, "strength"),
            period: field!(around, self.period, "period"),
            edges: self.edges.read(around)?,
            ear: field!(around, self.ear, "ear"),
            order: self.order.read(around)?.unwrap_or(usual.order),
            crossing: field!(around, self.crossing, "crossing").unwrap_or(usual.crossing),
        })
    }

    fn write(model: &ModelCycle) -> Self {
        Self {
            kind: CycleKind::write(&model.kind),
            unit: MotionUnit::write(&model.unit),
            strength: Percent(model.strength),
            period: Wire::write(&model.period),
            edges: Edges::write(&model.edges),
            ear: Wire::write(&model.ear),
            order: Some(MoveOrder::write(&model.order)),
            crossing: Some(Wire::write(&model.crossing)),
        }
    }
}

mirror! {
    /// Медленный ход в одну сторону. Задан скоростью, поэтому длина клипа и разрез его не меняют.
    struct Travel = document::model::motion::Travel {
        /// Вправо.
        x: PercentPerSecond,
        /// Вниз.
        y: PercentPerSecond,
        /// Размер.
        zoom: PercentPerSecond,
        /// По часовой стрелке.
        turn: DegreesPerSecond,
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        edges: Edges,
    }
}

mirror! {
    /// Движение клипа.
    enum MotionKind = document::model::motion::MotionKind {
        /// Клип приходит из позы или уходит в неё.
        Move { edge: Edge, movement: Movement },
        /// Переход из каталога на свободном краю: растворение, шторка и любой другой.
        Join { edge: Edge, duration: Length, effect: Effect },
        /// Повторяется, пока клип на экране.
        Cycle(cycle: Cycle),
        /// Медленный ход в одну сторону.
        Travel(travel: Travel),
    }
}

mirror! {
    /// Правка движений клипа.
    enum MotionEdit = ModelEdit {
        Add(motion: MotionKind),
        /// Другие ручки или другой вид на том же месте списка.
        Change { motion: MotionRef, kind: MotionKind },
        Switch { motion: MotionRef, is_on: bool },
        Remove(motion: MotionRef),
        /// Самое долгое движение у края занимает столько времени. Пустой край получает растворение, а растворение
        /// нулевой длины исчезает.
        Stretch { edge: Edge, length: Length },
        /// Новый список вместо прежнего.
        Replace(motions: Vec<MotionKind>),
    }
}
