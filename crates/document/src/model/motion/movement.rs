//! Появление и уход: из какой позы, как быстро и по каким частям.
//!
//! Общая длительность не зависит от длины текста: сколько бы букв ни было, титр появится за
//! одно и то же время.
use super::{DrawStyle, Pose, Subject, scramble, seconds_of};
use crate::model::{
    inherit::inherits,
    keyframe::{Curve, CurveHandle, Easing, EasingPreset},
    time::Time,
};

/// Что движется как одно целое. У картинки частей нет, она всегда движется целиком.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextUnit {
    Letter,
    Word,
    Line,
    Whole,
    /// Деталь графики. У титра таких частей нет.
    Part,
    /// Копия клипа. Клип без копий движется целиком.
    Copy,
}

essence::essence! {
    enum TextUnit { Letter, Word, Line, Whole, Part, Copy }
}

impl TextUnit {
    /// Части титра.
    pub const ALL: [Self; 4] = [Self::Letter, Self::Word, Self::Line, Self::Whole];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Letter => "Letters",
            Self::Word => "Words",
            Self::Line => "Lines",
            Self::Whole => "Whole text",
            Self::Part => "Parts",
            Self::Copy => "Copies",
        }
    }
}

/// Кто начинает двигаться первым.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveOrder {
    Forward,
    Backward,
    FromCenter,
    ToCenter,
    Random,
    /// Эти два — только для копий: у букв место в строке и так идёт слева направо.
    LeftToRight,
    TopToBottom,
}

essence::essence! {
    enum MoveOrder { Forward, Backward, FromCenter, ToCenter, Random, LeftToRight, TopToBottom }
}

impl MoveOrder {
    /// Порядки букв, слов, строк и деталей.
    pub const OF_PARTS: [Self; 5] = [
        Self::Forward,
        Self::Backward,
        Self::FromCenter,
        Self::ToCenter,
        Self::Random,
    ];

    pub const OF_COPIES: [Self; 7] = [
        Self::FromCenter,
        Self::ToCenter,
        Self::Forward,
        Self::Backward,
        Self::LeftToRight,
        Self::TopToBottom,
        Self::Random,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Forward => "First to last",
            Self::Backward => "Last to first",
            Self::FromCenter => "From center",
            Self::ToCenter => "To center",
            Self::Random => "Random",
            Self::LeftToRight => "Left to right",
            Self::TopToBottom => "Top to bottom",
        }
    }

    /// Очередь каждой из `count` частей: ноль — первая.
    fn ranks(self, count: usize) -> Vec<f64> {
        let last = count.saturating_sub(1) as f64;
        let forward = (0..count).map(|index| index as f64);
        match self {
            Self::Forward | Self::LeftToRight | Self::TopToBottom => forward.collect(),
            Self::Backward => forward.map(|index| last - index).collect(),
            Self::FromCenter => forward.map(|index| (index - last / 2.0).abs()).collect(),
            Self::ToCenter => forward
                .map(|index| last / 2.0 - (index - last / 2.0).abs())
                .collect(),
            Self::Random => {
                let mut order: Vec<usize> = (0..count).collect();
                // Порядок случайный на вид, но всегда один: кадр обязан повторяться.
                order.sort_by_key(|index| scramble(*index as u64));
                let mut ranks = vec![0.0; count];
                for (rank, index) in order.into_iter().enumerate() {
                    ranks[index] = rank as f64;
                }
                ranks
            }
        }
    }
}

/// Появление или уход.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Movement {
    /// Откуда клип приходит или куда уходит.
    pub pose: Pose,
    pub unit: TextUnit,
    pub order: MoveOrder,
    /// Время на всё движение, сколько бы частей ни было.
    pub duration: Time,
    /// 0 — части движутся строго по одной, 100 — все вместе.
    pub overlap: f32,
    pub easing: Easing,
    /// Как рисуются линии, если движение их рисует.
    pub draw: DrawStyle,
}

essence::essence! {
    struct Movement { pose, unit, order, duration, overlap, easing, draw }
}

inherits!(Movement { pose, unit, order, duration, overlap, easing, draw; });

/// Приходит клип на своё место или уходит с него.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heading {
    ToRest,
    Away,
}

impl Movement {
    /// Позы частей в момент `progress` (0..1) всего движения.
    pub(super) fn poses(&self, count: usize, progress: f64, heading: Heading) -> Vec<Pose> {
        let ranks = self.order.ranks(count);
        let longest = ranks.iter().copied().fold(0.0, f64::max);
        let gap = 1.0 - f64::from(self.overlap).clamp(0.0, 100.0) / 100.0;
        // Доля общего времени на одну часть; последняя заканчивает ровно в конце.
        let own = 1.0 / (1.0 + longest * gap);
        ranks
            .into_iter()
            .map(|rank| self.pose_at((progress - rank * gap * own) / own, heading))
            .collect()
    }

    /// Движется ли каждая копия клипа отдельно. Линии рисуют все копии сразу: картинка у них одна.
    pub fn goes_by_copies(&self) -> bool {
        self.unit == TextUnit::Copy && !self.draws()
    }

    /// Позы от первой копии в очереди до последней: `steps` штук через равные доли.
    pub(super) fn copy_poses(
        &self,
        copies: u32,
        progress: f64,
        heading: Heading,
        steps: usize,
    ) -> Vec<Pose> {
        // У копий перекрытие — прямая доля общего времени на одну: при ста тысячах копий «строго по одной»,
        // как у букв, не увидеть.
        let alone = 1.0 / f64::from(copies.max(1));
        let own = alone + (1.0 - alone) * f64::from(self.overlap).clamp(0.0, 100.0) / 100.0;
        let last = steps.saturating_sub(1).max(1) as f64;
        (0..steps)
            .map(|step| {
                let begins = step as f64 / last * (1.0 - own);
                self.pose_at((progress - begins) / own, heading)
            })
            .collect()
    }

    /// Поза одной части, которая прошла долю `share` своего пути.
    fn pose_at(&self, share: f64, heading: Heading) -> Pose {
        let share = share.clamp(0.0, 1.0);
        // Кривая считается приближённо, а края обязаны быть точными: спрятанная буква не должна просвечивать.
        let moved = if share <= 0.0 || share >= 1.0 {
            share
        } else {
            self.easing.progress(share)
        };
        self.pose.towards_rest(match heading {
            Heading::ToRest => moved,
            Heading::Away => 1.0 - moved,
        })
    }

    /// Меняется ли одна только видимость. У слоя эффектов двигать нечего: у него есть лишь сила.
    pub fn only_fades(&self) -> bool {
        let shown = Pose {
            opacity: Pose::REST.opacity,
            ..self.pose
        };
        shown == Pose::REST
    }

    /// Отскок в процентах: насколько движение перелетает своё место. `None` — плавность своя,
    /// нарисованная руками.
    pub fn bounce(&self) -> Option<f32> {
        if self.easing == EasingPreset::SmoothFinish.easing() {
            return Some(0.0);
        }
        let Easing::Curve(curve) = self.easing else {
            return None;
        };
        let bounce = (curve.start.value() - 1.0) * 100.0 / HARDEST_BOUNCE;
        // Имя кривой узнаётся по ней самой: отдельно отскок не хранится.
        let is_ours = (0.0..=100.0).contains(&bounce) && bounced(bounce) == self.easing;
        is_ours.then_some(bounce)
    }

    pub fn set_bounce(&mut self, percent: f32) {
        self.easing = bounced(percent.clamp(0.0, 100.0));
    }
}

/// На столько кривая заходит за своё место при полном отскоке.
const HARDEST_BOUNCE: f32 = 1.25;

/// Ход, который разгоняется сразу, перелетает место и возвращается. Без отскока — плавное
/// окончание.
fn bounced(percent: f32) -> Easing {
    let smooth = EasingPreset::SmoothFinish.easing();
    if percent <= 0.0 {
        return smooth;
    }
    let ends = (
        CurveHandle::new(0.3, 1.0 + HARDEST_BOUNCE * percent / 100.0),
        CurveHandle::new(0.6, 1.0),
    );
    match ends {
        (Some(start), Some(finish)) => Easing::Curve(Curve { start, finish }),
        _ => smooth,
    }
}

/// Готовое движение: набор тех же ручек с именем.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MovePreset {
    Fade,
    Typewriter,
    Rise,
    Drop,
    Slide,
    Zoom,
    Pop,
    Blur,
    Spin,
    /// Линия фигуры рисуется сама.
    Draw,
}

impl MovePreset {
    pub const ALL: [Self; 10] = [
        Self::Draw,
        Self::Fade,
        Self::Slide,
        Self::Pop,
        Self::Rise,
        Self::Drop,
        Self::Zoom,
        Self::Blur,
        Self::Spin,
        Self::Typewriter,
    ];

    /// Что из этого подходит титру, картинке или слою.
    pub fn for_subject(subject: Subject) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(move |preset| match subject {
            Subject::Letters => *preset != Self::Draw,
            Subject::Picture | Subject::Cloud => !matches!(preset, Self::Typewriter | Self::Draw),
            Subject::Drawing | Subject::Graphic => *preset != Self::Typewriter,
            Subject::Group => !matches!(preset, Self::Typewriter | Self::Draw | Self::Blur),
            Subject::Layer => *preset == Self::Fade,
        })
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fade => "Fade",
            Self::Typewriter => "Typewriter",
            Self::Rise => "Rise",
            Self::Drop => "Drop",
            Self::Slide => "Slide",
            Self::Zoom => "Zoom",
            Self::Pop => "Pop",
            Self::Blur => "Blur",
            Self::Spin => "Spin",
            Self::Draw => "Draw",
        }
    }

    pub fn movement(self, subject: Subject) -> Movement {
        match subject {
            Subject::Letters => self.of_letters(),
            // Детали рисуются одна за другой: так видно, из чего рисунок сложен.
            Subject::Graphic if self == Self::Draw => Movement {
                unit: TextUnit::Part,
                overlap: 70.0,
                duration: seconds_of(1.6),
                ..self.of_picture()
            },
            Subject::Picture
            | Subject::Drawing
            | Subject::Graphic
            | Subject::Cloud
            | Subject::Group
            | Subject::Layer => self.of_picture(),
        }
    }

    /// Картинка движется целиком, а расстояния у неё — доли кадра: `Slide` приходит из-за края.
    fn of_picture(self) -> Movement {
        let (pose, seconds, bounce) = match self {
            Self::Fade | Self::Typewriter => {
                return Movement {
                    easing: EasingPreset::Linear.easing(),
                    ..whole(Pose::HIDDEN, 0.5)
                };
            }
            Self::Draw => {
                let pose = Pose {
                    drawn: 0.0,
                    ..Pose::REST
                };
                return Movement {
                    // Рука разгоняется и тормозит: рывок в начале линии бросался бы в глаза.
                    easing: EasingPreset::SmoothBoth.easing(),
                    ..whole(pose, 0.8)
                };
            }
            Self::Rise => (
                Pose {
                    y: 8.0,
                    ..Pose::HIDDEN
                },
                0.6,
                0.0,
            ),
            Self::Drop => (
                Pose {
                    y: -100.0,
                    ..Pose::REST
                },
                0.7,
                25.0,
            ),
            Self::Slide => (
                Pose {
                    x: -100.0,
                    ..Pose::REST
                },
                0.6,
                0.0,
            ),
            Self::Zoom => (
                Pose {
                    scale: 70.0,
                    ..Pose::HIDDEN
                },
                0.6,
                0.0,
            ),
            Self::Pop => (
                Pose {
                    scale: 0.0,
                    ..Pose::HIDDEN
                },
                0.6,
                40.0,
            ),
            Self::Blur => (
                Pose {
                    blur: 6.0,
                    ..Pose::HIDDEN
                },
                0.6,
                0.0,
            ),
            Self::Spin => {
                let pose = Pose {
                    rotation: -90.0,
                    scale: 50.0,
                    ..Pose::HIDDEN
                };
                (pose, 0.7, 0.0)
            }
        };
        let mut movement = whole(pose, seconds);
        movement.set_bounce(bounce);
        movement
    }

    /// Титр по умолчанию движется по частям, а расстояния у него — доли кегля.
    fn of_letters(self) -> Movement {
        let hidden = Pose::HIDDEN;
        let from = |pose: Pose| Movement {
            unit: TextUnit::Letter,
            overlap: 80.0,
            ..whole(pose, 0.8)
        };
        match self {
            // Рисовать себя буквы не умеют: титру это движение и не предлагают.
            Self::Fade | Self::Draw => Movement {
                easing: EasingPreset::Linear.easing(),
                ..whole(hidden, 0.5)
            },
            Self::Typewriter => Movement {
                duration: seconds_of(1.5),
                overlap: 0.0,
                easing: Easing::Hold,
                ..from(hidden)
            },
            Self::Rise => from(Pose { y: 60.0, ..hidden }),
            Self::Drop => from(Pose { y: -60.0, ..hidden }),
            Self::Slide => Movement {
                unit: TextUnit::Word,
                overlap: 60.0,
                ..from(Pose {
                    x: -150.0,
                    ..hidden
                })
            },
            Self::Zoom => whole(
                Pose {
                    scale: 40.0,
                    ..hidden
                },
                0.6,
            ),
            Self::Pop => Movement {
                unit: TextUnit::Word,
                overlap: 50.0,
                easing: bounced(40.0),
                ..from(Pose {
                    scale: 0.0,
                    ..hidden
                })
            },
            Self::Blur => from(Pose {
                blur: 60.0,
                ..hidden
            }),
            Self::Spin => Movement {
                overlap: 70.0,
                ..from(Pose {
                    rotation: -90.0,
                    scale: 50.0,
                    ..hidden
                })
            },
        }
    }

    /// Чему равно это движение; `None` — его уже подправили руками. Длительность не в счёт.
    pub fn of(movement: &Movement, subject: Subject) -> Option<Self> {
        Self::for_subject(subject).find(|preset| {
            let ready = preset.movement(subject);
            Movement {
                duration: movement.duration,
                ..ready
            } == *movement
        })
    }

    /// Имя, под которым движение узнаёт человек. Подправленное похоже на то готовое, чья поза у
    /// него осталась.
    pub fn nearest(movement: &Movement, subject: Subject) -> Option<Self> {
        let exact = Self::of(movement, subject);
        exact.or_else(|| {
            let alike = Self::for_subject(subject).map(|one| (one, one.movement(subject)));
            let alike = alike.filter(|(_, ready)| ready.pose == movement.pose);
            // Поза у Fade и у печатной машинки одна: их различает то, как буквы идут друг за другом.
            let closest = alike.min_by_key(|(_, ready)| {
                [
                    ready.easing != movement.easing,
                    ready.unit != movement.unit,
                    ready.overlap != movement.overlap,
                ]
                .into_iter()
                .filter(|differs| *differs)
                .count()
            });
            closest.map(|(preset, _)| preset)
        })
    }
}

/// Движение целиком, с плавным окончанием.
fn whole(pose: Pose, seconds: f64) -> Movement {
    Movement {
        pose,
        unit: TextUnit::Whole,
        order: MoveOrder::Forward,
        duration: seconds_of(seconds),
        overlap: 80.0,
        easing: EasingPreset::SmoothFinish.easing(),
        draw: DrawStyle::USUAL,
    }
}
