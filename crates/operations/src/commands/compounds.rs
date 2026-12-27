//! Графика: содержимое, виды, ручки снаружи, шаблоны и диаграммы.
use super::{operations, template_example};
use crate::wire::{
    Inner,
    amounts::FramePoint,
    charts::ChartSpec,
    clips::LinkPolicy,
    graphics::{Delivery, OutsideValues, Socket, Template, TemplateMark},
    ids::{ClipRef, CompoundRef, Key, LookRef},
    is_default,
    knobs::KnobValues,
    shapes::Drawing,
    time::{EndLengths, Length},
};

operations! {
    /// Правки графики.
    GraphicOperation {
        /// Собирает клипы в новую графику на их месте.
        "graphic.fold" Fold {
            clips: Vec<ClipRef>,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
            /// Середина того, что видно: вокруг неё графика вертится и растёт. Не названа — программа найдёт её сама.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            center: Option<FramePoint>,
        }
        refuses [LAYER_NOTHING_BENEATH, LOOKS_DIFFER, TRACK_LOCKED]
        creates [Compound, Clip, Track]
        example { "clips": ["clip:5", "clip:6"] };

        /// Возвращает содержимое на дорожки вместо самой графики.
        "graphic.break_apart" BreakApart {
            clips: Vec<ClipRef>,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [CLIP_NOT_COMPOUND, COMPOUND_RETIMED, TRACK_LOCKED]
        creates [Clip, Track]
        example { "clips": ["clip:9"] };

        /// Даёт клипу собственную копию содержимого: правки в ней не меняют остальные.
        "graphic.make_independent" MakeIndependent {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_COMPOUND, TRACK_LOCKED]
        creates [Compound]
        example { "clip": "clip:9" };

        /// Переименовывает графику.
        "graphic.rename" Rename {
            graphic: CompoundRef,
            name: String,
        }
        refuses [COMPOUND_NAME_EMPTY]
        example { "graphic": "compound:1", "name": "Плашка" };

        /// Заводит в библиотеке графику из файла.
        "graphic.add_drawing" AddDrawing {
            drawing: Box<Drawing>,
            length: Length,
        }
        refuses [RANGE_EMPTY]
        creates [Compound]
        example { "length": "5s", "drawing": {
            "name": "Логотип",
            "file": {
                "path": "/project/logo.svg", "print": "00000000000000a1", "is_followed": true,
                "scale_millionths": 1_000_000, "names": ["круг"]
            },
            "parts": [{
                "name": "круг", "place": { "x": 0.0, "y": 0.0 },
                "outlines": [{ "tracks": [{ "is_closed": true, "knots": [
                    { "at": [0.0, -100.0], "before": [-55.0, 0.0], "after": [55.0, 0.0] },
                    { "at": [100.0, 0.0], "before": [0.0, -55.0], "after": [0.0, 55.0] },
                    { "at": [0.0, 100.0], "before": [55.0, 0.0], "after": [-55.0, 0.0] },
                    { "at": [-100.0, 0.0], "before": [0.0, 55.0], "after": [0.0, -55.0] }
                ] }] }]
            }]
        } };

        /// Приводит графику к новому содержимому её файла. Тронутое рукой остаётся.
        "graphic.update_drawing" UpdateDrawing {
            graphic: CompoundRef,
            drawing: Box<Drawing>,
        }
        creates [Clip]
        example { "graphic": "compound:2", "drawing": {
            "name": "Логотип",
            "file": {
                "path": "/project/logo.svg", "print": "00000000000000a2", "is_followed": true,
                "scale_millionths": 1_000_000, "names": ["круг"]
            },
            "parts": [{
                "name": "круг", "place": { "x": 30.0, "y": 0.0 },
                "outlines": [{ "tracks": [{ "is_closed": true, "knots": [
                    { "at": [0.0, -100.0], "before": [-71.5, 0.0], "after": [71.5, 0.0] },
                    { "at": [130.0, 0.0], "before": [0.0, -55.0], "after": [0.0, 55.0] },
                    { "at": [0.0, 100.0], "before": [71.5, 0.0], "after": [-71.5, 0.0] },
                    { "at": [-130.0, 0.0], "before": [0.0, 55.0], "after": [0.0, -55.0] }
                ] }] }]
            }]
        } };

        /// Обновлять ли графику вслед за файлом.
        "graphic.set_followed" FollowFile {
            graphic: CompoundRef,
            is_followed: bool,
        }
        example { "graphic": "compound:2", "is_followed": false };

        /// Заводит в библиотеке диаграмму по таблице.
        "chart.add" AddChart {
            name: String,
            chart: Box<ChartSpec>,
            length: Length,
        }
        refuses [CHART_NO_NUMBERS, RANGE_EMPTY]
        creates [Compound]
        example { "name": "Продажи", "length": "5s", "chart": {
            "kind": "columns", "table": "table:1", "names": "Месяц", "values": "Продажи", "most": 10,
            "width": 1200.0, "height": 600.0, "thickness": 80.0, "gap": 20.0, "text_size": 40.0,
            "ink": { "axis": "#ffffff", "series": ["#3388ff"] }
        } };

        /// Настраивает диаграмму.
        "chart.set" EditChart {
            graphic: CompoundRef,
            chart: Box<ChartSpec>,
        }
        creates [Clip]
        example { "graphic": "compound:3", "chart": {
            "kind": "bars", "table": "table:1", "names": "Месяц", "values": "Продажи", "most": 10,
            "width": 1000.0, "height": 600.0, "thickness": 60.0, "gap": 20.0, "text_size": 40.0,
            "ink": { "axis": "#ffffff", "series": ["#ff8833"] }
        } };

        /// Где у графики кончается появление и начинается уход. `null` — подскажет содержимое.
        "graphic.set_ends" SetEnds {
            graphic: CompoundRef,
            ends: Option<EndLengths>,
        }
        example { "graphic": "compound:1", "ends": { "entrance": "0.5s", "exit": "0.5s" } };

        /// Ставит графику из шаблона, обновляет её до нового издания или меняет графику в клипе.
        "template.accept" AcceptTemplate {
            template: Template,
            delivery: Delivery,
        }
        refuses [CLIP_NOT_COMPOUND, TIME_NEGATIVE]
        creates [Compound, Clip, Track, Media]
        example {
            "template": { "parcel": { "file": template_example::record() }, "mark": { "key": "00000000000000b1", "edition": "0000000000000001" } },
            "delivery": { "place": { "at": "0s" } }
        };

        /// Запоминает, в какой шаблон графику сохранили.
        "template.mark" MarkTemplate {
            graphic: CompoundRef,
            mark: TemplateMark,
        }
        example { "graphic": "compound:1", "mark": { "key": "00000000000000b1", "edition": "0000000000000001" } };

        /// Убирает из проекта графику, которая нигде не стоит.
        "graphic.remove" Remove {
            graphic: CompoundRef,
        }
        refuses [COMPOUND_IN_USE, COMPOUND_IS_OPEN]
        example { "graphic": "compound:3" };

        /// Заводит новый вид графики, пока такой же, как `like`.
        "look.add" AddLook {
            graphic: CompoundRef,
            /// Не назван — как первый вид.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            like: Option<Key>,
        }
        creates [Look]
        example { "graphic": "compound:1" };

        /// Переименовывает вид.
        "look.rename" RenameLook {
            look: LookRef,
            name: String,
        }
        example { "look": "look:1/look-2", "name": "Ночь" };

        /// Клипы в этом виде снова такие же, как в первом.
        "look.forget" ForgetLook {
            look: LookRef,
            /// Клипы внутри графики.
            clips: Inner<Vec<ClipRef>>,
        }
        example { "look": "look:1/look-2", "clips": ["clip:19"] };

        /// Убирает вид. Копии, которые его показывали, возвращаются к первому.
        "look.remove" RemoveLook {
            look: LookRef,
        }
        example { "look": "look:1/look-2" };

        /// Меняет постоянные цвета графики снаружи: имя «paint-ffffff» — цвет, каким он лежит
        /// внутри.
        "graphic.repaint" Repaint {
            clip: ClipRef,
            colors: KnobValues,
        }
        refuses [COMPOUND_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:9", "colors": { "paint-ffffff": { "color": [1.0, 0.5, 0.0, 1.0] } } };

        /// Возвращает графике цвета, с которыми её сделали, и снимает с них ключи.
        "graphic.reset_paint" ResetPaint {
            clip: ClipRef,
        }
        refuses [KNOB_NOT_ANIMATED, TRACK_LOCKED]
        example { "clip": "clip:9" };

        /// Выносит ручку содержимого наружу: у каждой копии графики будет своё значение.
        "outside_list.show" ShowOutside {
            graphic: CompoundRef,
            socket: Socket,
        }
        refuses [OUTSIDE_KNOB_NOT_FOUND]
        example { "graphic": "compound:1", "socket": { "clip": "clip:19", "what": { "knob": "rotation" } } };

        /// Убирает ручку из списка. Значения копий ждут, пока её не вынесут снова.
        "outside_list.hide" HideOutside {
            graphic: CompoundRef,
            knob: Key,
        }
        refuses [OUTSIDE_KNOB_NOT_FOUND]
        example { "graphic": "compound:1", "knob": "outside-1" };

        /// Переименовывает вынесенную ручку. Пустое имя возвращает подобранное.
        "outside_list.rename" RenameOutside {
            graphic: CompoundRef,
            knob: Key,
            name: String,
        }
        refuses [OUTSIDE_KNOB_NOT_FOUND]
        example { "graphic": "compound:1", "knob": "outside-1", "name": "Имя гостя" };

        /// Переставляет вынесенную ручку.
        "outside_list.move" MoveOutside {
            graphic: CompoundRef,
            knob: Key,
            /// Перед какой по счёту видимой ручкой, с нуля. Дальше последней — в конец.
            before: usize,
        }
        refuses [OUTSIDE_KNOB_NOT_FOUND]
        example { "graphic": "compound:1", "knob": "outside-1", "before": 5 };

        /// Ставит этой копии графики значения вынесенных ручек.
        "outside.set" SetOutside {
            clip: ClipRef,
            values: OutsideValues,
        }
        refuses [CLIP_NOT_COMPOUND, OUTSIDE_KNOB_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:9", "values": { "outside-1": { "words": "Анна" } } };

        /// Возвращает вынесенной ручке значение самой графики.
        "outside.reset" ResetOutside {
            clip: ClipRef,
            knob: Key,
        }
        refuses [CLIP_NOT_COMPOUND, OUTSIDE_KNOB_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:9", "knob": "outside-1" };

        /// Возвращает все вынесенные ручки копии.
        "outside.reset_all" ResetAllOutside {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_COMPOUND, TRACK_LOCKED]
        example { "clip": "clip:9" };

        /// Наполняет графику первой строкой таблицы, а за ней кладёт по копии на каждую следующую.
        "graphic.place_rows" PlaceRows {
            clip: ClipRef,
            /// Значения вынесенных ручек, по набору на копию.
            rows: Vec<OutsideValues>,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [CLIP_NOT_COMPOUND, OUTSIDE_KNOB_NOT_FOUND, TRACK_LOCKED]
        creates [Clip]
        example { "clip": "clip:9", "rows": [
            { "outside-1": { "words": "Анна" } }, { "outside-1": { "words": "Борис" } }
        ] };
    }
}
