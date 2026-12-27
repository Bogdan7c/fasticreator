//! Булавки, копии и частицы.
use super::operations;
use crate::wire::{
    amounts::{ClipPoint, ClipPoints},
    ids::{ClipRef, ForceRef, MediaRef, PinRef, ZoneRef},
    knobs::KnobValues,
    physics::{Copies, ForcePush, MeetingKind},
    time::Moment,
};

operations! {
    /// Правки булавок, копий и частиц.
    RepeatOperation {
        /// Прикалывает картинку клипа в точке: дальше её тянут за эту булавку.
        "pin.add" AddPin {
            clip: ClipRef,
            /// Где картинку видно в момент `at`.
            place: ClipPoint,
            at: Moment,
        }
        refuses [CLIP_NOT_FOUND, PIN_REJECTED, TRACK_LOCKED]
        creates [Pin]
        example { "clip": "clip:1", "place": { "x": 50.0, "y": 20.0 }, "at": "1s" };

        /// Вынимает булавку.
        "pin.remove" RemovePin {
            pin: PinRef,
        }
        refuses [CLIP_NOT_FOUND, PIN_NOT_FOUND, TRACK_LOCKED]
        example { "pin": "pin:6/1" };

        /// Ставит названные ручки булавок клипа.
        "pin.set" SetPins {
            clip: ClipRef,
            values: KnobValues,
        }
        refuses [CLIP_NOT_FOUND, KNOB_NOT_ANIMATED, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:6", "values": { "pin-1": { "vector": [30.0, 0.0] } } };

        /// Вынимает все булавки.
        "pin.clear" ClearPins {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, PIN_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:6" };

        /// Повторяет клип много раз.
        "copies.add" AddCopies {
            clip: ClipRef,
            #[serde(default)]
            copies: Box<Copies>,
        }
        refuses [CLIP_NOT_FOUND, COPIES_REJECTED, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:5", "copies": { "values": { "count": 5.0 } } };

        /// Убирает копии: клип снова один.
        "copies.remove" RemoveCopies {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:6" };

        /// Ставит копии по фигуре другого клипа.
        "copies.set_guide" GuideCopies {
            clip: ClipRef,
            guide: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, COPIES_GUIDE_REJECTED, COPIES_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:6", "guide": "clip:7" };

        /// Добавляет зону, внутри которой копии выглядят иначе.
        "copies.add_zone" AddZone {
            clip: ClipRef,
            place: ClipPoint,
            radius: ClipPoints,
        }
        refuses [CLIP_NOT_FOUND, COPIES_REJECTED, COPIES_TOO_MANY_ZONES, TRACK_LOCKED]

        creates [Zone]
        example { "clip": "clip:6", "place": { "x": 100.0, "y": 0.0 }, "radius": 200.0 };

        /// Убирает зону.
        "copies.remove_zone" RemoveZone {
            zone: ZoneRef,
        }
        refuses [CLIP_NOT_FOUND, TRACK_LOCKED, ZONE_NOT_FOUND]
        example { "zone": "zone:6/1" };

        /// Ставит названные ручки копий.
        "copies.set" SetCopies {
            clip: ClipRef,
            values: KnobValues,
        }
        refuses [CLIP_NOT_FOUND, KNOB_NOT_ANIMATED, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:6", "values": { "count": 12.0 } };

        /// Ставит названные ручки частиц.
        "particles.set" SetParticles {
            clip: ClipRef,
            values: KnobValues,
        }
        refuses [CLIP_NOT_FOUND, KNOB_NOT_ANIMATED, KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:8", "values": { "speed": 300.0 } };

        /// Частицы летят с этого клипа.
        "particles.set_source" SourceParticles {
            clip: ClipRef,
            source: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, PARTICLES_ABSENT, PARTICLES_CLIP_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:8", "source": "clip:6" };

        /// Частицы встречаются с этим клипом. `null` — больше ни с кем.
        "particles.set_meeting" MeetParticles {
            clip: ClipRef,
            way: MeetingKind,
            object: Option<ClipRef>,
        }
        refuses [CLIP_NOT_FOUND, PARTICLES_ABSENT, PARTICLES_CLIP_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:8", "way": "lands_on", "object": "clip:6" };

        /// Каждая частица — картинка этого файла.
        "particles.use_media" PictureParticles {
            clip: ClipRef,
            media: MediaRef,
        }
        refuses [CLIP_NOT_FOUND, MEDIA_NOT_FOUND, PARTICLES_ABSENT, PARTICLES_CLIP_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:8", "media": "media:3" };

        /// Каждая частица — картинка этого клипа.
        "particles.use_clip" ClipParticles {
            clip: ClipRef,
            picture: ClipRef,
        }
        refuses [CLIP_NOT_FOUND, PARTICLES_ABSENT, PARTICLES_CLIP_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:8", "picture": "clip:6" };

        /// Добавляет частицам силу: она тянет, крутит или дует.
        "particles.add_force" AddParticleForce {
            clip: ClipRef,
            push: ForcePush,
            place: ClipPoint,
            radius: ClipPoints,
        }
        refuses [CLIP_NOT_FOUND, PARTICLES_ABSENT, PARTICLES_TOO_MANY_FORCES, TRACK_LOCKED]

        creates [Force]
        example { "clip": "clip:8", "push": "vortex", "place": { "x": 0.0, "y": 0.0 }, "radius": 300.0 };

        /// Убирает силу частиц.
        "particles.remove_force" RemoveParticleForce {
            force: ForceRef,
        }
        refuses [CLIP_NOT_FOUND, FORCE_NOT_FOUND, TRACK_LOCKED]
        example { "force": "force:8/1" };
    }
}
