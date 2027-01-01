//! Описание таймлайна, которое движок получает целиком и не меняет.
//!
//! Документ монтажа сюда не попадает: приложение переводит его в эти типы. Значения
//! с ключевыми кадрами движок спрашивает через [`StyleSource`], поэтому правило
//! интерполяции остаётся в одном месте — в модели документа.
mod cleaning;
mod contents;
mod copies;
mod cutout;
mod dust;
mod fall;
mod gain_curve;
mod gas;
mod lead;
mod look;
mod matte;
mod matter;
mod moment;
mod needed;
mod pace;
mod parts;
mod past;
mod pins;
mod posture;
mod reckoning;
mod retouch;
mod shape;
mod shots;
mod shutter;
mod sights;
mod sound;
mod tape;
mod text;
mod veil;
mod voice_map;
mod waves;

pub use cleaning::{VoiceCleaning, VoiceFile, VoiceNeed, VoiceShelf};
pub(crate) use contents::is_among;
pub use contents::{FileContents, SeenContents};
pub use copies::CopiesSource;
pub(crate) use cutout::cutouts_of;
pub use cutout::{
    Cutout, CutoutNeed, CutoutShelf, Does, EdgeCare, Figure, FixedShape, Line, Mark, ShownTakes,
    Start, Takes, spare_around,
};
pub use dust::{
    DUST_COLORS, DustColoring, DustContent, DustForce, DustLanding, DustLook, DustMeeting,
    DustNeighbours, DustOrigin, DustPlan, DustPush, DustShape, DustSource, DustStep, LandingKind,
    MOST_FORCES, MOST_GRAINS, STEPS_PER_SECOND,
};
pub(crate) use dust::{DustClock, History, Sight, ToldStep};
pub use fall::{BentLine, Coils, Fall, FallLook, FallSource, TextFall};
pub use gain_curve::{GainCurve, GainPoint};
pub use gas::{GasFlow, GasLook};
pub(crate) use lead::print_of;
pub use lead::{Carrier, DustRide, FlatRows, GuideLead, RideScope};
pub use look::{
    BlendMode, ContourPoint, Mask, MaskAnchor, MaskOperation, MaskShape, MaskedEffect, ObjectMask,
};
pub use matte::{LayerMatte, MatteReading};
pub use matter::{Matter, MatterContent, MatterFlow, MatterLook, MatterSource, MatterTexture};
/// Места букв и копий считает общий с документом крейт: второй такой же формулы здесь нет.
pub use measure::copies::{
    Arrangement, CopiesLook, CopyCourse, CopyFormula, CopyFormulas, CopyLane, CopyLook, CopyOrder,
    CopyScatter, CopyWave, CopyZone, Guide, MOST_COPIES, ZoneOutline,
};
pub(crate) use measure::copies::{LEAST_REACH, WAVE_SEED, cells_inside};
pub use measure::title::{Digits, TextAlignment, TextFont, TextPlacement, TextRoom};
pub use moment::{Level, Moment};
pub use neural::matte::{Band, Inside};
pub use pace::{FrameFill, MediaSegment, Pace, Pitch, Stretch};
pub use parts::{PartsLook, PartsSource, Repaint, Sketch, faded};
pub use past::{Past, PastClock, PastSource, PastStep, StillPast};
pub use pins::{MOST_PINS, Pin, Pinned, PinsSource};
pub use posture::{
    Bearer, Beyond, BodyRecords, BodyUnits, Breakable, Mesh, MeshPlace, Posture, SHARD_RECORDS,
    Skeleton, SkeletonPlan, Tear,
};
pub use reckoning::{Echo, Leaning, Reckoning, Ringing, RingsFor};
pub use retouch::{Retouch, RetouchMark, RetouchShelves};
pub use shape::{
    GradientCourse, LineCap, LineDashes, LineInk, LineJoin, LineSide, LineTip, ShapeContent,
    ShapeFigure, ShapeInk, ShapeLine, ShapeLook, ShapeSource, ShapeTrack, TrackKnot,
};
pub(crate) use shots::Shot;
pub use shutter::{LayerShutter, MOST_SAMPLES};
pub use sights::TrackSights;
pub use sound::{AudioTrack, Balance, MasterOutput};
pub use tape::{TapeKeeper, TapePiece};
pub use text::{
    PlateShape, TextContent, TextCount, TextCountingSource, TextFill, TextGlow, TextGradient,
    TextLook, TextLookSource, TextLooks, TextMotionSource, TextOutline, TextPart, TextPlate,
    TextPose, TextShadow, TextSpoken, TextUnit, UnitPoses,
};
pub use veil::{Veil, VeilFrame, VeilNeed, VeilShelf, VeilSight};
pub use voice_map::VoiceMap;
pub use waves::{WaveFlow, WaveLook, WaveSource, Waves};

use crate::audio::TrackGraph;
use crate::effect_cost::EffectCost;
use crate::steady::CameraPath;
use crate::time::{FrameRate, MediaRange, MediaTime};
use color::{Lut, LutInput};
use effect_catalog::Settings;
use projection::Projection;
use std::{borrow::Cow, path::PathBuf, sync::Arc};

/// Размер в пикселях.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

impl PixelSize {
    pub(crate) fn sides(self) -> [f64; 2] {
        [self.width, self.height].map(f64::from)
    }
}

impl From<PixelSize> for gpu::Size {
    fn from(size: PixelSize) -> Self {
        Self::new(size.width, size.height)
    }
}

/// Формат общего звука проекта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Что видно в клипе с вложенным монтажом, когда сам монтаж уже кончился.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AfterEnd {
    /// Ничего: материала больше нет.
    #[default]
    Empty,
    /// Последний кадр: нарисованное может стоять сколько угодно.
    LastFrame,
}

essence::essence! {
    enum AfterEnd { Empty, LastFrame }
}

/// Полный неизменяемый снимок монтажа.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub canvas: PixelSize,
    /// Кадр, в который вписан материал при масштабе 100 % и от краёв которого отсчитана обрезка. Обычно
    /// это сам холст. У вертикальной версии монтажа холст другой, а материал меряют прежним кадром: маски,
    /// булавки и обрезка остаются на тех же местах картинки.
    pub material_frame: PixelSize,
    pub frame_rate: FrameRate,
    pub audio: AudioFormat,
    pub duration: MediaTime,
    pub after_end: AfterEnd,
    /// Видимые дорожки снизу вверх: следующая рисуется поверх предыдущей.
    pub visual_tracks: Vec<VisualTrack>,
    /// Клипы, у которых нужна только форма, и нужна она не кадру: о них стукаются падающие. Рисовать их не надо, но
    /// вырезать предметы их масок — надо.
    pub felt_tracks: Vec<VisualTrack>,
    /// Громкость и баланс звуковых дорожек. Дорожка, которой здесь нет, звучит как есть.
    pub audio_tracks: Vec<AudioTrack>,
    pub master: MasterOutput,
    /// Звучащие клипы; порядок на результат не влияет.
    pub audio_clips: Vec<AudioClip>,
    /// Слои звуковых эффектов; на одной высоте следующий ложится поверх предыдущего.
    pub audio_layers: Vec<AudioLayer>,
    /// Звуки, которые рождаются ударами. Самих ударов здесь ещё может и не быть.
    pub echoes: Vec<Echo>,
    /// Какими стоят файлы этого монтажа и всех вложенных.
    pub contents: FileContents,
}

impl Timeline {
    /// Есть ли чему звучать. Тише ли оно слышимого, здесь не спрашивают.
    pub fn has_sound(&self) -> bool {
        !self.audio_clips.is_empty()
    }

    /// Слышно ли то, что стоит на этой высоте. Заглушённая дорожка из монтажа не уходит: иначе её было бы не выключить плавно. Звук без
    /// дорожки звучит как есть.
    pub fn is_heard_at(&self, height: usize) -> bool {
        let mut tracks = self.audio_tracks.iter();
        let track = tracks.find(|track| track.height == height);
        track.is_none_or(|track| track.gain > 0.0)
    }

    /// Момент этого монтажа, который показывает клип снаружи. `is_within` — идёт ли сейчас сам клип: переход
    /// заглядывает за его край, и там, как и у файла, стоит крайний кадр.
    pub(crate) fn shown_moment(&self, at: MediaTime, is_within: bool) -> MediaTime {
        if is_within && self.after_end == AfterEnd::Empty {
            return at;
        }
        let last = self.duration.saturating_sub(MediaTime::from_ticks(1));
        at.min(last).max(MediaTime::ZERO)
    }
}

#[derive(Clone, Debug, Default)]
pub struct VisualTrack {
    pub clips: Vec<VisualClip>,
    pub transitions: Vec<Transition>,
    /// Что в ней когда видно. Заполняет это она сама, с первым вопросом.
    pub sights: TrackSights,
}

/// Клип на видимой дорожке.
#[derive(Clone, Debug)]
pub struct VisualClip {
    /// Устойчивый номер: по нему движок узнаёт уже открытый файл.
    pub id: u64,
    pub range: MediaRange,
    pub content: VisualContent,
    pub style: Arc<dyn StyleSource>,
    /// Эффекты в порядке применения.
    pub effects: Effects<MaskedEffect>,
    /// Какая часть клипа видна; у слоя эффектов — где он действует.
    pub masks: Effects<Mask>,
    /// Что закрывает поверхность, на которой клип лежит.
    pub veil: Option<Arc<Veil>>,
    /// Булавки, за которыми картинка гнётся.
    pub pins: Option<Arc<dyn PinsSource>>,
    /// Физика, от которой картинка мнётся и летит складками.
    pub fall: Option<Arc<dyn FallSource>>,
    /// Клип, повторённый много раз.
    pub copies: Option<Arc<dyn CopiesSource>>,
    /// Картинка другого клипа, которой этот вырезан. Сама собой она не вырезана ни прямо, ни через другие:
    /// за этим следит документ.
    pub matte: Option<Arc<LayerMatte>>,
    /// Путь камеры без тряски.
    pub steady: CameraPath,
    pub blend: BlendMode,
    /// Смаз слоя, который движется. `None` — смаз выключен или двигаться слою нечем.
    pub shutter: Option<LayerShutter>,
    /// Расчёт, без которого клип не нарисовать: падает он сам или то, за чем он едет. `None` — клип известен сразу весь.
    pub reckoning: Option<Arc<dyn Reckoning>>,
}

#[derive(Clone, Debug)]
pub enum VisualContent {
    Media(MediaSegment),
    /// Сплошной белый прямоугольник на месте снятого кадра: от него нужен только силуэт, и сам кадр не читают.
    Plate(Plate),
    Text(Box<TextContent>),
    Shape(ShapeContent),
    /// Частицы.
    Dust(DustContent),
    /// Вода, песок, снег: места крупинок посчитала физика.
    Matter(MatterContent),
    /// Своей картинки нет: эффекты клипа меняют всё, что нарисовано под ним.
    Adjustment,
    /// Файл недоступен: слой пропускается, остальной монтаж продолжает работать.
    Missing,
}

/// Место снятого кадра без самого кадра. Маски ложатся на него так же, как на снятое.
#[derive(Clone, Debug)]
pub struct Plate {
    /// По нему видно, какой кадр файла показан: у маски предмета на каждом кадре своя форма.
    pub segment: MediaSegment,
    /// Стороны кадра файла так, как его показывают.
    pub sides: [f64; 2],
}

/// Откуда клип берёт картинку или звук.
#[derive(Clone, Debug)]
pub enum Material {
    File(PathBuf),
    /// Другой монтаж целиком: составной клип.
    Montage(Arc<Timeline>),
    /// Ничего: клип звучит одними своими эффектами. Так играет инструмент — граф, который создаёт звук сам.
    Silence,
}

/// Секунд исходника на секунду монтажа, точной дробью. Отрицательная скорость — обратный
/// ход, нулевая — стоп-кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackSpeed {
    pub numerator: i64,
    pub denominator: i64,
}

impl PlaybackSpeed {
    pub const NORMAL: Self = Self {
        numerator: 1,
        denominator: 1,
    };

    pub fn as_f64(self) -> f64 {
        self.numerator as f64 / self.denominator.max(1) as f64
    }

    pub fn is_backward(self) -> bool {
        self.numerator < 0
    }

    pub fn is_frozen(self) -> bool {
        self.numerator == 0
    }
}

/// Эффекты клипа или слоя; так же, списком с ручками, приходят и маски.
#[derive(Clone, Debug)]
pub enum Effects<E> {
    /// Одни и те же на всём клипе.
    Constant(Vec<E>),
    /// Ручки меняются со временем: значения спрашиваются на каждый момент.
    Animated(Arc<dyn EffectSource<E>>),
}

/// Отвечает, какие эффекты с какими значениями действуют в конкретный момент проекта.
/// Набор и порядок эффектов от момента не зависят, меняются только значения.
pub trait EffectSource<E>: Send + Sync + std::fmt::Debug {
    fn effects_at(&self, at: Moment<'_>) -> Vec<E>;
}

impl<E: Clone> Effects<E> {
    pub fn at<'a>(&self, at: impl Into<Moment<'a>>) -> Cow<'_, [E]> {
        match self {
            Self::Constant(effects) => Cow::Borrowed(effects),
            Self::Animated(source) => Cow::Owned(source.effects_at(at.into())),
        }
    }
}

impl<E> From<Vec<E>> for Effects<E> {
    fn from(effects: Vec<E>) -> Self {
        Self::Constant(effects)
    }
}

impl<E> Default for Effects<E> {
    fn default() -> Self {
        Self::Constant(Vec::new())
    }
}

/// Отвечает, как выглядит клип в конкретный момент проекта.
pub trait StyleSource: Send + Sync + std::fmt::Debug {
    fn visual_at(&self, at: Moment<'_>) -> VisualStyle;
    /// Громкость множителем: 1.0 — без изменений.
    fn gain_at(&self, at: MediaTime) -> f32;
}

/// Положение и вид слоя. Рамка объекта при масштабе 1.0 равна кадру проекта, видео
/// вписано в неё с сохранением пропорций; масштаб растягивает рамку вместе с видео.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualStyle {
    pub scale_x: f64,
    pub scale_y: f64,
    /// Смещение центра от центра кадра в пикселях проекта; ось Y направлена вниз.
    pub offset_x: f64,
    pub offset_y: f64,
    pub rotation_degrees: f64,
    /// 0.0 — невидим, 1.0 — непрозрачен.
    pub opacity: f64,
    pub crop: Crop,
    /// Перспектива: куда в кадре попадает каждая точка уже поставленного слоя. Отсчёт от середины
    /// кадра в пикселях проекта.
    pub laid: Projection,
    /// Где сейчас поверхность из [`VisualClip::veil`]. `None` — закрывать клипу нечем.
    pub veil: Option<VeilSight>,
}

impl Default for VisualStyle {
    fn default() -> Self {
        Self {
            scale_x: 1.0,
            scale_y: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
            rotation_degrees: 0.0,
            opacity: 1.0,
            crop: Crop::default(),
            laid: Projection::STILL,
            veil: None,
        }
    }
}

/// Доли рамки объекта, срезанные с каждой стороны.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub alpha: u8,
}

/// Эффект изображения со значениями ручек.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoEffect {
    /// Эффект каталога: рисуется по своему описанию, рендер его в лицо не знает.
    Catalog {
        settings: Settings,
        /// По ней долгий проход режется на части.
        cost: EffectCost,
        /// Сколько эффект шёл бы к началу клипа, если бы начало не отрезали.
        head_start: MediaTime,
        /// Что было дано эффекту на каждом шаге его расчёта. `None` — он прошлого не помнит.
        past: Option<Past>,
    },
    /// Таблица цвета: ей нужны числа из файла, поэтому её рисует сам рендер.
    Lut {
        table: Arc<Lut>,
        input: LutInput,
        /// 0.0 — таблицы не видно, 1.0 — картинка целиком из неё.
        strength: f64,
    },
    /// Круги на воде: их место знает только расчёт, поэтому рисует их сам рендер.
    Ripples { waves: Waves, look: WaveLook },
    /// Все получают одну и ту же картинку, а их изменения складываются. Порядок не важен.
    SideBySide(Vec<MaskedEffect>),
    /// Вместо цвета один уровень серого, от 0.0 до 1.0; за пределами масок — чёрное. Так место,
    /// на которое действует правка, становится картинкой.
    Stencil(f64),
}

impl VideoEffect {
    /// Какая доля эффекта видна поверх картинки до него.
    pub(crate) fn mix(&self) -> f64 {
        match self {
            Self::Catalog { settings, .. } => f64::from(settings.mix()),
            Self::Ripples { look, .. } => look.mix,
            Self::Lut { .. } | Self::SideBySide(_) | Self::Stencil(_) => 1.0,
        }
    }
}

/// Что по сторонам перехода. Пустая сторона прозрачна: сквозь неё видны нижние дорожки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    Both {
        outgoing: u64,
        incoming: u64,
    },
    /// Клип появляется из пустоты.
    Entrance(u64),
    /// Клип уходит в пустоту.
    Exit(u64),
}

impl Sides {
    /// Уходящий и приходящий клип.
    pub const fn clips(self) -> [Option<u64>; 2] {
        match self {
            Self::Both { outgoing, incoming } => [Some(outgoing), Some(incoming)],
            Self::Entrance(clip) => [None, Some(clip)],
            Self::Exit(clip) => [Some(clip), None],
        }
    }
}

/// Переход между соседними клипами одной дорожки или на краю клипа.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub sides: Sides,
    /// Интервал перехода на таймлайне.
    pub range: MediaRange,
    /// Эффект каталога со значениями ручек.
    pub settings: Settings,
    /// По ней долгий проход режется на части.
    pub cost: EffectCost,
}

/// Клип на звуковой дорожке.
#[derive(Clone, Debug)]
pub struct AudioClip {
    pub id: u64,
    /// Место дорожки снизу: слой меняет только те клипы, что лежат ниже него.
    pub height: usize,
    /// Когда клип слышно, вместе с хвостом.
    pub range: MediaRange,
    /// Последняя часть `range`, где материал уже молчит, а эффекты ещё звучат: эхо и зал доигрывают за концом клипа.
    pub tail: MediaTime,
    pub segment: MediaSegment,
    /// Очистка голоса: действует до скорости, эффектов и громкости.
    pub cleaning: Option<VoiceCleaning>,
    pub style: Arc<dyn StyleSource>,
    pub effects: Effects<AudioEffect>,
    pub fade_in: MediaTime,
    /// Спад к концу клипа. У клипа с хвостом спадает материал, до эффектов: они доигрывают сами.
    pub fade_out: MediaTime,
}

/// Слой эффектов на звуковой дорожке: меняет общий звук всех дорожек под ним.
#[derive(Clone, Debug)]
pub struct AudioLayer {
    pub id: u64,
    pub height: usize,
    pub range: MediaRange,
    /// Громкость слоя — громкость звука после его эффектов.
    pub style: Arc<dyn StyleSource>,
    pub effects: Effects<AudioEffect>,
    /// Нарастание и затухание действуют на силу слоя, а не на громкость: по краям слышен
    /// исходный звук, а не тишина.
    pub fade_in: MediaTime,
    pub fade_out: MediaTime,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioEffect {
    /// Усиление полос в децибелах.
    Equalizer {
        low_db: f64,
        mid_db: f64,
        high_db: f64,
    },
    Compressor {
        threshold_db: f64,
        ratio: f64,
    },
    NoiseReduction {
        strength: f64,
    },
    HighPass {
        frequency_hz: f64,
    },
    LowPass {
        frequency_hz: f64,
    },
    /// Граф узлов. Обычные эффекты до него и после идут своим путём. На дорожке граф с генератором звучит и без
    /// клипов.
    Graph(TrackGraph),
}

impl Timeline {
    /// Клип по номеру: нужен переходу, чтобы найти обе стороны.
    pub fn visual_clip(&self, id: u64) -> Option<&VisualClip> {
        self.visual_tracks
            .iter()
            .flat_map(|track| &track.clips)
            .find(|clip| clip.id == id)
    }
}
