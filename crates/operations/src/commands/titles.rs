//! Титры, субтитры и фигуры.
use super::operations;
use crate::wire::{
    amounts::{Area, Percent, Plain},
    graphics::{Caption, CaptionDress, CaptionEdit},
    ids::{ClipRef, MaskRef},
    knobs::KnobValues,
    shapes::ShapeKind,
    text::{
        Color, FontChange, Overflow, PlateShape, SpokenShape, Spot, TextAlignment, TextInk,
        TextLayer, TextRange, TextTemplate, TextValues,
    },
    time::Moment,
};

operations! {
    /// Правки титров, субтитров и фигур.
    TitleOperation {
        /// Меняет весь текст. Слова со своим видом находят своё место сами.
        "title.write" Write {
            clip: ClipRef,
            text: String,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "text": "Новый текст" };

        /// Заменяет отрезок текста.
        "title.replace_text" ReplaceText {
            clip: ClipRef,
            range: TextRange,
            with: String,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TEXT_RANGE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:5", "range": { "start": 0, "end": 5 }, "with": "Howdy" };

        /// Меняет шрифт, толщину или наклон букв.
        "title.set_font" SetFont {
            clip: ClipRef,
            change: FontChange,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "change": { "weight": 700 } };

        /// Ставит названные ручки титра: размер, интервалы, толщину обводки.
        "title.set" SetValues {
            clip: ClipRef,
            values: TextValues,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, KNOB_UNKNOWN, TRACK_LOCKED]
        example { "clip": "clip:5", "values": { "size": 90.0 } };

        /// Меняет цвет букв или части оформления.
        "title.set_color" SetColor {
            clip: ClipRef,
            ink: TextInk,
            color: Color,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "ink": "fill", "color": "#ffcc00" };

        /// Включает или выключает часть оформления: обводку, тень, свечение, подложку.
        "title.set_layer_enabled" SwitchLayer {
            clip: ClipRef,
            layer: TextLayer,
            enabled: bool,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "layer": "shadow", "enabled": true };

        /// Выравнивает строки.
        "title.align" Align {
            clip: ClipRef,
            alignment: TextAlignment,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "alignment": "left" };

        /// Ведёт число в тексте от этого значения до написанного. `null` — число стоит, как написано.
        "title.count_from" Count {
            clip: ClipRef,
            from: Option<Plain<f64>>,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "from": 0.0 };

        /// Что делать со слишком длинной строкой.
        "title.set_overflow" SetOverflow {
            clip: ClipRef,
            overflow: Overflow,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "overflow": "shrink" };

        /// За какую точку держать текст, когда он растёт. `null` — по выравниванию.
        "title.hold_at" HoldAt {
            clip: ClipRef,
            spot: Option<Spot>,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "spot": { "across": -1, "down": 1 } };

        /// На что делится подложка.
        "title.set_plate" SetPlate {
            clip: ClipRef,
            shape: PlateShape,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "shape": "word" };

        /// Чем выделяется звучащее слово.
        "title.set_spoken" SetSpoken {
            clip: ClipRef,
            shape: SpokenShape,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        example { "clip": "clip:5", "shape": "plate" };

        /// Меняет начертание отрезка.
        "title.set_part_font" SetPartFont {
            clip: ClipRef,
            range: TextRange,
            change: FontChange,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TEXT_RANGE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:5", "range": { "start": 0, "end": 5 }, "change": { "italic": true } };

        /// Меняет размер отрезка относительно общего.
        "title.set_part_size" SetPartSize {
            clip: ClipRef,
            range: TextRange,
            size: Percent,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TEXT_RANGE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:5", "range": { "start": 0, "end": 5 }, "size": 150.0 };

        /// Красит отрезок.
        "title.set_part_color" SetPartColor {
            clip: ClipRef,
            range: TextRange,
            color: Color,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TEXT_RANGE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:5", "range": { "start": 0, "end": 5 }, "color": "#ff0000" };

        /// Отрезок снова выглядит как весь титр.
        "title.reset_part" ResetPart {
            clip: ClipRef,
            range: TextRange,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TEXT_RANGE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:5", "range": { "start": 6, "end": 9 } };

        /// Надевает готовый вид. Размер и выравнивание остаются свои.
        "title.dress" Dress {
            clip: ClipRef,
            template: Box<TextTemplate>,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_TEXT, TRACK_LOCKED]
        creates [Motion]
        example { "clip": "clip:5", "template": { "name": "Мой", "style": { "fill": "#00ff88" } } };

        /// Кладёт титр за предмет, который вырезает эта маска клипа.
        "title.put_behind" PutBehind {
            clip: ClipRef,
            mask: MaskRef,
            text: String,
        }
        refuses [CLIP_NOT_FOUND, MASK_NOT_FOUND, TRACK_LOCKED]
        creates [Clip, Track]
        example { "clip": "clip:1", "mask": "mask:2", "text": "За спиной" };

        /// Ставит субтитры из речи вместо прежних таких же.
        "captions.place" PlaceCaptions {
            captions: Vec<Caption>,
            #[serde(default)]
            dress: Box<CaptionDress>,
        }
        refuses [RANGE_EMPTY, TIME_NEGATIVE, TRACK_LOCKED]
        creates [Clip, Track]
        example { "captions": [{ "text": "Привет", "timeline": { "start": "0s", "end": "1s" } }] };

        /// Меняет вид всех субтитров из речи сразу.
        "captions.edit" EditCaptions {
            edits: Vec<CaptionEdit>,
        }
        example { "edits": [{ "style": { "position_y": 300.0 } }] };

        /// Ставит рамку фигуры туда, куда её дотянули.
        "shape.set_frame" FrameShape {
            clip: ClipRef,
            area: Area,
            /// Момент, в который её тянули: анимированный размер получит ключ.
            at: Moment,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_SHAPE, TRACK_LOCKED]
        example {
            "clip": "clip:6",
            "area": { "center": { "x": 0.0, "y": 0.0 }, "size": { "x": 300.0, "y": 100.0 } },
            "at": "1s"
        };

        /// Превращает фигуру в другую. Общие ручки остаются как были.
        "shape.become" BecomeShape {
            clip: ClipRef,
            kind: ShapeKind,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_SHAPE, SHAPE_UNRELATED, TRACK_LOCKED]
        example { "clip": "clip:6", "kind": "star" };

        /// Ставит названные ручки фигуры. Концы линии считают от её середины: после правки одного конца середина снова в
        /// нуле, а на экране линия не сдвинулась.
        "shape.set" SetShape {
            clip: ClipRef,
            values: KnobValues,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_SHAPE, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:6", "values": { "width": 500.0 } };

        /// Возвращает фигуре заводской вид вместе с анимацией.
        "shape.reset" ResetShape {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_SHAPE, TRACK_LOCKED]
        example { "clip": "clip:6" };
    }
}
