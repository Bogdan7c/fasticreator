//! Проходы видеокарты. У всех один набор входов, поэтому проход — это шейдер, цель и
//! параметры. Сами проходы складываются в граф кадра и выполняются все вместе.
use super::{
    colour,
    colour_path::{ColourStep, Notes},
    fusion::{Contract, Program, Programs, RenderPace, Section, Signature, Step},
};
use crate::{color_range, error::Result, timeline::PixelSize};
use effect_catalog::Effect;
use gpu::{
    Blend, Buffer, Compute, ComputePipeline, ComputeSpec, Draw, EmbeddedShader, Format, Gpu, Graph,
    Image, Load, Pipeline, PipelineSpec, Purpose, Sampler, ShaderOrigin, ShaderTexts, Topology,
};
use std::{collections::HashMap, num::NonZeroU32, sync::Arc, time::Instant};
use trace::FrameTrace;

/// Рабочий формат холста: запас точности для цветокоррекции и полупрозрачности.
pub(super) const WORKING_FORMAT: Format = Format::Rgba16Float;

const SLOT_COUNT: usize = 8;
/// Параметры прохода; назначение ячеек описано в начале каждого шейдера.
pub(super) type Slots = [[f32; 4]; SLOT_COUNT];
pub(super) const EMPTY_SLOTS: Slots = [[0.0; 4]; SLOT_COUNT];

pub(super) const TRANSPARENT: [f32; 4] = [0.0; 4];

/// Вершинная часть и помощники, общие для всех шейдеров.
pub(super) const COMMON: EmbeddedShader = EmbeddedShader {
    file: "common.wgsl",
    text: include_str!("shaders/common.wgsl"),
};

/// Начало любого шейдера: постоянные цвета и общие помощники.
pub(super) fn common_text(texts: &mut ShaderTexts) -> String {
    format!("{}\n{}", colour::constants(), texts.text(COMMON))
}

/// Входы проходов из этого файла. Эффекты описывают свои сами.
pub(super) const INPUTS: EmbeddedShader = EmbeddedShader {
    file: "inputs.wgsl",
    text: include_str!("shaders/inputs.wgsl"),
};

/// Счёт, одинаковый на процессоре и видеокарте: случайные числа, синус.
const FORMULA: EmbeddedShader = EmbeddedShader {
    file: "formula.wgsl",
    text: formula::wgsl::LIBRARY,
};

const COPIES_SHARED: EmbeddedShader = EmbeddedShader {
    file: "copies_shared.wgsl",
    text: include_str!("shaders/copies_shared.wgsl"),
};

const LIMP_SHARED: EmbeddedShader = EmbeddedShader {
    file: "limp_shared.wgsl",
    text: include_str!("shaders/limp_shared.wgsl"),
};

/// Ставит узелки и тела по местам, которые посчитала физика.
pub(super) const POSTURE: EmbeddedShader = EmbeddedShader {
    file: "posture.wgsl",
    text: include_str!("shaders/posture.wgsl"),
};

/// Раскладывает клетки гибкой картинки от дальних к ближним.
pub(super) const DRAPE_ORDER: EmbeddedShader = EmbeddedShader {
    file: "drape_order.wgsl",
    text: include_str!("shaders/drape_order.wgsl"),
};

/// Строит ход верёвки или пружины и режет его на куски.
pub(super) const ROPE_LAY: EmbeddedShader = EmbeddedShader {
    file: "rope_lay.wgsl",
    text: include_str!("shaders/rope_lay.wgsl"),
};

/// Узнаёт, куда тела увезли своих предметов, сразу для многих моментов.
pub(super) const CARRY: EmbeddedShader = EmbeddedShader {
    file: "carry.wgsl",
    text: include_str!("shaders/carry.wgsl"),
};

/// Ведёт чужие фигуры и облака частиц за телами.
pub(super) const LEAD: EmbeddedShader = EmbeddedShader {
    file: "lead.wgsl",
    text: include_str!("shaders/lead.wgsl"),
};

const DUST_SHARED: EmbeddedShader = EmbeddedShader {
    file: "dust_shared.wgsl",
    text: include_str!("shaders/dust_shared.wgsl"),
};

const MATTER_SHARED: EmbeddedShader = EmbeddedShader {
    file: "matter_shared.wgsl",
    text: include_str!("shaders/matter_shared.wgsl"),
};

const GAS_SHARED: EmbeddedShader = EmbeddedShader {
    file: "gas_shared.wgsl",
    text: include_str!("shaders/gas_shared.wgsl"),
};

const WAVE_SHARED: EmbeddedShader = EmbeddedShader {
    file: "wave_shared.wgsl",
    text: include_str!("shaders/wave_shared.wgsl"),
};

/// Плавная выборка картинки, которая мельче холста.
const CURVED: EmbeddedShader = EmbeddedShader {
    file: "curved.wgsl",
    text: include_str!("shaders/curved.wgsl"),
};

const DUST_STEP: EmbeddedShader = EmbeddedShader {
    file: "dust_step.wgsl",
    text: include_str!("shaders/dust_step.wgsl"),
};

const DUST_FIELD: EmbeddedShader = EmbeddedShader {
    file: "dust_field.wgsl",
    text: include_str!("shaders/dust_field.wgsl"),
};

const COLOR_RANGE: EmbeddedShader = EmbeddedShader {
    file: "color_range.wgsl",
    text: color_range::WGSL,
};

const CLEAN_SHARED: EmbeddedShader = EmbeddedShader {
    file: "clean_shared.wgsl",
    text: include_str!("shaders/clean_shared.wgsl"),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Shader {
    Composite,
    /// То же, но видна только область маски.
    CompositeMasked,
    /// Слой с режимом наложения.
    Blend,
    Mask,
    /// Грубая карта расстояний до контура маски.
    ContourField,
    /// Маска по цвету картинки.
    ColorRange,
    /// Мягкий край маски по цвету и вырезанного предмета.
    Soften,
    /// Вырезанный предмет на своём месте.
    ObjectMask,
    /// Маска предмета, край которой не дрожит.
    QuietEdge,
    /// Смесь масок двух кадров файла.
    MixedMasks,
    /// Чистые цвета предмета и фона на двойном листе.
    CleanGather,
    /// Они же, разошедшиеся на пустые места.
    CleanFill,
    /// Картинка, на краю которой нет цвета старого фона.
    CleanColor,
    Dissolve,
    /// Маска без того, что закрывает поверхность.
    Veil,
    /// Маска, взятая из картинки другого клипа.
    Matte,
    /// Кадр без тряски камеры.
    Steady,
    /// Свет кадра, уложенный в числа ролика краёв.
    RimCode,
    /// Кадр посреди краёв, достроенных из соседних.
    RimAround,
    /// Слой смазан движением поверхности, на которой лежит.
    Smear,
    /// Слой размыт вдоль одной оси так же, как кадр под ним.
    SoftenLayer,
    /// Слой под светом кадра.
    Relight,
    /// Слой, который за время кадра сдвинулся.
    Sweep,
    Screen,
    /// Холст как есть, вместе с пустыми местами.
    Copy,
    LumaPlane,
    ChromaPlane,
    /// Лист с расстояниями до краёв букв.
    GlyphSheet,
    /// Буквы поверх уже нарисованного.
    Letters,
    /// Объединение букв: перекрытия не становятся плотнее.
    LettersUnited,
    /// Какую долю точки занимают заливка и обводка фигуры.
    ShapeCover,
    /// Доля линии в каждой точке рядом с ней.
    ShapeCourse,
    /// Фигура, закрашенная по этим долям.
    ShapePaint,
    /// Где в картинке на булавках что-то есть.
    PinsGround,
    /// Как далеко узлы сетки от булавок напрямик.
    PinsAhead,
    /// Как далеко, если идти по непрозрачному.
    PinsAround,
    /// Те же расстояния без дрожи.
    PinsEvened,
    /// Они же вместе с пустыми местами у краёв.
    PinsSpread,
    /// Куда узлы уехали.
    PinsPlaces,
    /// Картинка на этой сетке.
    PinsMesh,
    /// Картинка на сетке, которую мнёт физика.
    LimpMesh,
    /// Картинка, которую физика разбила на осколки.
    Shards,
    LettersBent,
    LettersBentUnited,
    /// Буквы, которые уехали вместе со своими телами.
    LettersRidden,
    LettersRiddenUnited,
    /// Слой, который уехал вместе с телом.
    CompositeRidden,
    /// Какую долю точки занимает верёвка и какая доля её пути здесь пройдена.
    RopeCover,
    RopeCourse,
    /// Одна картинка много раз.
    Copies,
    /// Частицы из их состояния в видеопамяти.
    Dust,
    /// Поле вещества: пятна крупинок складываются.
    MatterHeap,
    /// То же поле без ряби от крупинок.
    MatterSmooth,
    /// Поверхность, проведённая по этому полю.
    MatterFace,
    /// Зёрна песка и снега.
    MatterGrit,
    /// Дым с ленты расчёта, свет в нём и он сам на холсте.
    GasField,
    GasLight,
    GasFace,
    /// Высоты воды с ленты расчёта и картинка сквозь рябь.
    WaveField,
    WaveFace,
}

impl Shader {
    fn text(self) -> EmbeddedShader {
        let (file, text) = match self {
            Self::Composite | Self::CompositeMasked => {
                ("composite.wgsl", include_str!("shaders/composite.wgsl"))
            }
            Self::Blend => ("blend.wgsl", include_str!("shaders/blend.wgsl")),
            Self::Mask | Self::ContourField => ("mask.wgsl", include_str!("shaders/mask.wgsl")),
            Self::ColorRange | Self::Soften => {
                ("color_mask.wgsl", include_str!("shaders/color_mask.wgsl"))
            }
            Self::ObjectMask => ("object_mask.wgsl", include_str!("shaders/object_mask.wgsl")),
            Self::QuietEdge => ("quiet_edge.wgsl", include_str!("shaders/quiet_edge.wgsl")),
            Self::MixedMasks => ("mixed_masks.wgsl", include_str!("shaders/mixed_masks.wgsl")),
            Self::CleanGather => (
                "clean_gather.wgsl",
                include_str!("shaders/clean_gather.wgsl"),
            ),
            Self::CleanFill => ("clean_fill.wgsl", include_str!("shaders/clean_fill.wgsl")),
            Self::CleanColor => ("clean_color.wgsl", include_str!("shaders/clean_color.wgsl")),
            Self::Dissolve => ("dissolve.wgsl", include_str!("shaders/dissolve.wgsl")),
            Self::Veil => ("veil.wgsl", include_str!("shaders/veil.wgsl")),
            Self::Matte => ("matte.wgsl", include_str!("shaders/matte.wgsl")),
            Self::Steady => ("steady.wgsl", include_str!("shaders/steady.wgsl")),
            Self::RimCode | Self::RimAround => ("rim.wgsl", include_str!("shaders/rim.wgsl")),
            Self::Smear | Self::SoftenLayer | Self::Relight => {
                ("settle.wgsl", include_str!("shaders/settle.wgsl"))
            }
            Self::Sweep => ("sweep.wgsl", include_str!("shaders/sweep.wgsl")),
            Self::Screen | Self::Copy | Self::LumaPlane | Self::ChromaPlane => {
                ("output.wgsl", include_str!("shaders/output.wgsl"))
            }
            Self::GlyphSheet => ("glyph_sheet.wgsl", include_str!("shaders/glyph_sheet.wgsl")),
            Self::Letters | Self::LettersUnited => {
                ("letters.wgsl", include_str!("shaders/letters.wgsl"))
            }
            Self::ShapeCover => ("shape_cover.wgsl", include_str!("shaders/shape_cover.wgsl")),
            Self::ShapeCourse => (
                "shape_course.wgsl",
                include_str!("shaders/shape_course.wgsl"),
            ),
            Self::ShapePaint => ("shape_paint.wgsl", include_str!("shaders/shape_paint.wgsl")),
            Self::PinsGround
            | Self::PinsAhead
            | Self::PinsAround
            | Self::PinsEvened
            | Self::PinsSpread
            | Self::PinsPlaces => ("pins.wgsl", include_str!("shaders/pins.wgsl")),
            Self::PinsMesh => ("pins_mesh.wgsl", include_str!("shaders/pins_mesh.wgsl")),
            Self::LimpMesh => ("limp_mesh.wgsl", include_str!("shaders/limp_mesh.wgsl")),
            Self::Shards => ("shards.wgsl", include_str!("shaders/shards.wgsl")),
            Self::LettersBent | Self::LettersBentUnited => (
                "letters_bent.wgsl",
                include_str!("shaders/letters_bent.wgsl"),
            ),
            Self::LettersRidden | Self::LettersRiddenUnited => (
                "letters_ridden.wgsl",
                include_str!("shaders/letters_ridden.wgsl"),
            ),
            Self::RopeCover | Self::RopeCourse => {
                ("rope_cover.wgsl", include_str!("shaders/rope_cover.wgsl"))
            }
            Self::CompositeRidden => (
                "composite_ridden.wgsl",
                include_str!("shaders/composite_ridden.wgsl"),
            ),
            Self::Copies => ("copies.wgsl", include_str!("shaders/copies.wgsl")),
            Self::Dust => ("dust.wgsl", include_str!("shaders/dust.wgsl")),
            Self::MatterHeap => ("matter_heap.wgsl", include_str!("shaders/matter_heap.wgsl")),
            Self::MatterSmooth => (
                "matter_smooth.wgsl",
                include_str!("shaders/matter_smooth.wgsl"),
            ),
            Self::MatterFace => ("matter_face.wgsl", include_str!("shaders/matter_face.wgsl")),
            Self::MatterGrit => ("matter_grit.wgsl", include_str!("shaders/matter_grit.wgsl")),
            Self::GasField => ("gas_field.wgsl", include_str!("shaders/gas_field.wgsl")),
            Self::GasLight => ("gas_light.wgsl", include_str!("shaders/gas_light.wgsl")),
            Self::GasFace => ("gas_face.wgsl", include_str!("shaders/gas_face.wgsl")),
            Self::WaveField => ("wave_field.wgsl", include_str!("shaders/wave_field.wgsl")),
            Self::WaveFace => ("wave_face.wgsl", include_str!("shaders/wave_face.wgsl")),
        };
        EmbeddedShader { file, text }
    }

    fn entry_points(self) -> (&'static str, &'static str) {
        match self {
            Self::Composite => ("place", "composite"),
            Self::CompositeMasked => ("place", "composite_masked"),
            Self::Blend => ("fullscreen", "blend"),
            Self::Mask => ("fullscreen", "mask"),
            Self::ContourField => ("fullscreen", "contour_field"),
            Self::ColorRange => ("fullscreen", "color_range"),
            Self::Soften => ("fullscreen", "soften"),
            Self::ObjectMask => ("fullscreen", "object_mask"),
            Self::QuietEdge => ("fullscreen", "quiet_edge"),
            Self::MixedMasks => ("fullscreen", "mixed_masks"),
            Self::CleanGather => ("fullscreen", "clean_gather"),
            Self::CleanFill => ("fullscreen", "clean_fill"),
            Self::CleanColor => ("fullscreen", "clean_color"),
            Self::Dissolve => ("fullscreen", "dissolve"),
            Self::Veil => ("fullscreen", "veil"),
            Self::Matte => ("fullscreen", "matte"),
            Self::Steady => ("fullscreen", "steady"),
            Self::RimCode => ("fullscreen", "rim_code"),
            Self::RimAround => ("fullscreen", "rim_around"),
            Self::Smear => ("fullscreen", "smear"),
            Self::SoftenLayer => ("fullscreen", "soften_layer"),
            Self::Relight => ("fullscreen", "relight"),
            Self::Sweep => ("place_sweep", "sweep_layer"),
            Self::Screen => ("fullscreen", "screen"),
            Self::Copy => ("fullscreen", "copy"),
            Self::LumaPlane => ("fullscreen", "luma_plane"),
            Self::ChromaPlane => ("fullscreen", "chroma_plane"),
            Self::GlyphSheet => ("place_cell", "distances"),
            Self::Letters | Self::LettersUnited => ("place_shape", "paint"),
            Self::ShapeCover => ("place_edge", "cover"),
            Self::ShapeCourse => ("place_step", "paint_step"),
            Self::ShapePaint => ("fullscreen", "paint_shape"),
            Self::PinsGround => ("fullscreen", "ground"),
            Self::PinsAhead => ("fullscreen", "ahead"),
            Self::PinsAround => ("fullscreen", "around"),
            Self::PinsEvened => ("fullscreen", "evened"),
            Self::PinsSpread => ("fullscreen", "spread"),
            Self::PinsPlaces => ("fullscreen", "places"),
            Self::PinsMesh => ("place_node", "paint_mesh"),
            Self::LimpMesh => ("place_drape", "paint_drape"),
            Self::Shards => ("place_shard", "paint_shard"),
            Self::LettersBent | Self::LettersBentUnited => ("place_bent_shape", "paint"),
            Self::LettersRidden | Self::LettersRiddenUnited => ("place_ridden_shape", "paint"),
            Self::RopeCover => ("place_piece", "cover_piece"),
            Self::RopeCourse => ("place_piece", "course_piece"),
            Self::CompositeRidden => ("place_ridden", "composite_ridden"),
            Self::Copies => ("place_copy", "paint_copy"),
            Self::Dust => ("place_grain", "paint_grain"),
            Self::MatterHeap => ("place_spot", "heap_spot"),
            Self::MatterSmooth => ("fullscreen", "smooth_heap"),
            Self::MatterFace => ("fullscreen", "face"),
            Self::MatterGrit => ("place_grit", "paint_grit"),
            Self::GasField => ("fullscreen", "gas_field"),
            Self::GasLight => ("fullscreen", "gas_light"),
            Self::GasFace => ("fullscreen", "gas_face"),
            Self::WaveField => ("fullscreen", "wave_field"),
            Self::WaveFace => ("fullscreen", "wave_face"),
        }
    }

    /// Кладёт картинку на то, что уже нарисовано, а не заменяет собой цель.
    fn lays_over(self) -> bool {
        matches!(
            self,
            Self::Composite | Self::CompositeMasked | Self::CompositeRidden
        )
    }

    fn blend(self) -> Blend {
        match self {
            Self::Letters
            | Self::LettersBent
            | Self::LettersRidden
            | Self::PinsMesh
            | Self::LimpMesh
            | Self::Shards
            | Self::Copies
            | Self::MatterGrit
            | Self::Dust => Blend::Over,
            Self::LettersUnited
            | Self::LettersBentUnited
            | Self::LettersRiddenUnited
            | Self::RopeCover => Blend::Union,
            Self::ShapeCover | Self::MatterHeap => Blend::Sum,
            _ if self.lays_over() => Blend::Over,
            _ => Blend::Replace,
        }
    }

    fn topology(self) -> Topology {
        match self {
            // Фигур много, и полосой их не нарисовать.
            Self::GlyphSheet
            | Self::Letters
            | Self::LettersUnited
            | Self::ShapeCover
            | Self::ShapeCourse
            | Self::PinsMesh
            | Self::LimpMesh
            | Self::Shards
            | Self::LettersBent
            | Self::LettersBentUnited
            | Self::LettersRidden
            | Self::LettersRiddenUnited
            | Self::RopeCover
            | Self::MatterHeap
            | Self::MatterGrit
            | Self::RopeCourse => Topology::Triangles,
            _ => Topology::TriangleStrip,
        }
    }

    /// Все файлы, без которых шейдер не собрать, по порядку. Буква, которую ведёт физика, красится так же, как обычная.
    fn preludes(self) -> impl Iterator<Item = EmbeddedShader> {
        let is_carried = matches!(
            self,
            Self::LettersBent
                | Self::LettersBentUnited
                | Self::LettersRidden
                | Self::LettersRiddenUnited
        );
        let letters = is_carried.then(|| Self::Letters.text());
        let is_stretched = matches!(self, Self::MatterFace | Self::GasFace | Self::WaveFace);
        let own = self.prelude().into_iter().chain(letters);
        own.chain(is_stretched.then_some(CURVED))
    }

    /// Что стоит в шейдере перед его собственным текстом. Маски и буквы описывают входы сами:
    /// контуру не хватило бы места в обычных параметрах.
    fn prelude(self) -> Option<EmbeddedShader> {
        match self {
            Self::Mask
            | Self::ContourField
            | Self::ObjectMask
            | Self::QuietEdge
            | Self::MixedMasks
            | Self::Sweep
            | Self::GlyphSheet
            | Self::Letters
            | Self::LettersUnited
            | Self::ShapeCover
            | Self::ShapeCourse
            | Self::ShapePaint
            | Self::PinsGround
            | Self::PinsAhead
            | Self::PinsAround
            | Self::PinsEvened
            | Self::PinsSpread
            | Self::PinsPlaces
            | Self::PinsMesh
            | Self::LettersRidden
            | Self::LettersRiddenUnited
            | Self::RopeCover
            | Self::RopeCourse
            | Self::Shards => None,
            Self::LimpMesh | Self::LettersBent | Self::LettersBentUnited => Some(LIMP_SHARED),
            Self::Copies => Some(FORMULA),
            Self::Dust => Some(DUST_SHARED),
            Self::MatterHeap | Self::MatterSmooth | Self::MatterFace | Self::MatterGrit => {
                Some(MATTER_SHARED)
            }
            Self::GasField | Self::GasLight | Self::GasFace => Some(GAS_SHARED),
            Self::WaveField | Self::WaveFace => Some(WAVE_SHARED),
            Self::ColorRange | Self::Soften => Some(COLOR_RANGE),
            Self::CleanGather | Self::CleanFill | Self::CleanColor => Some(CLEAN_SHARED),
            Self::Composite
            | Self::CompositeMasked
            | Self::CompositeRidden
            | Self::Blend
            | Self::Dissolve
            | Self::Veil
            | Self::Matte
            | Self::Steady
            | Self::RimCode
            | Self::RimAround
            | Self::Smear
            | Self::SoftenLayer
            | Self::Relight
            | Self::Screen
            | Self::Copy
            | Self::LumaPlane
            | Self::ChromaPlane => Some(INPUTS),
        }
    }
}

/// Один проход словами рендера.
pub(super) struct PassRequest<'a> {
    /// Подпись для профайлера.
    pub(super) label: &'a str,
    pub(super) shader: Shader,
    pub(super) target: Image,
    pub(super) load: Load,
    pub(super) first: Image,
    pub(super) second: Option<Image>,
    pub(super) slots: &'a Slots,
}

/// Проход маски.
pub(super) struct MaskRequest<'a> {
    pub(super) shader: Shader,
    pub(super) target: Image,
    /// Уже сложенные маски списка.
    pub(super) previous: Image,
    /// Грубая карта контура или готовая маска по цвету.
    pub(super) field: Image,
    pub(super) parameters: &'a [u8],
}

/// Проход во всю цель, у которого столько картинок, сколько нужно ему. Параметры стоят в шейдере после них и
/// выборщика.
pub(super) struct Inputs<'a> {
    pub(super) label: &'a str,
    pub(super) shader: Shader,
    pub(super) target: Image,
    pub(super) images: Vec<Image>,
    pub(super) parameters: &'a [u8],
    /// На сколько полос разрезать долгий проход.
    pub(super) bands: NonZeroU32,
    pub(super) places: Vec<Buffer>,
}

/// Проход, который рисует много четырёхугольников по списку.
pub(super) struct ListRequest<'a> {
    pub(super) label: &'a str,
    pub(super) shader: Shader,
    pub(super) target: Image,
    pub(super) load: Load,
    pub(super) inputs: Vec<Image>,
    pub(super) parameters: Vec<u8>,
    /// Сколько четырёхугольников.
    pub(super) count: usize,
    /// Позы, по которым стоит нарисованное, и всё, что к ним прилагается: по порядку входов шейдера.
    pub(super) places: Vec<Buffer>,
}

/// Столько копий считает одна группа вычисления.
pub(super) const COUNTED_TOGETHER: u32 = 64;

/// Вычисление, которое отвечает на формулы каждой копии.
pub(super) struct Counting {
    /// Входы, формулы и сам проход `count_copies`.
    pub(super) text: String,
    /// Сколько чисел в ответе одной копии.
    pub(super) stride: u32,
}

/// Много копий одной картинки на пустом холсте.
pub(super) struct CopiesRequest {
    pub(super) target: Image,
    pub(super) picture: Image,
    /// Маска самой картинки: повторяется вместе с ней.
    pub(super) mask: Option<Image>,
    pub(super) parameters: Vec<u8>,
    /// Входы и функции `each_…` рисования.
    pub(super) drawing: String,
    /// Проход, который заранее отвечает за формулы. `None` — формул нет.
    pub(super) counting: Option<Counting>,
    /// Что ещё читает рисование: чужая фигура, которую ведёт физика, и поза тела, с которым копии уехали.
    pub(super) places: Vec<Buffer>,
    pub(super) count: u32,
    /// На сколько полос разрезать холст, если точек слишком много.
    pub(super) bands: NonZeroU32,
}

/// Вершин на четырёхугольник: два треугольника.
const QUAD_VERTICES: u32 = 6;

/// Каждая правка формулы оставляет прежний шейдер в запасе: отмена возвращает его сразу. Больше стольких не
/// держим, чтобы память не росла.
const MOST_FORMULAS: usize = 64;

/// Конвейеры собираются при первом использовании и живут вместе с рендером.
pub(super) struct Passes {
    gpu: Gpu,
    texts: ShaderTexts,
    pipelines: HashMap<(Shader, Format), Pipeline>,
    /// Копии с разными формулами: в каждом шейдере своя.
    copies: HashMap<(String, Format), Pipeline>,
    /// Формулы копий, по тексту.
    counting: HashMap<String, ComputePipeline>,
    /// Шаги частиц: ручки приходят числами, поэтому шейдер один.
    dust_steps: Option<ComputePipeline>,
    /// Проходы поля расстояний, по имени входа.
    dust_fields: HashMap<&'static str, ComputePipeline>,
    /// Вычисления, которые готовят рисование: по файлу и имени входа.
    tools: HashMap<(&'static str, &'static str), ComputePipeline>,
    /// Шейдеры цепочек эффектов.
    programs: Programs,
    /// Путь цвета кадра, который сейчас собирают. `None` — о нём не спрашивали.
    pub(super) notes: Option<Notes>,
}

impl Passes {
    pub(super) fn new(gpu: Gpu, shaders: ShaderOrigin, pace: RenderPace) -> Self {
        Self {
            programs: Programs::new(gpu.clone(), pace),
            gpu,
            texts: ShaderTexts::new(shaders),
            pipelines: HashMap::new(),
            copies: HashMap::new(),
            counting: HashMap::new(),
            dust_steps: None,
            dust_fields: HashMap::new(),
            tools: HashMap::new(),
            notes: None,
        }
    }

    /// Записывает стадию, если путь цвета просили. Не просили — `step` и не строят.
    pub(super) fn note(&mut self, step: impl FnOnce() -> ColourStep) {
        if let Some(notes) = &mut self.notes {
            notes.note(step());
        }
    }

    pub(super) fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// Всё, что закажут у видеокарты дальше, в журнале относится к этому кадру.
    pub(super) fn work_for(&mut self, frame: FrameTrace) {
        self.gpu = self.gpu.working_for(frame);
        self.programs.work_for(frame);
    }

    pub(super) fn may_reload(&self) -> bool {
        self.texts.may_change()
    }

    /// Чего эффект ждёт и что отдаёт.
    pub(super) fn signature(&mut self, step: &Step) -> gpu::Result<Signature> {
        self.programs.signature(&mut self.texts, step)
    }

    /// Чего ждёт шейдер каталога. `recalls` — эффект, память которого он читает.
    pub(super) fn contract(
        &mut self,
        shader: &effect_catalog::Shader,
        recalls: Option<&Arc<Effect>>,
    ) -> gpu::Result<Contract> {
        self.programs.contract(&mut self.texts, shader, recalls)
    }

    pub(super) const fn texts(&mut self) -> &mut ShaderTexts {
        &mut self.texts
    }

    /// Шейдер одного эффекта.
    pub(super) fn single(&mut self, section: Section<'_>) -> gpu::Result<Program> {
        self.programs.single(&mut self.texts, section)
    }

    /// Общий шейдер цепочки. `None` — пока рисуем эффекты по одному.
    pub(super) fn fused(&mut self, section: Section<'_>) -> Option<Program> {
        self.programs.fused(&mut self.texts, section)
    }

    /// Подхватывает шейдеры, изменённые на диске. Ошибка в шейдере оставляет прежний конвейер:
    /// картинка не пропадает посреди правки. Отвечает, изменилось ли что-нибудь.
    pub(super) fn reload_changed(&mut self) -> bool {
        let changes = self.texts.take_changes(Instant::now());
        if changes.is_empty() {
            return false;
        }
        let copied = [
            COMMON.file,
            FORMULA.file,
            COPIES_SHARED.file,
            Shader::Copies.text().file,
        ];
        let has_copies =
            !self.copies.is_empty() && changes.iter().any(|file| copied.contains(file));
        if has_copies {
            self.copies.clear();
            self.counting.clear();
        }
        if [DUST_SHARED, DUST_STEP, DUST_FIELD]
            .iter()
            .any(|part| changes.contains(&part.file))
        {
            self.dust_steps = None;
            self.dust_fields.clear();
        }
        self.tools.retain(|(file, _), _| !changes.contains(file));
        let affected: Vec<_> = self
            .pipelines
            .keys()
            .filter(|(shader, _)| {
                let mut parts = [COMMON, shader.text()].into_iter().chain(shader.preludes());
                parts.any(|part| changes.contains(&part.file))
            })
            .copied()
            .collect();
        let mut replaced = self.programs.reload(&mut self.texts, &changes) || has_copies;
        for (shader, format) in affected {
            match self.build(shader, format) {
                Ok(pipeline) => {
                    self.pipelines.insert((shader, format), pipeline);
                    replaced = true;
                }
                Err(error) => eprintln!("{error}"),
            }
        }
        replaced
    }

    /// Добавляет проход в граф.
    pub(super) fn add(&mut self, graph: &mut Graph, request: PassRequest<'_>) -> Result<()> {
        self.add_carried(graph, request, None)
    }

    /// То же для слоя, который уехал вместе с телом: `places` — его поза, её ждёт [`Shader::CompositeRidden`].
    pub(super) fn add_carried(
        &mut self,
        graph: &mut Graph,
        request: PassRequest<'_>,
        places: Option<Buffer>,
    ) -> Result<()> {
        let pipeline = self.pipeline(request.shader, graph.format(request.target))?;
        graph.draw(Draw {
            label: request.label.to_owned(),
            pipeline,
            target: request.target,
            load: request.load,
            // Ненужный проходу второй вход занимает первая же картинка.
            inputs: vec![request.first, request.second.unwrap_or(request.first)],
            sampler: Sampler::LINEAR,
            parameters: bytemuck::cast_slice(request.slots).to_vec(),
            // Наложение рисует четырёхугольник полосой, остальные — один большой треугольник.
            vertices: if request.shader.lays_over() { 4 } else { 3 },
            copies: Draw::ONCE,
            buffers: places.into_iter().collect(),
            bands: Draw::WHOLE,
        });
        Ok(())
    }

    /// Добавляет проход из `mask.wgsl`: у масок свой набор входов.
    pub(super) fn add_mask(&mut self, graph: &mut Graph, request: MaskRequest<'_>) -> Result<()> {
        let pipeline = self.pipeline(request.shader, graph.format(request.target))?;
        graph.draw(Draw {
            label: "Mask".to_owned(),
            pipeline,
            target: request.target,
            load: Load::Clear(TRANSPARENT),
            inputs: vec![request.previous, request.field],
            sampler: Sampler::LINEAR,
            parameters: request.parameters.to_vec(),
            vertices: 3,
            copies: Draw::ONCE,
            buffers: Vec::new(),
            bands: Draw::WHOLE,
        });
        Ok(())
    }

    pub(super) fn add_inputs(&mut self, graph: &mut Graph, request: Inputs<'_>) -> Result<()> {
        let pipeline = self.pipeline(request.shader, graph.format(request.target))?;
        graph.draw(Draw {
            label: request.label.to_owned(),
            pipeline,
            target: request.target,
            load: Load::Clear(TRANSPARENT),
            inputs: request.images,
            sampler: Sampler::LINEAR,
            parameters: request.parameters.to_vec(),
            vertices: 3,
            copies: Draw::ONCE,
            buffers: request.places,
            bands: request.bands,
        });
        Ok(())
    }

    /// Добавляет проход по списку фигур: вершинная ступень сама расставит их по местам.
    pub(super) fn add_list(&mut self, graph: &mut Graph, request: ListRequest<'_>) -> Result<()> {
        let pipeline = self.pipeline(request.shader, graph.format(request.target))?;
        graph.draw(Draw {
            label: request.label.to_owned(),
            pipeline,
            target: request.target,
            load: request.load,
            inputs: request.inputs,
            sampler: Sampler::LINEAR,
            parameters: request.parameters,
            vertices: request.count as u32 * QUAD_VERTICES,
            copies: Draw::ONCE,
            buffers: request.places,
            bands: Draw::WHOLE,
        });
        Ok(())
    }

    /// Добавляет копии. Ноль копий — пустой холст.
    pub(super) fn add_copies(&mut self, graph: &mut Graph, request: CopiesRequest) -> Result<()> {
        let Some(copies) = NonZeroU32::new(request.count) else {
            graph.clear(request.target, TRANSPARENT);
            return Ok(());
        };
        let pipeline = self.copies_pipeline(&request.drawing, graph.format(request.target))?;
        let mut buffers = match &request.counting {
            None => Vec::new(),
            Some(counting) => {
                let answers = u64::from(copies.get()) * u64::from(counting.stride) * 4;
                let answers = self.gpu.create_storage(Purpose::Canvas, answers)?;
                let described = self.gpu.create_geometry(&[&request.parameters])?;
                graph.compute(Compute {
                    label: "Copy formulas".to_owned(),
                    pipeline: self.counting_pipeline(&counting.text)?,
                    inputs: Vec::new(),
                    buffers: vec![described, answers.clone()],
                    parameters: Vec::new(),
                    groups: [copies.get().div_ceil(COUNTED_TOGETHER), 1, 1],
                });
                vec![answers]
            }
        };
        buffers.extend(request.places);
        graph.draw(Draw {
            label: "Copies".to_owned(),
            pipeline,
            target: request.target,
            load: Load::Clear(TRANSPARENT),
            // Без своей маски её место занимает картинка, и шейдер туда не смотрит.
            inputs: vec![request.picture, request.mask.unwrap_or(request.picture)],
            sampler: Sampler::LINEAR,
            parameters: request.parameters,
            // Четырёхугольник полосой.
            vertices: 4,
            copies,
            buffers,
            bands: request.bands,
        });
        Ok(())
    }

    pub(super) fn pipeline(&mut self, shader: Shader, target: Format) -> Result<Pipeline> {
        if let Some(pipeline) = self.pipelines.get(&(shader, target)) {
            return Ok(pipeline.clone());
        }
        let pipeline = self.build(shader, target)?;
        self.pipelines.insert((shader, target), pipeline.clone());
        Ok(pipeline)
    }

    /// Шейдер копий с такими функциями `each_…`.
    fn copies_pipeline(&mut self, drawing: &str, target: Format) -> Result<Pipeline> {
        let key = (drawing.to_owned(), target);
        if let Some(pipeline) = self.copies.get(&key) {
            return Ok(pipeline.clone());
        }
        let shared = self.texts.text(COPIES_SHARED).to_owned();
        let extra = format!("{shared}{drawing}");
        let pipeline = self.build_with(Shader::Copies, target, &extra)?;
        if self.copies.len() >= MOST_FORMULAS {
            self.copies.clear();
        }
        self.copies.insert(key, pipeline.clone());
        Ok(pipeline)
    }

    fn counting_pipeline(&mut self, text: &str) -> Result<ComputePipeline> {
        if let Some(pipeline) = self.counting.get(text) {
            return Ok(pipeline.clone());
        }
        let parts = [FORMULA, COPIES_SHARED].map(|part| self.texts.text(part).to_owned());
        let wgsl = format!("{}\n{text}", parts.concat());
        let pipeline = self.gpu.create_compute_pipeline(&ComputeSpec {
            label: "формулы копий",
            wgsl: &wgsl,
            entry: "count_copies",
        })?;
        if self.counting.len() >= MOST_FORMULAS {
            self.counting.clear();
        }
        self.counting.insert(text.to_owned(), pipeline.clone());
        Ok(pipeline)
    }

    /// Проход, который двигает частицы.
    pub(super) fn dust_steps(&mut self) -> Result<ComputePipeline> {
        if let Some(pipeline) = &self.dust_steps {
            return Ok(pipeline.clone());
        }
        let parts = [DUST_SHARED, DUST_STEP].map(|part| self.texts.text(part).to_owned());
        let pipeline = self.gpu.create_compute_pipeline(&ComputeSpec {
            label: DUST_STEP.file,
            wgsl: &parts.concat(),
            entry: "advance",
        })?;
        self.dust_steps = Some(pipeline.clone());
        Ok(pipeline)
    }

    /// Проход, который превращает силуэт соседа частиц в поле расстояний.
    pub(super) fn dust_field(&mut self, entry: &'static str) -> Result<ComputePipeline> {
        if let Some(pipeline) = self.dust_fields.get(entry) {
            return Ok(pipeline.clone());
        }
        let pipeline = self.gpu.create_compute_pipeline(&ComputeSpec {
            label: DUST_FIELD.file,
            wgsl: self.texts.text(DUST_FIELD),
            entry,
        })?;
        self.dust_fields.insert(entry, pipeline.clone());
        Ok(pipeline)
    }

    /// Вычисление `entry` из файла `shader`: он ни от чего больше не зависит.
    pub(super) fn tool(
        &mut self,
        shader: EmbeddedShader,
        entry: &'static str,
    ) -> Result<ComputePipeline> {
        if let Some(pipeline) = self.tools.get(&(shader.file, entry)) {
            return Ok(pipeline.clone());
        }
        let pipeline = self.gpu.create_compute_pipeline(&ComputeSpec {
            label: shader.file,
            wgsl: self.texts.text(shader),
            entry,
        })?;
        self.tools.insert((shader.file, entry), pipeline.clone());
        Ok(pipeline)
    }

    fn build(&mut self, shader: Shader, target: Format) -> Result<Pipeline> {
        self.build_with(shader, target, "")
    }

    /// `extra` — текст, которого в файлах шейдеров нет.
    fn build_with(&mut self, shader: Shader, target: Format, extra: &str) -> Result<Pipeline> {
        let common = common_text(&mut self.texts);
        let mut prelude = String::new();
        for part in shader.preludes() {
            prelude += self.texts.text(part);
            prelude.push('\n');
        }
        let wgsl = format!(
            "{common}\n{prelude}\n{extra}\n{}",
            self.texts.text(shader.text())
        );
        let (vertex_entry, fragment_entry) = shader.entry_points();
        let pipeline = self.gpu.create_pipeline(&PipelineSpec {
            label: shader.text().file,
            wgsl: &wgsl,
            vertex_entry,
            fragment_entry,
            vertices: None,
            topology: shader.topology(),
            blend: shader.blend(),
            target,
        })?;
        Ok(pipeline)
    }
}

/// Рабочий холст кадра.
pub(super) fn canvas(graph: &mut Graph, size: PixelSize) -> Image {
    graph.canvas(size.into(), WORKING_FORMAT)
}
