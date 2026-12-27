//! Маски, отслеженные предметы и привязки к ним.
use super::operations;
use crate::wire::{
    amounts::Area,
    ids::{ClipRef, MaskRef, ObjectRef},
    is_default,
    masks::{Contour, ContourEdit, MaskObject, MaskOwner, MaskSettings, MaskTemplate, MaskValues},
    time::{ClipMoment, Moment, SourceMoment},
    tracking::{FitEdit, Follow, Follower, Laying, LineEnd, ObjectPath, ObjectSpec, WhenHidden},
};

operations! {
    /// Правки масок и слежения.
    MaskOperation {
        /// Ставит маску клипу, его силуэту или эффекту.
        "mask.add" Add {
            clip: ClipRef,
            owner: MaskOwner,
            mask: MaskTemplate,
        }
        refuses [CLIP_NOT_FOUND, KNOB_UNKNOWN, MASK_NEEDS_PICTURE, TRACK_LOCKED]
        creates [Mask]
        example { "clip": "clip:1", "owner": "clip", "mask": { "shape": "ellipse", "values": { "feather": 20.0 } } };

        /// Убирает маску.
        "mask.remove" Remove {
            clip: ClipRef,
            mask: MaskRef,
        }
        refuses [CLIP_NOT_FOUND, MASK_NEEDS_PICTURE, MASK_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "mask": "mask:1" };

        /// Меняет выключатели маски: включена ли она, складывается или вычитается, к чему приклеена.
        "mask.set_settings" SetSettings {
            clip: ClipRef,
            mask: MaskRef,
            settings: MaskSettings,
            /// При смене привязки маска остаётся там, где её видят в этот момент.
            seen_at: Moment,
        }
        refuses [CLIP_NOT_FOUND, MASK_NEEDS_PICTURE, MASK_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "mask": "mask:1", "settings": { "inverted": true }, "seen_at": "1s" };

        /// Ставит названные ручки маски.
        "mask.set" SetValues {
            clip: ClipRef,
            mask: MaskRef,
            values: MaskValues,
        }
        refuses [CLIP_NOT_FOUND, KNOB_UNKNOWN, MASK_NEEDS_PICTURE, MASK_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "mask": "mask:1", "values": { "feather": 40.0 } };

        /// Меняет форму контура с тем же числом точек.
        "mask.reshape" Reshape {
            clip: ClipRef,
            mask: MaskRef,
            /// Ключ, который получает новую форму. Не назван — форма не анимирована и меняется целиком.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            key: Option<ClipMoment>,
            contour: Contour,
        }
        refuses [CLIP_NOT_FOUND, KNOB_NOT_ANIMATED, MASK_NEEDS_PICTURE, MASK_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "mask": "mask:1", "contour": [
            { "at": { "x": -120.0, "y": -80.0 } }, { "at": { "x": 120.0, "y": -80.0 } }, { "at": { "x": 0.0, "y": 90.0 } }
        ] };

        /// Добавляет точку контура или убирает её. Действует на все позы сразу.
        "mask.edit_points" EditPoints {
            clip: ClipRef,
            mask: MaskRef,
            edit: ContourEdit,
        }
        refuses [CLIP_NOT_FOUND, MASK_NEEDS_PICTURE, MASK_NOT_FOUND, MASK_SHAPE_WRONG, TRACK_LOCKED]

        example { "clip": "clip:1", "mask": "mask:1", "edit": { "insert": { "side": 0, "share": 0.5 } } };

        /// Маска едет за предметом. `null` — стоит сама.
        "mask.follow" Follow {
            clip: ClipRef,
            mask: MaskRef,
            follow: Option<Follow>,
            /// Отпущенная маска остаётся там, где её видят в этот момент.
            seen_at: Moment,
        }
        refuses [
            CLIP_NOT_FOUND, MASK_NEEDS_PICTURE, MASK_NOT_FOUND, MASK_SHAPE_WRONG, TRACK_LOCKED,
            TRACKED_OBJECT_NOT_FOUND,
        ]

        example { "clip": "clip:1", "mask": "mask:1", "seen_at": "1s", "follow": {
            "object": "tracked_object:1",
            "home": { "place": { "x": 0.0, "y": 0.0 }, "scale": 1.0, "rotation": 0.0 },
            "home_corners": [
                { "x": -0.1, "y": -0.1 }, { "x": 0.1, "y": -0.1 }, { "x": 0.1, "y": 0.1 }, { "x": -0.1, "y": 0.1 }
            ],
            "smoothing": 0.0
        } };

        /// Показывает вырезанный предмет иначе или просит другой край.
        "mask.show_object" ShowObject {
            clip: ClipRef,
            mask: MaskRef,
            object: MaskObject,
        }
        refuses [CLIP_NOT_FOUND, MASK_NEEDS_PICTURE, MASK_NOT_FOUND, MASK_SHAPE_WRONG, TRACK_LOCKED]
        example { "clip": "clip:1", "mask": "mask:2", "object": {
            "shown_at": "1s", "clues": [{ "at": [0.5, 0.4], "side": "object" }], "edge": "hair"
        } };

        /// Заводит отслеженный предмет, а вместе с ним, если велено, привязывает то, ради чего его отслеживали.
        "tracking.add" AddObject {
            object: Box<ObjectSpec>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            attach: Option<Follower>,
            /// Момент, в который привязанное не сдвинется.
            at: Moment,
            /// Что положить на поверхность предмета. Не названо — привязанное остаётся там, где стояло.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            lay: Option<Area>,
            #[serde(default, skip_serializing_if = "is_default")]
            when_hidden: WhenHidden,
        }
        refuses [CLIP_NOT_FOUND, FOLLOW_REJECTED, MEDIA_NOT_FOUND]
        creates [TrackedObject]
        example { "at": "1s", "attach": { "clip": "clip:5" }, "object": {
            "name": "Машина", "source": "media:1", "drawn_at": "1s",
            "outline": { "center": { "x": 0.0, "y": 0.0 }, "size": { "x": 0.2, "y": 0.1 }, "rotation": 0.0 },
            "path": [{
                "from": "1s",
                "pose": { "place": { "x": 0.0, "y": 0.0 }, "scale": 1.0, "rotation": 0.0 },
                "surface": [
                    { "x": -0.1, "y": -0.05 }, { "x": 0.1, "y": -0.05 }, { "x": 0.1, "y": 0.05 }, { "x": -0.1, "y": 0.05 }
                ],
                "is_surface_sure": true, "trust": "sure"
            }]
        } };

        /// Кладёт клип внутрь поверхности, за которой он едет, или растягивает по её углам.
        "tracking.lay" Lay {
            clip: ClipRef,
            laying: Laying,
            /// Рамка клипа в его точках.
            area: Area,
            /// Момент, в который предмет виден.
            at: Moment,
        }
        refuses [CLIP_NOT_FOUND, FOLLOW_REJECTED, TRACK_LOCKED]
        example {
            "clip": "clip:18", "laying": "fill", "at": "1s",
            "area": { "center": { "x": 0.0, "y": 0.0 }, "size": { "x": 300.0, "y": 100.0 } }
        };

        /// Чинит или досчитывает путь предмета. Отсчёт у него прежний — от первой рамки.
        "tracking.mend" Mend {
            object: ObjectRef,
            path: ObjectPath,
            /// Кадр файла, на котором человек поправил рамку. Не назван — путь просто продолжили.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            checked: Option<SourceMoment>,
        }
        refuses [TRACKED_OBJECT_NOT_FOUND]
        example { "object": "tracked_object:1", "checked": "1s", "path": [{
            "from": "1s",
            "pose": { "place": { "x": 0.01, "y": 0.0 }, "scale": 1.0, "rotation": 0.0 },
            "surface": [
                { "x": -0.09, "y": -0.05 }, { "x": 0.11, "y": -0.05 }, { "x": 0.11, "y": 0.05 }, { "x": -0.09, "y": 0.05 }
            ],
            "is_surface_sure": true, "trust": "sure"
        }] };

        /// Правит углы плоской поверхности предмета.
        "tracking.edit_surface" EditSurface {
            object: ObjectRef,
            edit: FitEdit,
        }
        refuses [TRACKED_OBJECT_NOT_FOUND]
        example { "object": "tracked_object:1", "edit": { "put": { "at": "1s", "corners": [
            { "x": -0.1, "y": -0.04 }, { "x": 0.1, "y": -0.05 }, { "x": 0.1, "y": 0.05 }, { "x": -0.1, "y": 0.05 }
        ] } } };

        /// Переименовывает предмет.
        "tracking.rename" RenameObject {
            object: ObjectRef,
            name: String,
        }
        refuses [TRACKED_OBJECT_NOT_FOUND]
        example { "object": "tracked_object:1", "name": "Машина" };

        /// Убирает предмет. Привязанное остаётся там, где стоит по своим ручкам.
        "tracking.remove" RemoveObject {
            object: ObjectRef,
        }
        refuses [TRACKED_OBJECT_NOT_FOUND]
        example { "object": "tracked_object:1" };

        /// Клип едет за предметом. `null` — стоит сам.
        "tracking.follow" FollowObject {
            clip: ClipRef,
            follow: Option<Follow>,
            /// Отпущенный клип остаётся там, где его видят в этот момент.
            seen_at: Moment,
        }
        refuses [CLIP_NOT_FOUND, FOLLOW_REJECTED, TRACK_LOCKED, TRACKED_OBJECT_NOT_FOUND]
        example { "clip": "clip:5", "seen_at": "1s", "follow": {
            "object": "tracked_object:1",
            "home": { "place": { "x": 0.0, "y": 0.0 }, "scale": 1.0, "rotation": 0.0 },
            "home_corners": [
                { "x": -0.1, "y": -0.1 }, { "x": 0.1, "y": -0.1 }, { "x": 0.1, "y": 0.1 }, { "x": -0.1, "y": 0.1 }
            ],
            "smoothing": 20.0
        } };

        /// Конец линии едет за предметом. `null` — стоит сам.
        "tracking.hold_line_end" HoldEnd {
            clip: ClipRef,
            end: LineEnd,
            follow: Option<Follow>,
            /// Отпущенный конец остаётся там, где его видят в этот момент.
            seen_at: Moment,
        }
        refuses [CLIP_NOT_FOUND, CLIP_NOT_SHAPE, FOLLOW_REJECTED, TRACK_LOCKED, TRACKED_OBJECT_NOT_FOUND]
        example { "clip": "clip:7", "end": "finish", "seen_at": "1s", "follow": {
            "object": "tracked_object:1",
            "home": { "place": { "x": 0.0, "y": 0.0 }, "scale": 1.0, "rotation": 0.0 },
            "home_corners": [
                { "x": -0.1, "y": -0.1 }, { "x": 0.1, "y": -0.1 }, { "x": 0.1, "y": 0.1 }, { "x": -0.1, "y": 0.1 }
            ],
            "smoothing": 0.0
        } };
    }
}
