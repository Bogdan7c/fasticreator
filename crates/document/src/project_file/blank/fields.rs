//! Что из записи проекта попадает в строение: белый список. Поля, которого здесь нет, в строении не будет вовсе, поэтому забытое новое
//! поле ничего не выдаст, а решить о нём напомнит проверка.
//!
//! Проходит то, из чего видно, как монтаж собран: какие в нём записи, где они стоят, какие ручки повёрнуты. Нарисованное, снятое, сыгранное и
//! напечатанное не проходит и отсюда: на его месте стоит условное ([`stand_ins`](super::stand_ins)), а слова скрыты.

/// Запись и её поля, которые в строение попадают.
pub(super) const SHOWN: &[(&str, &[&str])] = &[
    ("FileEnvelope", &["format", "version", "project"]),
    (
        "ProjectFile",
        &[
            "next_number",
            "settings",
            "formats",
            "safe_zone",
            "sources",
            "tracks",
            "markers",
            "transitions",
            "compounds",
            "speech_fixes",
            "objects",
            "tables",
            "instruments",
            "patterns",
            "music",
            "luts",
            "effects",
        ],
    ),
    // Кадр, звук и форматы.
    (
        "SettingsFile",
        &[
            "frame_size",
            "material_frame",
            "frame_rate",
            "audio",
            "preview_quality",
            "keep_ends",
            "motion_blur",
        ],
    ),
    ("FrameSizeFile", &["width", "height"]),
    ("FrameRateFile", &["numerator", "denominator"]),
    (
        "AudioFile",
        &["sample_rate_hz", "channels", "master_db", "ceiling_db"],
    ),
    ("MotionBlurFile", &["enabled", "shutter", "samples"]),
    ("FormatFile", &["id", "name", "size", "zone"]),
    ("SafeZoneFile", &["name", "left", "top", "right", "bottom"]),
    // Материал.
    (
        "SourceFile",
        &[
            "id",
            "name",
            "kind",
            "streams",
            "duration_ticks",
            "frame_size",
            "frame_rate",
            "still",
            "color_profile",
            "corrections",
            "path",
            "content",
            "first_content",
        ],
    ),
    ("MediaStreamsFile", &["video", "audio"]),
    (
        "SpeechFixFile",
        &["source", "start_ticks", "end_ticks", "text"],
    ),
    // Дорожки и клипы. Под именем `TrackFile` лежит и контур рисунка (`closed` и `knots`): его здесь нет.
    (
        "TrackFile",
        &[
            "id",
            "kind",
            "name",
            "visible",
            "locked",
            "muted",
            "solo",
            "volume_db",
            "balance",
            "role",
            "ducking_db",
            "effects",
            "clips",
        ],
    ),
    (
        "ClipFile",
        &[
            "id",
            "name",
            "content",
            "text_presentation",
            "stream",
            "timeline",
            "source_start_ticks",
            "speed",
            "speed_points",
            "speed_rendering",
            "motion",
            "disabled",
            "fades",
            "motions",
            "voice_evenness",
            "voice_cleaning",
            "style",
            "animation",
            "path",
            "path_repeat",
            "path_link",
            "ends",
            "blur",
            "keyframes",
            "effects",
            "effect_folders",
            "masks",
            "silhouette",
            "follow",
            "belongs_to",
            "beside",
            "matte",
            "pins",
            "copies",
            "physics",
            "repaint",
            "outside",
            "content_ticks",
            "steadiness",
            "formats",
            "link",
        ],
    ),
    (
        "ClipContentFile",
        &[
            "kind",
            "source",
            "text",
            // Фигура.
            "shape",
            "values",
            "animation",
            // Что это деталь рисунка, видно, а какая она — нет: из самих записей не проходит ничего ([`OF_A_DRAWN_DETAIL`]).
            "drawing",
            "origin",
            "start_follow",
            "end_follow",
            "fits",
            // Группа и составной клип.
            "folded",
            "compound",
            // Частицы.
            "preset",
            "picture",
            "lands_on",
            "behind",
            "forces",
            "force_labels",
            "past",
            // Инструмент.
            "instrument",
            "plays",
            "resting",
        ],
    ),
    ("RangeFile", &["start_ticks", "end_ticks"]),
    ("RationalFile", &["numerator", "denominator"]),
    (
        "SpeedPointFile",
        &[
            "at_ticks",
            "speed",
            "ramp_before_ticks",
            "ramp_after_ticks",
            "easing",
        ],
    ),
    ("SpeedRenderingFile", &["pitch_follows_speed", "frames"]),
    ("FadesFile", &["in_ticks", "out_ticks"]),
    ("ClipEndsFile", &["entrance_ticks", "exit_ticks"]),
    ("EndLengthsFile", &["entrance_ticks", "exit_ticks"]),
    (
        "StyleFile",
        &[
            "scale",
            "scale_y",
            "pos_x",
            "pos_y",
            "pivot",
            "separate_axes",
            "rotation",
            "opacity",
            "uniform_scale",
            "crop_left",
            "crop_right",
            "crop_top",
            "crop_bottom",
            "volume",
            "blend",
            "blend_mode",
            "stabilize",
            "denoise",
            "detail",
            "auto_reframe",
        ],
    ),
    ("DetailCareFile", &["strength", "size", "quality"]),
    (
        "SteadinessFile",
        &["mode", "strength", "most_zoom", "edges"],
    ),
    ("SteadyModeFile", &["kind", "object"]),
    ("BelongingFile", &["pieces", "home"]),
    ("BesideFile", &["pieces", "side", "gap"]),
    (
        "MatteFile",
        &["pieces", "reading", "inverted", "shows_source"],
    ),
    (
        "OwnPlaceFile",
        &[
            "format",
            "fit",
            "parts",
            "style",
            "animation",
            "path",
            "path_repeat",
            "path_link",
            "hidden",
            "room",
        ],
    ),
    // Под одним именем и подгонка места, и углы отслеженной поверхности.
    ("FitFile", &["at", "main_ticks", "keys"]),
    (
        "RoomFile",
        &["longest", "overflow", "smallest", "most_lines", "hold"],
    ),
    ("MarkerFile", &["id", "at_ticks", "name"]),
    (
        "TransitionFile",
        &["id", "outgoing", "incoming", "duration_ticks", "kind"],
    ),
    // Титры.
    (
        "TextPresentationFile",
        &["kind", "style", "design", "parts", "animation", "words"],
    ),
    ("TextKindFile", &["kind", "origin"]),
    ("TextStyleFile", &["font_size_points", "color", "alignment"]),
    ("TextColorFile", &["red", "green", "blue", "alpha"]),
    (
        "TextDesignFile",
        &[
            "family",
            "weight",
            "italic",
            "values",
            "colors",
            "layers",
            "plate",
            "spoken",
            "overflow",
            "hold",
            "counts_from",
        ],
    ),
    (
        "TextPartFile",
        &[
            "start", "end", "family", "weight", "italic", "size", "color",
        ],
    ),
    (
        "WordTimeFile",
        &["text_start", "text_end", "start_ticks", "end_ticks"],
    ),
    // Ручки, ключи и связи.
    (
        "AnimatedParameterFile",
        &["parameter", "keys", "repeat", "link"],
    ),
    (
        "KeyFile",
        &["at_ticks", "value", "easing", "tonic", "scale"],
    ),
    ("RepeatFile", &["way", "from_ticks"]),
    ("EasingFile", &["bounce", "part"]),
    ("PathKeyFile", &["at_ticks", "place", "bend", "easing"]),
    ("BendFile", &["arriving", "leaving"]),
    (
        "KnobValueFile",
        &[
            "color", "vector", "curve", "around", "gradient", "grid", "form",
        ],
    ),
    ("FormFile", &["from", "to", "share"]),
    ("StopFile", &["at", "color"]),
    ("GridFile", &["size", "shifts"]),
    (
        "LeadFile",
        &[
            "from",
            "way",
            "scale",
            "disabled",
            // От другой ручки.
            "pieces",
            "delay_ticks",
            // От звука.
            "track",
            "low_hz",
            "high_hz",
            "hears",
            "quiet",
            "fade_ticks",
            "spread_ticks",
            // От формулы.
            "text",
            "language",
            "seed",
            "gives",
            "per_copy",
            "links",
            "before",
        ],
    ),
    ("LeadScaleFile", &["from", "to"]),
    (
        "KnobAddressFile",
        &["clip", "owner", "knob", "effect", "mask"],
    ),
    ("FormulaLinkFile", &["name", "kind", "pieces"]),
    ("KeptMotionFile", &["own", "keys", "path", "repeat"]),
    // Движения.
    (
        "MotionFile",
        &[
            "id",
            "disabled",
            "begun_ticks",
            "kind",
            "edge",
            "pose",
            "unit",
            "order",
            "duration_ticks",
            "overlap",
            "easing",
            "draw",
            "effect",
            "cycle",
            "strength",
            "period_ticks",
            "covers_edges",
            "sound",
            "wave",
            "x",
            "y",
            "zoom",
            "turn",
        ],
    ),
    (
        "PoseFile",
        &["x", "y", "scale", "rotation", "blur", "opacity", "drawn"],
    ),
    ("DrawFile", &["leaves", "fill_from", "pen"]),
    ("WaveFile", &["order", "crossing_ticks"]),
    (
        "EarFile",
        &[
            "track",
            "low_hz",
            "high_hz",
            "hears",
            "quiet",
            "fade_ticks",
            "delay_ticks",
            "spread_ticks",
        ],
    ),
    // Эффекты и таблицы цвета.
    (
        "EffectFile",
        &[
            "id",
            "kind",
            "enabled",
            "name",
            "folder",
            "shared",
            "animation",
            "masks",
            "head_start_ticks",
        ],
    ),
    (
        "EffectKindFile",
        &[
            "kind",
            "effect",
            "values",
            "copy",
            "table",
            "input",
            "strength_percent",
            "provider_id",
            "kind_id",
        ],
    ),
    ("SharedEffectFile", &["id", "scope"]),
    ("EffectFolderFile", &["id", "name", "enabled", "order"]),
    ("EffectCopyFile", &["id", "description", "shaders"]),
    ("LutFile", &["id", "name", "curve", "cube"]),
    ("LutStageFile", &["side", "low", "high", "colors"]),
    // Маски и слежение. Поправок кистью здесь нет: это готовый силуэт.
    (
        "MaskFile",
        &[
            "id",
            "shape",
            "disabled",
            "operation",
            "fixed_in_frame",
            "inverted",
            "values",
            "contour",
            "animation",
            "poses",
            "follow",
            "object",
        ],
    ),
    (
        "MaskObjectFile",
        &[
            "shown_at",
            "frame",
            "points",
            "extra",
            "reading",
            "edge",
            "made_from",
        ],
    ),
    (
        "TrackedObjectFile",
        &[
            "id",
            "name",
            "source",
            "drawn_at_ticks",
            "outline",
            "fit",
            "checked_ticks",
            "path",
            "made_from",
            "shown_on",
        ],
    ),
    ("FitKeyFile", &["at_ticks", "corners"]),
    (
        "FollowFile",
        &[
            "object",
            "home",
            "home_corners",
            "ignores_position",
            "takes_size",
            "takes_rotation",
            "lies_on_surface",
            "goes_behind",
            "matches_footage",
            "smoothing",
            "when_hidden",
        ],
    ),
    // Графика, её ручки наружу и виды.
    (
        "CompoundFile",
        &[
            "id",
            "name",
            "length_ticks",
            "streams",
            "drawing",
            "chart",
            "frame",
            "template",
            "outside",
            "ends",
            "looks",
            "tracks",
            "markers",
            "transitions",
        ],
    ),
    ("TemplateMarkFile", &["key", "edition"]),
    ("LookFile", &["id", "name", "clips"]),
    ("OutsideKnobFile", &["id", "name", "sockets", "hidden"]),
    (
        "OutsideChoicesFile",
        &["words", "pictures", "values", "animation"],
    ),
    (
        "DrawingFileFile",
        &["path", "print", "follows", "scale_millionths", "names"],
    ),
    // Таблицы и диаграммы.
    (
        "TableEntryFile",
        &["id", "name", "columns", "rows", "file", "decimal_mark"],
    ),
    ("TableSourceFile", &["path", "follows"]),
    (
        "ChartFile",
        &[
            "kind",
            "table",
            "names",
            "values",
            "order",
            "most",
            "labels",
            "number",
            "width",
            "height",
            "thickness",
            "gap",
            "text_size",
            "from_zero",
            "growth",
            "series",
            "axis_color",
            "rows",
            "parts",
        ],
    ),
    (
        "NumberFormatFile",
        &["grouping", "mark", "decimals", "short", "before", "after"],
    ),
    ("GrowthFile", &["length_ticks", "step_ticks"]),
    ("ChartRowFile", &["name", "value"]),
    ("ChartPartFile", &["role", "index", "clip"]),
    // Копии, физика, частицы.
    ("PinsFile", &["rests", "labels", "values", "animation"]),
    (
        "CopiesFile",
        &["guide", "zones", "zone_labels", "values", "animation"],
    ),
    ("RepaintFile", &["values", "animation"]),
    (
        "PhysicsFile",
        &[
            "sound",
            "on_keys_from_ticks",
            "named",
            "grips",
            "values",
            "animation",
        ],
    ),
    ("GripFile", &["pieces", "spot"]),
    ("PastSpanFile", &["before_ticks", "animation"]),
    // Музыка.
    ("MusicFile", &["tempos", "meters", "key"]),
    ("TempoMarkFile", &["from_beat", "bpm"]),
    ("MeterMarkFile", &["from_bar", "beats", "unit"]),
    (
        "InstrumentFile",
        &[
            "id", "name", "provider", "kind", "values", "state", "output",
        ],
    ),
    ("PatternFile", &["id", "name", "length", "parts"]),
    ("PartFile", &["instrument", "notes"]),
    (
        "NoteFile",
        &["id", "from", "to", "pitch", "strength", "expression"],
    ),
    ("PlaysFile", &["of", "pitch", "length"]),
    ("PlayedPatternFile", &["pattern", "round"]),
];

/// Что остаётся от клипа, который пришёл деталью рисунка из файла: что она есть и когда видна. Места, размеры, цвета и правки не проходят даже
/// те, что у других клипов в белом списке: по ним рисунок собрали бы заново.
pub(super) const OF_A_DRAWN_DETAIL: &[&str] =
    &["id", "timeline", "source_start_ticks", "speed", "disabled"];

/// Записи, вложенные прямо в другую (`flatten`): имени у них serde не называет, и узнают их по месту, где они стоят. Встретится новая —
/// из неё не пройдёт ничего.
const FLATTENED: &[((&str, &str), &str)] = &[
    (("ClipFile", "content"), "ClipContentFile"),
    (("ClipFile", "motions"), "MotionFile"),
    (("ClipFile", "path_link"), "LeadFile"),
    (("OwnPlaceFile", "path_link"), "LeadFile"),
    (("AnimatedParameterFile", "link"), "LeadFile"),
    (("LeadFile", "pieces"), "KnobAddressFile"),
    (("FormulaLinkFile", "pieces"), "KnobAddressFile"),
    (("OutsideKnobFile", "sockets"), "KnobAddressFile"),
    (("EffectFile", "kind"), "EffectKindFile"),
    (("TransitionFile", "kind"), "EffectKindFile"),
    (("MotionFile", "effect"), "EffectKindFile"),
];

/// Запись, у которой ручки лежат прямо среди полей: их имена заранее неизвестны.
pub(super) const WITH_KNOBS_INSIDE: &str = "EffectKindFile";

/// Поля, где строка — слово программы: ключ каталога, ручка, метка вида. Запись и поле.
const OWN_WORDS: &[(&str, &str)] = &[
    ("FileEnvelope", "format"),
    ("AnimatedParameterFile", "parameter"),
    ("ClipContentFile", "kind"),
    ("ClipContentFile", "shape"),
    ("ClipContentFile", "preset"),
    ("TextDesignFile", "layers"),
    ("KnobValueFile", "form"),
    ("FormFile", "from"),
    ("FormFile", "to"),
    ("FormatFile", "id"),
    ("OwnPlaceFile", "format"),
    ("LookFile", "id"),
    ("OutsideKnobFile", "id"),
    ("TextKindFile", "kind"),
    ("EffectKindFile", "kind"),
    ("EffectKindFile", "effect"),
    ("EffectKindFile", "input"),
    ("MotionFile", "kind"),
    ("LeadFile", "from"),
    ("KnobAddressFile", "owner"),
    ("KnobAddressFile", "knob"),
    ("SteadyModeFile", "kind"),
    ("SourceFile", "color_profile"),
    ("StyleFile", "blend_mode"),
    ("InstrumentFile", "provider"),
    ("InstrumentFile", "kind"),
];

/// Таблицы ручек: ключи и выбранные слова в них — имена из описания эффекта, а не текст человека.
const KNOB_TABLES: &[&str] = &["values", "colors"];
/// Таблицы копий графики: ключи в них раздаёт программа, а значения — слова человека.
const KEYS_KEPT: &[&str] = &["words", "pictures"];

/// Поле записи, если в строение оно попадает.
pub(super) fn shown(record: &str, field: &str) -> Option<&'static str> {
    let (_, fields) = SHOWN.iter().find(|(known, _)| *known == record)?;
    fields.iter().find(|known| **known == field).copied()
}

/// Имя записи, вложенной прямо в поле `field` записи `record`. Пусто — такой здесь не ждали.
pub(super) fn flattened(record: &str, field: &str) -> &'static str {
    let mut known = FLATTENED.iter();
    let known = known.find(|(place, _)| *place == (record, field));
    known.map_or("", |(_, name)| *name)
}

pub(super) fn is_own_word(record: &str, field: &str) -> bool {
    OWN_WORDS.contains(&(record, field))
}

pub(super) fn is_knob_table(field: &str) -> bool {
    KNOB_TABLES.contains(&field)
}

pub(super) fn keeps_keys(field: &str) -> bool {
    KEYS_KEPT.contains(&field)
}
