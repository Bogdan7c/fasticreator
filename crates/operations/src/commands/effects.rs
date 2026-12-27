//! Эффекты клипов, папки правок, общие правки и свой код.
use super::operations;
use crate::wire::{
    clips::ClipPlace,
    effects::{
        Effect, EffectCode, EffectName, EffectPlacement, FolderContent, FolderOrder, LutInput,
        ShareTarget,
    },
    ids::{ClipRef, EffectRef, FolderRef},
    is_default,
    knobs::KnobValues,
    time::Span,
};

operations! {
    /// Правки эффектов.
    EffectOperation {
        /// Кладёт на клип эффект: из каталога, со своим кодом или таблицу цвета.
        "effect.add" Add {
            clip: ClipRef,
            kind: Effect,
            /// Не названо — последним, вне папок.
            #[serde(default, skip_serializing_if = "is_default")]
            place: EffectPlacement,
        }
        refuses [
            CLIP_NOT_FOUND, EFFECT_UNKNOWN, EFFECT_UNSUPPORTED, KNOB_UNKNOWN, KNOB_VALUE_WRONG, LUT_BROKEN,
            LUT_UNKNOWN, TRACK_LOCKED,
        ]

        creates [Effect]
        example { "clip": "clip:1", "kind": { "named": { "name": "gaussian_blur", "values": { "radius": 40.0 } } } };

        /// Кладёт эффект отдельным слоем: он меняет всё, что лежит под ним.
        "effect.add_layer" AddLayer {
            kind: Effect,
            range: Span,
            place: ClipPlace,
        }
        refuses [
            EFFECT_UNKNOWN, EFFECT_UNSUPPORTED, LAYER_ON_MAIN_TRACK, LUT_BROKEN, LUT_UNKNOWN, RANGE_EMPTY,
            TIME_NEGATIVE, TRACK_NOT_FOUND,
        ]

        creates [Clip, Effect, Track]
        example {
            "kind": { "named": { "name": "gaussian_blur" } },
            "range": { "start": "1s", "end": "3s" },
            "place": { "new_track": { "above": "track:2" } }
        };

        /// Включает или выключает эффект. Ручки остаются.
        "effect.set_enabled" SetEnabled {
            clip: ClipRef,
            effect: EffectRef,
            enabled: bool,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "effect": "effect:1", "enabled": false };

        /// Даёт правке своё имя. `null` возвращает имя эффекта.
        "effect.rename" Rename {
            clip: ClipRef,
            effect: EffectRef,
            name: Option<EffectName>,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, NAME_EMPTY, TRACK_LOCKED]
        example { "clip": "clip:1", "effect": "effect:1", "name": "Кожа" };

        /// Ставит названные ручки эффекта. Остальные остаются.
        "effect.set" SetKnobs {
            clip: ClipRef,
            effect: EffectRef,
            values: KnobValues,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_KNOB_NOT_FOUND, EFFECT_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "effect": "effect:1", "values": { "radius": 25.0 } };

        /// Говорит таблице цвета, что ей подают на вход.
        "effect.set_lut_input" SetLutInput {
            clip: ClipRef,
            effect: EffectRef,
            input: LutInput,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, LUT_EXPECTED, TRACK_LOCKED]

        example { "clip": "clip:1", "effect": "effect:2", "input": "s_log3" };

        /// Ставит вместо эффекта другой или этот же, но со всеми ручками сразу. Ключи и маски остаются.
        "effect.replace" Replace {
            clip: ClipRef,
            effect: EffectRef,
            kind: Effect,
        }
        refuses [
            CLIP_NOT_FOUND, EFFECT_NOT_FOUND, EFFECT_UNKNOWN, EFFECT_UNSUPPORTED, LUT_BROKEN, LUT_UNKNOWN,
            TRACK_LOCKED,
        ]

        example { "clip": "clip:1", "effect": "effect:1", "kind": { "named": { "name": "vignette" } } };

        /// Меняет код эффекта. Его ручки, ключи и маски остаются.
        "effect.set_code" SetCode {
            clip: ClipRef,
            effect: EffectRef,
            code: EffectCode,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_CODE_BROKEN, EFFECT_NOT_FOUND, EFFECT_UNSUPPORTED, TRACK_LOCKED]
        example { "clip": "clip:1", "effect": "effect:1", "code": {
            "description": "format_version = 1\nid = \"flat_red\"\nname = \"Flat red\"\nabout = \"One color\"\ncategory = \"Light\"\ntags = []\n\n[[pass]]\nshader = \"main.wgsl\"\n",
            "shaders": { "main.wgsl": "fn effect(at: vec2f) -> vec4f {\n    return vec4f(1.0, 0.0, 0.0, 1.0);\n}\n" }
        } };

        /// Переводит на этот код все эффекты проекта с таким же именем.
        "effect.update_everywhere" UpdateEverywhere {
            code: EffectCode,
        }
        refuses [EFFECT_CODE_BROKEN]
        example { "code": {
            "description": "format_version = 1\nid = \"flat_red\"\nname = \"Flat red\"\nabout = \"One color\"\ncategory = \"Light\"\ntags = []\n\n[[pass]]\nshader = \"main.wgsl\"\n",
            "shaders": { "main.wgsl": "fn effect(at: vec2f) -> vec4f {\n    return vec4f(1.0, 0.0, 0.0, 1.0);\n}\n" }
        } };

        /// Убирает эффект с клипа.
        "effect.remove" Remove {
            clip: ClipRef,
            effect: EffectRef,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "effect": "effect:1" };

        /// Ставит эффект на другое место стопки. Место названо соседом.
        "effect.move" Move {
            clip: ClipRef,
            effect: EffectRef,
            place: EffectPlacement,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, EFFECT_PLACE_NOT_FOUND, TRACK_LOCKED]

        example { "clip": "clip:1", "effect": "effect:2", "place": "first" };

        /// Делает правку общей для нескольких клипов или для всех клипов файла.
        "effect.share" Share {
            clip: ClipRef,
            effect: EffectRef,
            with: ShareTarget,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, TRACK_LOCKED]
        creates [SharedEffect]
        example { "clip": "clip:1", "effect": "effect:1", "with": { "clips": ["clip:3"] } };

        /// Кладёт одну общую правку сразу на несколько клипов.
        "effect.add_shared" AddShared {
            clips: Vec<ClipRef>,
            kind: Effect,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_UNKNOWN, EFFECT_UNSUPPORTED, LUT_BROKEN, LUT_UNKNOWN, TRACK_LOCKED]

        creates [Effect, SharedEffect]
        example { "clips": ["clip:1", "clip:3"], "kind": { "named": { "name": "vignette" } } };

        /// Оставляет правку на клипе, но больше ни с кем не делит.
        "effect.detach" Detach {
            clip: ClipRef,
            effect: EffectRef,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:2", "effect": "effect:5" };

        /// Убирает общую правку со всех клипов и у файла.
        "effect.remove_shared" RemoveShared {
            clip: ClipRef,
            effect: EffectRef,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:2", "effect": "effect:5" };

        /// Заводит папку правок с первой правкой внутри.
        "effect_folder.add" AddFolder {
            clip: ClipRef,
            content: FolderContent,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_NOT_FOUND, TRACK_LOCKED]
        creates [EffectFolder, Effect]
        example { "clip": "clip:1", "content": { "existing": "effect:1" } };

        /// Переименовывает папку.
        "effect_folder.rename" RenameFolder {
            clip: ClipRef,
            folder: FolderRef,
            name: EffectName,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_FOLDER_NOT_FOUND, NAME_EMPTY, TRACK_LOCKED]
        example { "clip": "clip:1", "folder": "effect_folder:1", "name": "Лицо" };

        /// Включает или выключает папку целиком.
        "effect_folder.set_enabled" SwitchFolder {
            clip: ClipRef,
            folder: FolderRef,
            enabled: bool,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_FOLDER_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "folder": "effect_folder:1", "enabled": false };

        /// Как правки папки видят картинку: по очереди или каждая исходную.
        "effect_folder.set_order" OrderFolder {
            clip: ClipRef,
            folder: FolderRef,
            order: FolderOrder,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_UNSUPPORTED, EFFECT_FOLDER_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "folder": "effect_folder:1", "order": "side_by_side" };

        /// Переставляет папку.
        "effect_folder.move" MoveFolder {
            clip: ClipRef,
            folder: FolderRef,
            place: EffectPlacement,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_FOLDER_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "folder": "effect_folder:1", "place": "first" };

        /// Убирает папку, а правки оставляет на месте.
        "effect_folder.dissolve" DissolveFolder {
            clip: ClipRef,
            folder: FolderRef,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_FOLDER_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "folder": "effect_folder:1" };

        /// Убирает папку вместе с правками.
        "effect_folder.remove" RemoveFolder {
            clip: ClipRef,
            folder: FolderRef,
        }
        refuses [CLIP_NOT_FOUND, EFFECT_FOLDER_NOT_FOUND, TRACK_LOCKED]
        example { "clip": "clip:1", "folder": "effect_folder:1" };
    }
}
