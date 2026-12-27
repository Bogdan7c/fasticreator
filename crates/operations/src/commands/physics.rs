//! Физика клипов: тела, силы, вещества и связи.
use super::operations;
use crate::wire::{
    clips::NewClip,
    ids::{ClipRef, MediaRef},
    keys::KnobTake,
    knobs::KnobValues,
    physics::{ForceKind, Held, JointKind, MatterKind, Physics},
    time::{ClipMoment, Moment},
    tracking::LineEnd,
};

operations! {
    /// Правки физики.
    PhysicsOperation {
        /// Включает физику клипа: он падает, толкается или держит других.
        "physics.add" Add {
            clip: ClipRef,
            #[serde(default)]
            physics: Box<Physics>,
        }
        refuses [CLIP_NOT_FOUND, KNOB_UNKNOWN, KNOB_VALUE_WRONG, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:5", "physics": { "values": { "acts": "solid" } } };

        /// Выключает физику клипа.
        "physics.remove" Remove {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:15" };

        /// Ставит названные ручки физики.
        "physics.set" SetValues {
            clip: ClipRef,
            values: KnobValues,
        }
        refuses [CLIP_NOT_FOUND, KNOB_NOT_ANIMATED, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:15", "values": { "bounce": 70.0 } };

        /// Меняет вид силы: ветер становится вихрем.
        "physics.set_force" SetForce {
            clip: ClipRef,
            kind: ForceKind,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:11", "kind": "vortex" };

        /// Меняет вещество: вода становится песком.
        "physics.set_matter" SetMatter {
            clip: ClipRef,
            kind: MatterKind,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:10", "kind": "sand" };

        /// Чью форму берёт вещество или кого наполняет. `null` — ничью.
        "physics.set_matter_object" SetMatterObject {
            clip: ClipRef,
            object: Option<ClipRef>,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:10", "object": "clip:6" };

        /// Меняет вид связи: шарнир становится мотором.
        "physics.set_joint" SetJoint {
            clip: ClipRef,
            kind: JointKind,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:16", "kind": "motor" };

        /// Цепляет конец линии за клип там, где его видно. `null` — отпустить.
        "physics.grip" Grip {
            clip: ClipRef,
            end: LineEnd,
            held: Option<Held>,
            seen_at: Moment,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example {
            "clip": "clip:24", "end": "start",
            "held": { "clip": "clip:6", "place": { "x": 0.0, "y": 0.0 } }, "seen_at": "1s"
        };

        /// Что скрепляет шарнир. Не названо — то, что под ним.
        "physics.fasten" Fasten {
            clip: ClipRef,
            held: [Option<ClipRef>; 2],
            seen_at: Moment,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:16", "held": ["clip:6", null], "seen_at": "1s" };

        /// Вписывает клип в список тех, с кем сталкиваться, или вычёркивает его.
        "physics.toggle_name" ToggleName {
            clip: ClipRef,
            other: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:15", "other": "clip:6" };

        /// Что звучит при ударе. `null` — ничего.
        "physics.set_sound" SetSound {
            clip: ClipRef,
            sound: Option<MediaRef>,
        }
        refuses [CLIP_NOT_FOUND, MEDIA_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:15", "sound": "media:2" };

        /// Что вылетает от ударов: клип с частицами. `null` — ничего.
        "physics.set_release" SetRelease {
            clip: ClipRef,
            particles: Option<Box<NewClip>>,
        }
        refuses [RANGE_EMPTY, TIME_NEGATIVE]
        creates [Clip, Track]
        example { "clip": "clip:15", "particles": {
            "content": { "particles": { "preset": "sparks" } },
            "timeline": { "start": "0s", "end": "5s" }
        } };

        /// Кладёт падение ключами: дальше его правят руками.
        "physics.turn_into_keys" TurnIntoKeys {
            clip: ClipRef,
            /// С какого момента клипа.
            from: ClipMoment,
            /// Какими были ручки на каждом кадре.
            takes: Vec<KnobTake>,
        }
        refuses [CLIP_NOT_FOUND, KNOB_UNKNOWN, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:15", "from": "0s", "takes": [{ "knob": "position", "samples": [
            { "at": "0s", "value": { "vector": [0.0, 0.0] } }, { "at": "1s", "value": { "vector": [0.0, 200.0] } }
        ] }] };

        /// Убирает ключи падения: клип снова падает сам.
        "physics.return_from_keys" ReturnFromKeys {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, PHYSICS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:17" };
    }
}
