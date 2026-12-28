//! Имена и входы чтений. Ответы собирает соседний модуль.
use super::{
    BoundsView, ClipKind, ClipRow, EffectDescription, EffectView, FragmentRecord, FrameFormatView,
    GraphicView, InstrumentDescription, InstrumentView, KnobFamily, KnobView, LookView, MarkerView,
    MaskView, MediaView, NoteView, ObjectView, OutsideKnobNow, PatternView, PlayedNoteView,
    ProjectView, TableRow, TableView, TemplateRecord, TrackView, TrackedObjectView, TransitionView,
};
use crate::{
    reasons,
    wire::{
        effects::{EffectCode, LutTable},
        ids::{ClipRef, CompoundRef, ObjectRef, PatternRef, TableRef, TrackRef},
        time::Moment,
        tracking::PathPoint,
    },
};
use protocol::ObjectId;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// То, что о чтении известно, кроме схем входа и ответа.
#[derive(Clone, Copy)]
pub struct QueryDescription {
    pub name: &'static str,
    /// Причины отказа, свойственные ему самому.
    pub refusals: &'static [&'static str],
    /// Отдаёт ли ответ страницами.
    pub is_paged: bool,
    /// Схема того, что лежит в `items`: у списка — одной его строки.
    pub output: fn(&mut SchemaGenerator) -> Schema,
    pub example: fn() -> Value,
}

macro_rules! queries {
    ($(
        $(#[$about:meta])*
        $name:literal $query:ident { $( $(#[$field_note:meta])* $field:ident : $type:ty ),* $(,)? }
            -> $shape:ident < $output:ty >
        $( refuses [ $($reason:ident),* $(,)? ] )?
        example $example:tt;
    )+) => {
        /// Чтение с разобранным входом.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub enum Query {
            $(
                $(#[$about])*
                #[serde(rename = $name)]
                $query { $( $(#[$field_note])* $field : $type ),* }
            ),+
        }

        impl Query {
            pub const LIST: &'static [QueryDescription] = &[
                $(QueryDescription {
                    name: $name,
                    refusals: &[$( $(reasons::$reason),* )?],
                    is_paged: queries!(@is_paged $shape),
                    output: |generator| generator.subschema_for::<$output>(),
                    example: || serde_json::json!($example),
                }),+
            ];
        }
    };
    (@is_paged One) => { false };
    (@is_paged Pages) => { true };
}

queries! {
    /// Проект и открытый монтаж: настройки, форматы, дорожки, сколько чего есть.
    "project.get" Project {} -> One<ProjectView>
    example {};

    /// Любой объект целиком по его имени. Форма ответа зависит от вида объекта.
    "object.get" Object {
        object: ObjectId,
    } -> One<ObjectView>
    refuses [
        MEDIA_NOT_FOUND, TRACK_NOT_FOUND, CLIP_NOT_FOUND, EFFECT_NOT_FOUND, EFFECT_FOLDER_NOT_FOUND,
        MASK_NOT_FOUND, MOTION_NOT_FOUND, TRANSITION_NOT_FOUND, MARKER_NOT_FOUND, COMPOUND_NOT_FOUND,
        LOOK_NOT_FOUND, FORMAT_NOT_FOUND, TABLE_NOT_FOUND, TRACKED_OBJECT_NOT_FOUND, LINK_NOT_FOUND,
        PIN_NOT_FOUND, ZONE_NOT_FOUND, FORCE_NOT_FOUND, INSTRUMENT_NOT_FOUND, PATTERN_NOT_FOUND, NOTE_NOT_FOUND,
    ]
    example { "object": "clip:1" };

    /// Файлы библиотеки.
    "media.list" Media {} -> Pages<MediaView>
    example {};

    /// Дорожки открытого монтажа сверху вниз.
    "track.list" Tracks {} -> Pages<TrackView>
    example {};

    /// Клипы открытого монтажа: дорожки сверху вниз, внутри дорожки — по времени.
    "clip.list" Clips {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<TrackRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ClipKind>,
        /// Только те, что видны или слышны не раньше этого момента.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Moment>,
        /// Только те, что начинаются раньше этого момента.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Moment>,
    } -> Pages<ClipRow>
    refuses [TRACK_NOT_FOUND]
    example { "track": "track:3", "kind": "text" };

    /// Все ручки клипа: значение в момент монтажа, своё постоянное, откуда берётся, пределы и единица.
    "clip.knobs" ClipKnobs {
        clip: ClipRef,
        /// Не назван — начало клипа.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Moment>,
    } -> Pages<KnobView>
    refuses [CLIP_NOT_FOUND]
    example { "clip": "clip:1", "at": "1s" };

    /// Что у клипов видно в этот момент: у каждого в его точках и у всех вместе в кадре.
    "clip.bounds" ClipBounds {
        clips: Vec<ClipRef>,
        at: Moment,
    } -> One<BoundsView>
    refuses [CLIP_NOT_FOUND]
    example { "clips": ["clip:5", "clip:6"], "at": "1s" };

    /// Записывает клипы куском монтажа. Вставить его можно и после того, как самих клипов не стало: вырезают этим
    /// чтением, `clip.delete` и `clip.paste`.
    "clip.fragment" ClipFragment {
        clips: Vec<ClipRef>,
    } -> One<FragmentRecord>
    refuses [CLIPBOARD_EMPTY, CLIP_NOT_FOUND]
    example { "clips": ["clip:5"] };

    /// Записывает графику клипа шаблоном: его примет `template.accept` этого или другого проекта.
    "template.get" Template {
        /// Клип, который эту графику показывает.
        clip: ClipRef,
    } -> One<TemplateRecord>
    refuses [CLIP_NOT_COMPOUND, CLIP_NOT_FOUND]
    example { "clip": "clip:9" };

    /// Ручки, которые графика показывает снаружи, и чем они заняты в этой копии.
    "clip.outside" ClipOutside {
        clip: ClipRef,
    } -> Pages<OutsideKnobNow>
    refuses [CLIP_NOT_FOUND]
    example { "clip": "clip:9" };

    /// Эффекты клипа, дорожки или файла по порядку действия.
    "effect.list" Effects {
        /// Клип, дорожка или файл.
        owner: ObjectId,
    } -> Pages<EffectView>
    refuses [CLIP_NOT_FOUND, TRACK_NOT_FOUND, MEDIA_NOT_FOUND]
    example { "owner": "clip:1" };

    /// Код эффекта или перехода: описание и шейдеры.
    "effect.code" EffectCode {
        /// Правка клипа, дорожки или файла либо переход.
        effect: ObjectId,
    } -> One<EffectCode>
    refuses [EFFECT_HAS_NO_CODE, EFFECT_NOT_FOUND, TRANSITION_NOT_FOUND]
    example { "effect": "effect:1" };

    /// Числа таблицы цвета по её отпечатку.
    "lut.get" Lut {
        print: String,
    } -> One<LutTable>
    refuses [LUT_UNKNOWN]
    example { "print": "lut:1" };

    /// Маски клипа и его эффектов.
    "mask.list" Masks {
        clip: ClipRef,
    } -> Pages<MaskView>
    refuses [CLIP_NOT_FOUND]
    example { "clip": "clip:1" };

    /// Переходы открытого монтажа.
    "transition.list" Transitions {} -> Pages<TransitionView>
    example {};

    /// Маркеры открытого монтажа.
    "marker.list" Markers {} -> Pages<MarkerView>
    example {};

    /// Графика и составные клипы проекта.
    "graphic.list" Graphics {} -> Pages<GraphicView>
    example {};

    /// Виды графики по порядку показа.
    "look.list" Looks {
        graphic: CompoundRef,
    } -> Pages<LookView>
    refuses [COMPOUND_NOT_FOUND]
    example { "graphic": "compound:1" };

    /// Дополнительные форматы кадра.
    "format.list" Formats {} -> Pages<FrameFormatView>
    example {};

    /// Таблицы проекта.
    "table.list" Tables {} -> Pages<TableView>
    example {};

    /// Строки таблицы: ячейки в порядке колонок.
    "table.rows" TableRows {
        table: TableRef,
    } -> Pages<TableRow>
    refuses [TABLE_NOT_FOUND]
    example { "table": "table:1" };

    /// Отслеженные предметы.
    "tracked_object.list" TrackedObjects {} -> Pages<TrackedObjectView>
    example {};

    /// Путь предмета по кадрам файла.
    "tracked_object.path" TrackedPath {
        object: ObjectRef,
    } -> Pages<PathPoint>
    refuses [TRACKED_OBJECT_NOT_FOUND]
    example { "object": "tracked_object:1" };

    /// Инструменты проекта: чем считаются, как стоят их ручки и какие клипы ими звучат.
    "instrument.list" Instruments {} -> Pages<InstrumentView>
    example {};

    /// Инструменты, которые умеет программа: ручки с пределами, свойства нот, играет ли он ноты и удары.
    "instrument.catalogue" InstrumentCatalogue {} -> Pages<InstrumentDescription>
    example {};

    /// Паттерны проекта: длина, партии и клипы, которые их играют.
    "pattern.list" Patterns {} -> Pages<PatternView>
    example {};

    /// Ноты паттерна, партия за партией. Место каждой — от начала паттерна.
    "pattern.notes" PatternNotes {
        pattern: PatternRef,
    } -> Pages<NoteView>
    refuses [PATTERN_NOT_FOUND]
    example { "pattern": "pattern:1" };

    /// Ноты клипа там, где они звучат на монтаже, по порядку: с темпом, кругами, скоростью и краями клипа. У клипа, который
    /// нот не играет, их нет.
    "clip.notes" ClipNotes {
        clip: ClipRef,
    } -> Pages<PlayedNoteView>
    refuses [CLIP_NOT_FOUND]
    example { "clip": "clip:25" };

    /// Ручки, которые бывают у клипов и масок, по семействам: пределы, единицы, варианты и то, с чего они начинают в
    /// этом проекте. Промежутки первых копий подбирают по самому клипу: какими они вышли, отвечает `clip.knobs`.
    "knob.list" Knobs {} -> Pages<KnobFamily>
    example {};

    /// Эффекты и переходы каталога программы вместе с ручками.
    "effect.catalogue" Catalogue {} -> Pages<EffectDescription>
    example {};
}
