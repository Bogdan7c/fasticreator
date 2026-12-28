//! Один клип: вид, движения, звук, скорость и его место в семье клипов.
use super::operations;
use crate::wire::{
    Suggested,
    amounts::FramePoint,
    care::{ClipBlur, ClipEnds, Fades, Steadiness, VoiceCare},
    clips::{GapPolicy, LinkPolicy},
    fragment::Fragment,
    graphics::{Beside, FittedFrames, LineUp, Matte},
    ids::{ClipRef, MotionRef},
    is_default,
    keys::PlaceAxes,
    look::{Look, LookEdits},
    motions::{Edge, MotionKind},
    pace::{ClipPace, SpeedRendering},
    time::{Length, Moment},
};

operations! {
    /// Правки клипа.
    ClipOperation {
        /// Меняет названные свойства вида: место, размер, подрезку, прозрачность, громкость. Остальные остаются.
        "clip.set_look" SetLook {
            clip: ClipRef,
            look: LookEdits,
        }
        refuses [TRACK_LOCKED]
        example { "clip": "clip:1", "look": { "scale": 120.0, "opacity": 80.0, "blend": "multiply" } };

        /// Задаёт вид клипа целиком: неназванное встаёт как у нового клипа.
        "clip.replace_look" ReplaceLook {
            clip: ClipRef,
            look: Look,
        }
        refuses [TRACK_LOCKED]
        example { "clip": "clip:1", "look": { "position_x": 100.0 } };

        /// Включает клипы или выключает: выключенный остаётся на дорожке, но его не видно и не слышно.
        "clip.set_enabled" SetEnabled {
            clips: Vec<ClipRef>,
            enabled: bool,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [TRACK_LOCKED]
        example { "clips": ["clip:2"], "enabled": false };

        /// Пускает клипы назад или снова вперёд.
        "clip.set_reversed" SetReversed {
            clips: Vec<ClipRef>,
            reversed: bool,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [TRACK_LOCKED]
        example { "clips": ["clip:3"], "reversed": true };

        /// Плавное нарастание и затухание звука.
        "clip.set_fades" SetFades {
            clip: ClipRef,
            fades: Fades,
        }
        refuses [MOTION_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:4", "fades": { "fade_in": "0.5s", "fade_out": "1s" } };

        /// Решает, держатся ли ключи появления и ухода за края клипа.
        "clip.set_ends" SetEnds {
            clip: ClipRef,
            ends: ClipEnds,
        }
        refuses [TRACK_LOCKED]
        example { "clip": "clip:1", "ends": "auto" };

        /// Смазаны ли клипы, когда движутся по кадру.
        "clip.set_blur" SetBlur {
            clips: Vec<ClipRef>,
            blur: ClipBlur,
        }
        refuses [TRACK_LOCKED]
        example { "clips": ["clip:1"], "blur": { "own": 270 } };

        /// Насколько ровным и чистым сделать голос.
        "clip.set_voice_care" SetVoiceCare {
            clip: ClipRef,
            care: VoiceCare,
        }
        refuses [TRACK_LOCKED, TRACK_WRONG_KIND]
        example { "clip": "clip:4", "care": { "evenness": 60.0, "cleaning": 30.0 } };

        /// Как убирать тряску камеры. `null` — показать клип как снят.
        "clip.set_steadiness" SetSteadiness {
            clip: ClipRef,
            steadiness: Option<Steadiness>,
        }
        refuses [TRACK_LOCKED, TRACK_WRONG_KIND]
        example { "clip": "clip:1", "steadiness": { "mode": "smooth", "strength": 40.0, "most_zoom": 10.0 } };

        /// Задаёт ход клипов по материалу: одну скорость или кривую. Картинку и её звук называют вместе, иначе они
        /// разойдутся.
        "clip.set_speeds" SetSpeeds {
            paces: Vec<ClipPace>,
            /// Подъедут ли следующие клипы, если эти стали короче.
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            gap: GapPolicy,
            #[serde(default, skip_serializing_if = "is_default")]
            #[schemars(skip_serializing_if = "crate::wire::always_named")]
            links: LinkPolicy,
        }
        refuses [CLIP_TOO_SHORT, SPOT_TAKEN, TRACK_LOCKED]
        example { "paces": [{ "clip": "clip:3", "speed": { "speed": "2" } }] };

        /// Как показывать и озвучивать клип, у которого скорость не обычная.
        "clip.set_speed_rendering" SetSpeedRendering {
            clip: ClipRef,
            rendering: SpeedRendering,
        }
        refuses [TRACK_LOCKED]
        example { "clip": "clip:3", "rendering": { "pitch": "follow_speed", "frames": "blend" } };

        /// Переносит на клипы вид, эффекты и ключи скопированного клипа.
        "clip.paste_attributes" PasteAttributes {
            fragment: Fragment,
            clips: Vec<ClipRef>,
        }
        refuses [TRACK_LOCKED]
        creates [Effect, Mask, Motion]
        example { "fragment": { "copy_of": ["clip:1"] }, "clips": ["clip:3"] };

        /// Переносит на клипы только правки картинки скопированного клипа.
        "clip.paste_effects" PasteEffects {
            fragment: Fragment,
            clips: Vec<ClipRef>,
        }
        refuses [CLIPBOARD_NO_EFFECTS, TRACK_LOCKED]
        creates [Effect, Mask]
        example { "fragment": { "copy_of": ["clip:1"] }, "clips": ["clip:3"] };

        /// Собирает место клипа в одну ручку или разводит на две.
        "clip.set_place_axes" SetPlaceAxes {
            clip: ClipRef,
            axes: PlaceAxes,
        }
        refuses [TRACK_LOCKED]
        example { "clip": "clip:1", "axes": "apart" };

        /// Переносит точку, вокруг которой клип растёт и вертится. Картинка в момент `seen_at` не двигается.
        "clip.set_pivot" SetPivot {
            clip: ClipRef,
            /// От середины клипа.
            pivot: FramePoint,
            seen_at: Moment,
        }
        refuses [TRACK_LOCKED]
        example { "clip": "clip:1", "pivot": { "x": 100.0, "y": 50.0 }, "seen_at": "1s" };

        /// Содержимое клипа переехало внутри него на `by`, а на экране должно остаться, где было. Ставят сразу за
        /// правкой, которая его сдвинула.
        "clip.hold_in_place" HoldInPlace {
            clip: ClipRef,
            /// Не назван — насколько буквы или фигуру сдвинула предыдущая команда пакета.
            #[serde(default, skip_serializing_if = "Suggested::is_unnamed")]
            by: Suggested<FramePoint>,
        }
        refuses [MEASURE_UNKNOWN, TRACK_LOCKED]
        example { "clip": "clip:6", "by": { "x": 10.0, "y": 0.0 } };

        /// Добавляет движение: появление, уход или то, что идёт всё время.
        "motion.add" AddMotion {
            clip: ClipRef,
            motion: MotionKind,
        }
        refuses [MOTION_REJECTED, TIE_CIRCLE, TRACK_LOCKED]
        creates [Motion]
        example { "clip": "clip:6", "motion": { "cycle": {
            "kind": "pulse", "unit": "whole", "strength": 50.0, "period": "1s"
        } } };

        /// Меняет движение на том же месте списка: другие ручки или другой вид.
        "motion.change" ChangeMotion {
            clip: ClipRef,
            motion: MotionRef,
            kind: MotionKind,
        }
        refuses [MOTION_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:5", "motion": "motion:1", "kind": { "travel": {
            "x": 1.0, "y": 0.0, "zoom": 2.0, "turn": 0.0
        } } };

        /// Включает или выключает движение.
        "motion.set_enabled" SwitchMotion {
            clip: ClipRef,
            motion: MotionRef,
            enabled: bool,
        }
        refuses [MOTION_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:5", "motion": "motion:1", "enabled": false };

        /// Убирает движение.
        "motion.remove" RemoveMotion {
            clip: ClipRef,
            motion: MotionRef,
        }
        refuses [MOTION_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:5", "motion": "motion:1" };

        /// Самое долгое движение у края занимает столько времени. Пустой край получает растворение, а растворение
        /// нулевой длины исчезает.
        "motion.stretch" StretchMotion {
            clip: ClipRef,
            edge: Edge,
            length: Length,
        }
        refuses [MOTION_REJECTED, TRACK_LOCKED]
        creates [Motion]
        example { "clip": "clip:1", "edge": "in", "length": "0.5s" };

        /// Ставит новый список движений вместо прежнего.
        "motion.replace_all" ReplaceMotions {
            clip: ClipRef,
            motions: Vec<MotionKind>,
        }
        refuses [MOTION_REJECTED, TIE_CIRCLE, TRACK_LOCKED]
        creates [Motion]
        example { "clip": "clip:5", "motions": [] };

        /// Отдаёт клип родителю: он едет, растёт и вертится вместе с ним. `null` — отпустить.
        "clip.set_parent" SetParent {
            clip: ClipRef,
            parent: Option<ClipRef>,
            /// Момент, в который на экране ничего не сдвинется.
            at: Moment,
        }
        refuses [PARENT_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:5", "parent": "clip:6", "at": "1s" };

        /// Ставит клип за соседом: сосед вырос — клип отодвинулся. `null` — отпустить там, где стоит.
        "clip.stand_beside" StandBeside {
            clip: ClipRef,
            beside: Option<Beside>,
            /// Момент, в который на экране ничего не сдвинется.
            at: Moment,
        }
        refuses [PARENT_REJECTED, TRACK_LOCKED]
        example {
            "clip": "clip:5",
            "beside": { "pieces": ["clip:6"], "side": "below", "gap": 20.0 },
            "at": "1s"
        };

        /// Выстраивает клипы в ряд или столбик.
        "clip.line_up" LineUp {
            clips: Vec<ClipRef>,
            way: LineUp,
            /// Момент, по которому меряют клипы.
            at: Moment,
        }
        refuses [PARENT_REJECTED, TRACK_LOCKED]
        example { "clips": ["clip:5", "clip:6"], "way": "column", "at": "1s" };

        /// Вырезает клип чужой картинкой. `null` — показать целиком.
        "clip.set_matte" SetMatte {
            clip: ClipRef,
            matte: Option<Matte>,
        }
        refuses [MATTE_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:1", "matte": { "pieces": ["clip:6"], "reading": "shape" } };

        /// Какие титры облегает плашка. Пустой список — размер снова задаёт рука.
        "plate.wrap" WrapPlate {
            plate: ClipRef,
            titles: Vec<ClipRef>,
            /// Рамка плашки до правки и после. Не названа — программа снимет её сама в момент `at`.
            #[serde(default, skip_serializing_if = "Suggested::is_unnamed")]
            frames: Suggested<FittedFrames>,
            /// Момент, в который меряли рамки.
            at: Moment,
        }
        refuses [CLIP_NOT_SHAPE, PARENT_REJECTED, TRACK_LOCKED]
        example {
            "plate": "clip:6",
            "titles": ["clip:5"],
            "frames": {
                "before": { "center": { "x": 0.0, "y": 0.0 }, "size": { "x": 400.0, "y": 200.0 } },
                "after": { "center": { "x": 0.0, "y": 0.0 }, "size": { "x": 600.0, "y": 150.0 } }
            },
            "at": "1s"
        };

        /// Собирает клипы в группу: она ведёт их вместе.
        "group.make" MakeGroup {
            clips: Vec<ClipRef>,
            /// Середина того, что у них видно в момент `at`. Не названа — программа найдёт её сама.
            #[serde(default, skip_serializing_if = "Suggested::is_unnamed")]
            middle: Suggested<FramePoint>,
            at: Moment,
        }
        refuses [GROUP_NOTHING_VISIBLE, TRACK_LOCKED]
        creates [Clip, Track]
        example { "clips": ["clip:5", "clip:6"], "middle": { "x": 0.0, "y": 0.0 }, "at": "1s" };

        /// Распускает группу. Её клипы остаются там, где их видят.
        "group.release" ReleaseGroup {
            group: ClipRef,
            at: Moment,
        }
        refuses [CLIP_NOT_GROUP, TRACK_LOCKED]
        example { "group": "clip:12", "at": "1s" };

        /// Прячет или показывает на таймлайне дорожки того, что внутри группы.
        "group.set_folded" FoldGroup {
            group: ClipRef,
            folded: bool,
        }
        refuses [CLIP_NOT_GROUP, TRACK_LOCKED]
        example { "group": "clip:12", "folded": true };
    }
}
