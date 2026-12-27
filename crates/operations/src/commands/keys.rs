//! Ключи ручек, путь клипа и то, что ведёт ручку вместо ключей.
use super::operations;
use crate::wire::{
    amounts::FramePoint,
    ids::ClipRef,
    keys::{Bend, Easing, HandCare, KeyPlace, KnobRef, KnobTake, OtherWhisker, RepeatWay, Whisker},
    knobs::KnobValue,
    leads::Lead,
    time::{ClipMoment, Shift},
};

operations! {
    /// Правки движения ручек.
    KeyOperation {
        /// Ставит ключ ручки или меняет тот, что уже стоит в этот момент.
        "key.set" Set {
            clip: ClipRef,
            knob: KnobRef,
            at: ClipMoment,
            value: KnobValue,
        }
        refuses [CLIP_NOT_FOUND, KEY_OUTSIDE_CLIP, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TIME_NEGATIVE, TRACK_LOCKED]
        example { "clip": "clip:1", "knob": "opacity", "at": "2s", "value": 40.0 };

        /// Удаляет ключ. После последнего ручка остаётся на его значении.
        "key.delete" Delete {
            clip: ClipRef,
            knob: KnobRef,
            at: ClipMoment,
        }
        refuses [CLIP_NOT_FOUND, KEY_NOT_FOUND, KNOB_UNKNOWN, TRACK_LOCKED]
        example { "clip": "clip:1", "knob": "opacity", "at": "1s" };

        /// Двигает несколько ключей разом.
        "key.move" Move {
            clip: ClipRef,
            keys: Vec<KeyPlace>,
            by: Shift,
        }
        refuses [
            CLIP_NOT_FOUND, KEY_NOT_FOUND, KEY_OUTSIDE_CLIP, KEY_PLACE_TAKEN, KNOB_UNKNOWN, TIME_NEGATIVE,
            TRACK_LOCKED,
        ]

        example { "clip": "clip:1", "keys": [{ "knob": "opacity", "at": "1s" }], "by": "0.5s" };

        /// Меняет плавность хода от ключа к следующему.
        "key.set_easing" SetEasing {
            clip: ClipRef,
            knob: KnobRef,
            at: ClipMoment,
            easing: Easing,
        }
        refuses [CLIP_NOT_FOUND, KEY_NOT_FOUND, KNOB_UNKNOWN, TRACK_LOCKED]
        example { "clip": "clip:1", "knob": "opacity", "at": "1s", "easing": "smooth_both" };

        /// Что идёт после последнего ключа. `null` — значение стоит.
        "key.repeat" Repeat {
            clip: ClipRef,
            knob: KnobRef,
            way: Option<RepeatWay>,
        }
        refuses [CLIP_NOT_FOUND, KEY_NOT_FOUND, KNOB_UNKNOWN, TRACK_LOCKED]
        example { "clip": "clip:1", "knob": "opacity", "way": "back_and_forth" };

        /// Снимает всю анимацию ручки и оставляет её на этом значении.
        "knob.stop" Stop {
            clip: ClipRef,
            knob: KnobRef,
            value: KnobValue,
        }
        refuses [CLIP_NOT_FOUND, KEY_NOT_FOUND, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:1", "knob": "opacity", "value": 100.0 };

        /// Отдаёт ручку другой ручке, звуку или формуле. `null` — снять связь.
        "knob.lead" Lead {
            clip: ClipRef,
            knob: KnobRef,
            lead: Option<Box<Lead>>,
        }
        refuses [CLIP_NOT_FOUND, FORMULA_REJECTED, KNOB_NOT_ANIMATED, KNOB_UNKNOWN, LEAD_REJECTED, TRACK_LOCKED]

        example {
            "clip": "clip:5",
            "knob": "rotation",
            "lead": { "from": { "formula": { "text": "sin(time * 2) * 30" } } }
        };

        /// Кладёт в клип движение, снятое рукой.
        "knob.record" Record {
            clip: ClipRef,
            takes: Vec<KnobTake>,
            care: HandCare,
        }
        refuses [CLIP_NOT_FOUND, KNOB_UNKNOWN, TRACK_LOCKED]
        example {
            "clip": "clip:5",
            "takes": [{ "knob": "scale", "samples": [
                { "at": "0s", "value": 100.0 }, { "at": "0.5s", "value": 140.0 }, { "at": "1s", "value": 120.0 }
            ] }],
            "care": { "smoothing": "0s", "looseness": 0.01 }
        };

        /// Превращает движение ведомой ручки в обычные ключи.
        "knob.bake" Bake {
            clip: ClipRef,
            knob: KnobRef,
        }
        refuses [CLIP_NOT_FOUND, KEY_NOT_FOUND, KNOB_UNKNOWN, TRACK_LOCKED]
        example { "clip": "clip:6", "knob": "rotation" };

        /// Ставит клип в этот момент в это место: добавляет точку его пути или двигает прежнюю.
        "path.set_point" SetPoint {
            clip: ClipRef,
            at: ClipMoment,
            place: FramePoint,
            /// Как путь пройдёт через новую точку. У прежней изгиб остаётся своим.
            #[serde(default = "smooth", skip_serializing_if = "is_smooth")]
            bend: Bend,
        }
        refuses [CLIP_NOT_FOUND, KEY_OUTSIDE_CLIP, TIME_NEGATIVE, TRACK_LOCKED]
        example { "clip": "clip:7", "at": "3s", "place": { "x": 300.0, "y": -100.0 } };

        /// Ставит точку на саму линию пути, не меняя её.
        "path.mark" MarkPath {
            clip: ClipRef,
            at: ClipMoment,
        }
        refuses [CLIP_NOT_FOUND, KEY_OUTSIDE_CLIP, KNOB_NOT_ANIMATED, TIME_NEGATIVE, TRACK_LOCKED]
        example { "clip": "clip:7", "at": "2s" };

        /// Сгибает путь в точке иначе.
        "path.bend" BendPath {
            clip: ClipRef,
            at: ClipMoment,
            bend: Bend,
        }
        refuses [CLIP_NOT_FOUND, KEY_NOT_FOUND, KNOB_NOT_ANIMATED, TRACK_LOCKED]
        example { "clip": "clip:7", "at": "0s", "bend": "corner" };

        /// Ведёт ус точки пути.
        "path.pull" PullPath {
            clip: ClipRef,
            at: ClipMoment,
            side: Whisker,
            /// Конец уса, считая от точки.
            tip: FramePoint,
            other: OtherWhisker,
        }
        refuses [CLIP_NOT_FOUND, KEY_NOT_FOUND, KNOB_NOT_ANIMATED, TRACK_LOCKED]
        example {
            "clip": "clip:7", "at": "0s", "side": "leaving", "tip": { "x": 50.0, "y": 0.0 }, "other": "follows"
        };

        /// Сдвигает весь путь.
        "path.shift" ShiftPath {
            clip: ClipRef,
            by: FramePoint,
        }
        refuses [CLIP_NOT_FOUND, KNOB_NOT_ANIMATED, TRACK_LOCKED]
        example { "clip": "clip:7", "by": { "x": 0.0, "y": 40.0 } };

        /// Делает скорость одинаковой по всему пути. Форма не меняется.
        "path.even_out" EvenOutPath {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, KNOB_NOT_ANIMATED, TRACK_LOCKED]
        example { "clip": "clip:7" };
    }
}

const fn smooth() -> Bend {
    Bend::Smooth
}

fn is_smooth(bend: &Bend) -> bool {
    *bend == Bend::Smooth
}
