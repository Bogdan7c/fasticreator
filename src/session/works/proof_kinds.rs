//! Виды входа, которых в монтаже проверки обычно нет. Имена — поля файла проекта без номеров.
//!
//! Служба называет их сама, в [`Stage::of`](super::proof::Stage::of): чего в монтаже нет, того проверка не сменит, и забытый вход остался бы незамеченным. Прежде чем назвать
//! группу, спроси себя, читает ли служба хоть что-нибудь из неё. Читает — этому место в монтаже.

/// Как выглядит картинка.
pub const PICTURE: &[&str] = &[
    "formats",
    "luts",
    "objects",
    "safe_zone",
    "settings/material_frame",
    "settings/motion_blur",
    "settings/preview_quality",
    "sources/color_profile",
    "sources/corrections",
    "sources/frame_rate",
    "sources/frame_size",
    "tracks/clips/animation",
    "tracks/clips/follow",
    "tracks/clips/formats",
    "tracks/clips/masks",
    "tracks/clips/matte",
    "tracks/clips/motions",
    "tracks/clips/outside",
    "tracks/clips/path",
    "tracks/clips/path_link",
    "tracks/clips/path_repeat",
    "tracks/clips/pins",
    "tracks/clips/repaint",
    "tracks/clips/silhouette",
    "tracks/clips/speed_rendering",
    "tracks/clips/steadiness",
    "tracks/clips/style/blend_mode",
    "tracks/clips/style/detail",
    "tracks/clips/style/pivot",
    "tracks/clips/text_presentation",
];

/// Ноты и то, что их играет.
pub const NOTES: &[&str] = &[
    "instruments",
    "music/meters/from_bar",
    "music/tempos/from_beat",
    "patterns",
];

/// Что при монтаже есть, но ничего в нём не меняет.
pub const BESIDE_THE_FILM: &[&str] = &["markers", "next_number"];

/// Каким файл источника застали впервые: пишут это, только когда его с тех пор подменили.
pub const SWAPPED_FILE: &[&str] = &["sources/first_content"];

/// Как клипы собраны и что на них надето.
pub const DRESSED_CLIPS: &[&str] = &[
    "compounds",
    "effects",
    "tables",
    "tracks/clips/belongs_to",
    "tracks/clips/beside",
    "tracks/clips/effect_folders",
    "tracks/clips/effects",
    "tracks/clips/fades",
    "tracks/clips/keyframes",
    "tracks/clips/link",
    "tracks/clips/speed_points",
    "tracks/effects",
    "transitions",
];

/// Поправки к расслышанной речи.
pub const SPEECH: &[&str] = &["speech_fixes"];

/// Ответы других служб о файлах монтажа: [`Stage::answers`](super::proof::Stage::answers).
pub const ANSWERS: &str = "answers";
