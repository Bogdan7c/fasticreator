//! Клипы на таймлайне, дорожки, маркеры и переходы.
use super::operations;
use crate::wire::{
    amounts::{Balance, Decibels},
    clips::{
        ClipEdge, ClipPlace, ClipStart, CutPlace, GapPolicy, LinkPolicy, Material, NewClip,
        NewTrackPlace, SourceEdit, TakePlace, TrackKind,
    },
    effects::Effect,
    fragment::Fragment,
    graphics::Joint,
    ids::{ClipRef, EffectRef, MarkerRef, TrackRef, TransitionRef},
    is_default,
    media::MediaFile,
    pace::PlannedTrim,
    project::{Ducking, TrackRole},
    time::{Length, Moment, Span, Step},
};

operations! {
    /// Правки таймлайна.
    TimelineOperation {
        /// Ставит материал библиотеки: подсоединяет поверх, вставляет, дописывает в конец или кладёт вместо того, что
        /// там лежит. Видео со звуком встаёт связанной парой.
        "material.place" PlaceMaterial {
            material: Material,
            way: SourceEdit,
            at: Moment,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [COMPOUND_INTO_ITSELF, TIME_OUT_OF_RANGE, TRACK_LOCKED]
        creates [Clip, Track, LinkGroup]
        example { "material": { "media": "media:1" }, "way": "append", "at": "0s" };

        /// Кладёт новый клип поверх монтажа: на свободную верхнюю дорожку либо на новую.
        "clip.connect" Connect {
            new: NewClip,
        }
        refuses [CLIP_SOURCE_BEFORE_START, MEDIA_HAS_NO_STREAM, MEDIA_TOO_SHORT]
        creates [Clip, Track]
        example { "new": {
            "content": { "text": { "text": "Привет" } },
            "timeline": { "start": "1s", "end": "3s" }
        } };

        /// Ставит новый клип на названное место; видео со звуком встаёт связанной парой.
        "clip.insert" Insert {
            new: NewClip,
            place: ClipPlace,
        }
        refuses [
            CLIP_SOURCE_BEFORE_START, LAYER_ON_MAIN_TRACK, MEDIA_HAS_NO_STREAM, MEDIA_TOO_SHORT, SPOT_TAKEN,
            TRACK_LOCKED, TRACK_WRONG_KIND,
        ]
        creates [Clip, Track, LinkGroup]
        example {
            "new": {
                "content": { "media": { "media": "media:1", "stream": "video" } },
                "timeline": { "start": "40s", "end": "42s" },
                "source_start": "1s"
            },
            "place": { "track": "track:1" }
        };

        /// Ставит записанный голос: файл в библиотеку, клип на монтаж, прежние дубли под ним выключает, а под сказанными позже выключает его.
        "voice.add_take" AddVoiceTake {
            file: MediaFile,
            place: TakePlace,
            /// Дубли, которые новый заменяет.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            older: Vec<ClipRef>,
            /// Дубли, которые сказали позже него: под ними он молчит.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            newer: Vec<ClipRef>,
        }
        refuses [
            CLIP_SOURCE_BEFORE_START, MEDIA_FRAME_WITHOUT_PICTURE, MEDIA_HAS_NO_LENGTH, MEDIA_HAS_NO_STREAM,
            MEDIA_HAS_NO_STREAMS, MEDIA_NAME_EMPTY, MEDIA_PATH_EMPTY, MEDIA_TOO_SHORT,
        ]
        creates [Media, Clip, Track]
        example {
            "file": { "name": "take-1.wav", "path": "/project/take-1.wav", "has_audio": true, "duration": "3s" },
            "place": { "timeline": { "start": "1s", "end": "3s" }, "source_start": "0.5s" }
        };

        /// Ставит скопированный кусок монтажа.
        "clip.paste" Paste {
            fragment: Fragment,
            /// Новое начало самого раннего клипа куска.
            at: Moment,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [TIME_NEGATIVE, TRACK_LOCKED]
        creates [Clip, Track, Transition, LinkGroup]
        example { "fragment": { "copy_of": ["clip:5"] }, "at": "20s" };

        /// Удаляет клипы.
        "clip.delete" Delete {
            clips: Vec<ClipRef>,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            gap: GapPolicy,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [TRACK_LOCKED]
        example { "clips": ["clip:2"], "gap": "close" };

        /// Разрезает клипы в одной точке. Связанные половины остаются парами.
        "clip.split" Split {
            clips: Vec<ClipRef>,
            at: Moment,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [CLIP_SPLIT_OUTSIDE, TRACK_LOCKED]
        creates [Clip, LinkGroup]
        example { "clips": ["clip:1"], "at": "2s" };

        /// Отрезает у клипов всё до точки или после неё.
        "clip.trim_to" TrimTo {
            clips: Vec<ClipRef>,
            /// `start` — отрезать до точки, `end` — после неё.
            edge: ClipEdge,
            at: Moment,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            gap: GapPolicy,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [CLIP_SPLIT_OUTSIDE, CLIP_TRIM_OUTSIDE, TRACK_LOCKED]
        example { "clips": ["clip:3"], "edge": "end", "at": "10s" };

        /// Двигает край клипа.
        "clip.trim" Trim {
            clip: ClipRef,
            edge: ClipEdge,
            /// Новое место края.
            at: Moment,
        }
        refuses [CLIP_TRIM_OUTSIDE, TIME_NEGATIVE, TRACK_LOCKED]
        example { "clip": "clip:5", "edge": "end", "at": "4s" };

        /// Переносит клип на другую дорожку или в другое время.
        "clip.move" Move {
            clip: ClipRef,
            to: TrackRef,
            /// Новое начало клипа.
            start: Moment,
        }
        refuses [TIME_NEGATIVE, TRACK_LOCKED, TRACK_WRONG_KIND]
        example { "clip": "clip:5", "to": "track:3", "start": "1s" };

        /// Ставит клипы на новую дорожку.
        "clip.move_to_new_track" MoveToNewTrack {
            kind: TrackKind,
            place: NewTrackPlace,
            clips: Vec<ClipStart>,
        }
        refuses [TIME_NEGATIVE, TRACK_LOCKED, TRACK_WRONG_KIND]
        creates [Track]
        example {
            "kind": "text",
            "place": { "above": "track:3" },
            "clips": [{ "clip": "clip:5", "start": "1s" }]
        };

        /// Расчищает промежуток дорожки под клипы `keep`: их переезд идёт следующей командой того же пакета.
        "track.clear_spot" ClearSpot {
            track: TrackRef,
            range: Span,
            /// Клипы, которым место расчищают: их самих не трогают.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            keep: Vec<ClipRef>,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [TRACK_LOCKED]
        example { "track": "track:3", "range": { "start": "0s", "end": "1s" } };

        /// Смыкает пустое место дорожки, в котором лежит точка.
        "track.close_gap" CloseGap {
            track: TrackRef,
            at: Moment,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [GAP_NOT_HERE, TRACK_LOCKED]
        example { "track": "track:1", "at": "13s" };

        /// Вырезает отрезки времени на всех незапертых дорожках.
        "timeline.remove_ranges" RemoveRanges {
            /// По порядку; друг на друга не заходят.
            ranges: Vec<Span>,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            gap: GapPolicy,
            /// Дорожки, которые правка не трогает: музыка под вырезанной речью.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            spared: Vec<TrackRef>,
        }
        refuses [RANGE_NOTHING_TO_CUT, RANGES_OUT_OF_ORDER]
        creates [Clip, LinkGroup]
        example { "ranges": [{ "start": "9s", "end": "10s" }], "gap": "close" };

        /// Возвращает вырезанное между двумя кусками одного материала и раздвигает монтаж.
        "timeline.restore_cuts" RestoreCuts {
            places: Vec<CutPlace>,
            /// Дорожки, которые правка не трогает.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            spared: Vec<TrackRef>,
        }
        refuses [CUT_NOT_HERE, TRACK_LOCKED]
        creates [Clip, LinkGroup]
        example { "places": [{ "before": "clip:2", "from": "0s", "to": "0.5s" }] };

        /// Сдвигает склейку, материал внутри клипа или клип между соседями. Длина монтажа не меняется.
        "timeline.fine_trim" FineTrim {
            trim: PlannedTrim,
            by: Step,
        }
        refuses [CLIP_NO_ROOM_TO_TRIM, CLIPS_NOT_ADJACENT, CLIP_NOTHING_TO_SLIP, TRACK_LOCKED]
        example { "trim": { "what": { "roll": { "left": "clip:2", "right": "clip:3" } } }, "by": "0.2s" };

        /// Вставляет стоп-кадр картинки и раздвигает монтаж на его длину.
        "clip.freeze_frame" FreezeFrame {
            clip: ClipRef,
            at: Moment,
            duration: Length,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [CLIP_SPLIT_OUTSIDE, EFFECT_UNSUPPORTED, RANGE_EMPTY, TRACK_LOCKED]
        creates [Clip, LinkGroup]
        example { "clip": "clip:3", "at": "10s", "duration": "2s" };

        /// Связывает клипы: картинка и её звук двигаются и режутся вместе.
        "clip.link" Link {
            clips: Vec<ClipRef>,
        }
        refuses [LINK_NEEDS_TWO, LINK_SAME_TRACK, TRACK_LOCKED]
        creates [LinkGroup]
        example { "clips": ["clip:5", "clip:6"] };

        /// Снимает связь с клипов.
        "clip.unlink" Unlink {
            clips: Vec<ClipRef>,
        }
        refuses [TRACK_LOCKED]
        example { "clips": ["clip:1"] };

        /// Показывает или прячет дорожку.
        "track.set_visible" SetTrackVisible {
            track: TrackRef,
            visible: bool,
        }
        example { "track": "track:2", "visible": false };

        /// Запирает дорожку от правок или отпирает.
        "track.set_locked" SetTrackLocked {
            track: TrackRef,
            locked: bool,
        }
        example { "track": "track:2", "locked": true };

        /// Выключает или включает звук дорожки.
        "track.set_muted" SetTrackMuted {
            track: TrackRef,
            muted: bool,
        }
        example { "track": "track:4", "muted": true };

        /// Отмечает дорожку для сольного прослушивания: пока такие отметки есть, слышно только их. Дорожка, где звучать нечему, никого
        /// не глушит: отметка на ней ждёт звука.
        "track.set_solo" SetTrackSolo {
            track: TrackRef,
            solo: bool,
        }
        refuses [TRACK_WRONG_KIND]
        example { "track": "track:4", "solo": true };

        /// Громкость звуковой дорожки.
        "track.set_volume" SetTrackVolume {
            track: TrackRef,
            volume: Decibels,
        }
        refuses [TRACK_WRONG_KIND]
        example { "track": "track:4", "volume": -6.0 };

        /// Баланс звуковой дорожки между левым и правым.
        "track.set_balance" SetTrackBalance {
            track: TrackRef,
            balance: Balance,
        }
        refuses [TRACK_WRONG_KIND]
        example { "track": "track:4", "balance": -20.0 };

        /// Говорит, чем занята звуковая дорожка: речью, музыкой, звуками.
        "track.set_role" SetTrackRole {
            track: TrackRef,
            role: TrackRole,
        }
        refuses [TRACK_WRONG_KIND]
        example { "track": "track:4", "role": "music" };

        /// Насколько дорожка уступает речи.
        "track.set_ducking" SetTrackDucking {
            track: TrackRef,
            ducking: Ducking,
        }
        refuses [TRACK_WRONG_KIND]
        example { "track": "track:4", "ducking": 12.0 };

        /// Кладёт эффект на всю звуковую дорожку.
        "track.add_effect" AddTrackEffect {
            track: TrackRef,
            kind: Effect,
        }
        refuses [EFFECT_UNSUPPORTED, TRACK_WRONG_KIND]
        creates [Effect]
        example { "track": "track:4", "kind": { "named": { "name": "compressor" } } };

        /// Включает или выключает эффект дорожки.
        "track.set_effect_enabled" SwitchTrackEffect {
            track: TrackRef,
            effect: EffectRef,
            enabled: bool,
        }
        refuses [TRACK_WRONG_KIND]
        example { "track": "track:4", "effect": "effect:4", "enabled": false };

        /// Ставит эффекту дорожки все ручки сразу.
        "track.replace_effect" AdjustTrackEffect {
            track: TrackRef,
            effect: EffectRef,
            kind: Effect,
        }
        refuses [EFFECT_UNSUPPORTED, TRACK_WRONG_KIND]
        example { "track": "track:4", "effect": "effect:4", "kind": {
            "named": { "name": "compressor", "values": { "threshold": -30.0 } }
        } };

        /// Убирает эффект с дорожки.
        "track.remove_effect" RemoveTrackEffect {
            track: TrackRef,
            effect: EffectRef,
        }
        refuses [TRACK_WRONG_KIND]
        example { "track": "track:4", "effect": "effect:4" };

        /// Ставит переход на склейку двух клипов или на край одного.
        "transition.add" AddTransition {
            joint: Joint,
            duration: Length,
            kind: Effect,
        }
        refuses [
            TRACK_LOCKED, TRANSITION_JOINT_WRONG, TRANSITION_KIND_WRONG, TRANSITION_NO_MATERIAL,
            TRANSITION_PLACE_TAKEN,
        ]
        creates [Transition, Motion]
        example {
            "joint": { "cut": { "outgoing": "clip:2", "incoming": "clip:3" } },
            "duration": "0.5s",
            "kind": { "named": { "name": "cross_dissolve" } }
        };

        /// Меняет вид перехода. Место и длина остаются.
        "transition.set_kind" SetTransitionKind {
            transition: TransitionRef,
            kind: Effect,
        }
        refuses [TRACK_LOCKED, TRANSITION_KIND_WRONG]
        example { "transition": "transition:1", "kind": { "named": { "name": "wipe" } } };

        /// Меняет длину перехода.
        "transition.set_duration" SetTransitionDuration {
            transition: TransitionRef,
            duration: Length,
        }
        refuses [TRACK_LOCKED, TRANSITION_NO_MATERIAL]
        example { "transition": "transition:1", "duration": "0.4s" };

        /// Снимает переход.
        "transition.remove" RemoveTransition {
            transition: TransitionRef,
        }
        example { "transition": "transition:1" };

        /// Ставит маркер на линейку.
        "marker.add" AddMarker {
            at: Moment,
        }
        refuses [MARKER_FRAME_TAKEN, TIME_NEGATIVE]
        creates [Marker]
        example { "at": "3s" };

        /// Двигает маркер.
        "marker.move" MoveMarker {
            marker: MarkerRef,
            at: Moment,
        }
        refuses [MARKER_FRAME_TAKEN, TIME_NEGATIVE]
        example { "marker": "marker:1", "at": "4s" };

        /// Удаляет маркер.
        "marker.delete" DeleteMarker {
            marker: MarkerRef,
        }
        example { "marker": "marker:1" };

        /// Подписывает маркер. Пустое имя стирает подпись.
        "marker.rename" RenameMarker {
            marker: MarkerRef,
            name: String,
        }
        refuses [MARKER_NAME_TOO_LONG]
        example { "marker": "marker:1", "name": "Припев" };
    }
}
