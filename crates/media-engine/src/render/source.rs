//! Исходная картинка слоя: кадр декодера в виде текстур.
use super::{
    colour_path::{ColourGround, Development, Known, SourceColour},
    fusion::{Parameters, Step, Value},
    upload::{self, Layout, Samples, Uploaded},
};
use crate::{
    decode::stream::Presentation, error::Result, films::FilmMatrix, surface::SharedSurface,
    time::MediaTime, timeline::PixelSize,
};
use ::color::{Curve, Levels, LogCurve, Profile, Recording, Tone, WORKING, conversion};
use ffmpeg_next::{color, format::Pixel, frame};
use gpu::{EmbeddedShader, Gpu, Graph, Image, SharedUse, Texture};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const DEVELOP: EmbeddedShader = EmbeddedShader {
    file: "develop.wgsl",
    text: include_str!("shaders/develop.wgsl"),
};

const DEVELOP_PLAIN: EmbeddedShader = EmbeddedShader {
    file: "develop_plain.wgsl",
    text: include_str!("shaders/develop_plain.wgsl"),
};

/// Больше точек на пиксель не берём: дальше растёт только цена.
const MAX_TAPS: f64 = 6.0;

/// Больше текстур у одного кадра не бывает.
const MAX_PLANES: usize = 4;

/// Как понимать числа в кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ColorEncoding {
    /// Веса красного и синего в яркости; зелёный дополняет до единицы.
    red_weight: f64,
    blue_weight: f64,
    full_range: bool,
    /// Множитель и сдвиг, которые возвращают сигнал из лёгкой копии. У обычных файлов — ничего.
    packing: Packing,
    /// Занимал ли все коды исходный файл: у лёгкой копии коды уже свои.
    original_full_range: bool,
    recording: Recording,
    grounds: Grounds,
}

/// Почему числа поняли именно так.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grounds {
    matrix: ColourGround,
    range: ColourGround,
    curve: ColourGround,
    primaries: ColourGround,
}

impl Grounds {
    /// Всё решено в одном месте.
    const fn all(because: ColourGround) -> Self {
        Self {
            matrix: because,
            range: because,
            curve: because,
            primaries: because,
        }
    }
}

/// Как сигнал исходника уложен в числа ролика: `ролик = сигнал · gain + shift`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Packing {
    gain: f64,
    shift: f64,
}

impl Packing {
    const NONE: Self = Self {
        gain: 1.0,
        shift: 0.0,
    };
    /// Лёгкая копия оставляет место по краям: у логарифмической записи свет заходит за белый
    /// уровень видео, а обычный ролик его бы срезал.
    const PROXY: Self = Self {
        gain: 1.0 / 1.2,
        shift: 0.1 / 1.2,
    };

    fn inverse(self) -> Self {
        Self {
            gain: 1.0 / self.gain,
            shift: -self.shift / self.gain,
        }
    }
}

/// Как числа файла уложены в лёгкой копии: множитель и прибавка.
pub(crate) const PACKING: (f64, f64) = (Packing::PROXY.gain, Packing::PROXY.shift);

/// Что надо знать об исходном кадре, чтобы лёгкая копия вела себя в точности как он.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct OriginalFrame {
    width: u32,
    height: u32,
    quarter_turns: u8,
    pixel_aspect: f64,
    full_range: bool,
    curve: OriginalCurve,
    primaries: OriginalPrimaries,
}

/// Кривая по пометке файла. Профиль камеры владелец называет у клипа, и он действует поверх.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OriginalCurve {
    Screen,
    Pq,
    Hlg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OriginalPrimaries {
    Bt709,
    Bt2020,
    DisplayP3,
}

impl OriginalFrame {
    const fn recording(self) -> Recording {
        Recording {
            curve: match self.curve {
                OriginalCurve::Screen => Curve::Screen,
                OriginalCurve::Pq => Curve::Pq,
                OriginalCurve::Hlg => Curve::Hlg,
            },
            levels: Levels::Signal,
            primaries: match self.primaries {
                OriginalPrimaries::Bt709 => ::color::BT709,
                OriginalPrimaries::Bt2020 => ::color::BT2020,
                OriginalPrimaries::DisplayP3 => ::color::DISPLAY_P3,
            },
        }
    }

    /// Обычный кадр Full HD для проверок.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn plain() -> Self {
        Self {
            width: 1920,
            height: 1080,
            quarter_turns: 0,
            pixel_aspect: 1.0,
            full_range: false,
            curve: OriginalCurve::Screen,
            primaries: OriginalPrimaries::Bt709,
        }
    }

    /// Числа кадра — тот же сигнал, что показывает экран.
    pub(crate) const fn is_for_screen(self) -> bool {
        matches!(self.curve, OriginalCurve::Screen)
    }

    /// Размер кадра до поворота.
    pub(crate) const fn size(self) -> PixelSize {
        PixelSize {
            width: self.width,
            height: self.height,
        }
    }
}

/// Картинка в видеопамяти. Копия дешёвая: внутри счётчики ссылок.
#[derive(Clone)]
pub(super) struct SourcePicture {
    /// С какого момента файла виден этот кадр.
    from: MediaTime,
    planes: Vec<Texture>,
    /// Не даёт декодеру занять поверхность, пока её читает шейдер.
    surface: Option<Arc<SharedSurface>>,
    layout: Layout,
    samples: Samples,
    /// Сколько точек по ширине приходится на один отсчёт цветности.
    chroma_step: u32,
    encoding: ColorEncoding,
    presentation: Presentation,
    /// Видимый размер до поворота.
    visible: PixelSize,
    /// Размер исходного кадра, если это лёгкая копия.
    original: Option<PixelSize>,
    /// Кадр нарисован между двумя настоящими: в файле его нет.
    is_drawn: bool,
    /// Профиль съёмки, назначенный материалу.
    profile: Option<Profile>,
    /// Размер текстуры вместе с невидимыми полями декодера.
    allocated: PixelSize,
}

impl SourcePicture {
    pub(super) fn from_frame(
        gpu: &Gpu,
        frame: &frame::Video,
        from: MediaTime,
        presentation: Presentation,
    ) -> Result<Self> {
        let visible = PixelSize {
            width: frame.width(),
            height: frame.height(),
        };
        if matches!(frame.format(), Pixel::VAAPI | Pixel::VULKAN) {
            let surface = SharedSurface::import(gpu, frame, SharedUse::Sample)?;
            let planes = upload::shared_planes(surface.format)?;
            return Ok(Self {
                from,
                planes: surface.planes.clone(),
                allocated: surface.allocated,
                surface: Some(Arc::new(surface)),
                layout: planes.layout,
                samples: planes.samples,
                chroma_step: planes.chroma.across,
                encoding: read_encoding(frame, frame.color_range() == color::Range::JPEG),
                presentation,
                visible,
                original: None,
                is_drawn: false,
                profile: None,
            });
        }
        // Кадр декодировал процессор: один раз загружаем его в видеопамять.
        let Uploaded {
            planes,
            layout,
            samples,
            chroma_step,
        } = upload::upload(gpu, frame)?;
        let full_range =
            frame.color_range() == color::Range::JPEG || is_jpeg_format(frame.format());
        Ok(Self {
            from,
            planes,
            surface: None,
            layout,
            samples,
            chroma_step,
            encoding: read_encoding(frame, full_range),
            presentation,
            visible,
            original: None,
            is_drawn: false,
            profile: None,
            allocated: visible,
        })
    }

    /// Описание кадра для лёгкой копии. `None` — у кадра есть прозрачность, а копия её не хранит.
    pub(super) fn describe(&self) -> Option<OriginalFrame> {
        if matches!(self.layout, Layout::Rgba | Layout::PlanarAlpha) {
            return None;
        }
        let recording = self.encoding.recording;
        Some(OriginalFrame {
            width: self.visible.width,
            height: self.visible.height,
            quarter_turns: self.presentation.quarter_turns,
            pixel_aspect: self.presentation.pixel_aspect,
            full_range: self.encoding.full_range,
            curve: match recording.curve {
                Curve::Pq => OriginalCurve::Pq,
                Curve::Hlg => OriginalCurve::Hlg,
                Curve::Screen | Curve::Log(_) => OriginalCurve::Screen,
            },
            primaries: if recording.primaries == ::color::BT2020 {
                OriginalPrimaries::Bt2020
            } else if recording.primaries == ::color::DISPLAY_P3 {
                OriginalPrimaries::DisplayP3
            } else {
                OriginalPrimaries::Bt709
            },
        })
    }

    /// Та же картинка без проявки и поворота: числа файла, уложенные для лёгкой копии.
    pub(super) fn packed(mut self) -> Self {
        self.presentation = Presentation {
            quarter_turns: 0,
            pixel_aspect: 1.0,
        };
        self.encoding.recording = Profile::Rec709.recording();
        self.encoding.packing = Packing::PROXY;
        self
    }

    /// Кадр копии, числа которого уже уложены: их берут как есть.
    pub(super) fn already_packed(mut self, matrix: FilmMatrix) -> Self {
        self.presentation = Presentation {
            quarter_turns: 0,
            pixel_aspect: 1.0,
        };
        self.encoding.take_matrix(matrix);
        self.encoding.recording = Profile::Rec709.recording();
        self.encoding.packing = Packing::NONE;
        self
    }

    /// Кадр лёгкой копии, который стоит на месте исходного. `matrix` — как копию записали.
    pub(super) fn standing_for(
        mut self,
        (original, matrix): (OriginalFrame, FilmMatrix),
        from: MediaTime,
    ) -> Self {
        self.from = from;
        self.presentation = Presentation {
            quarter_turns: original.quarter_turns,
            pixel_aspect: original.pixel_aspect,
        };
        self.encoding.take_matrix(matrix);
        self.encoding.recording = original.recording();
        self.encoding.packing = Packing::PROXY.inverse();
        self.encoding.original_full_range = original.full_range;
        self.encoding.grounds = Grounds::all(ColourGround::Copy);
        self.original = Some(original.size());
        self
    }

    /// Кадр, нарисованный для момента `from`: он стоит между двумя настоящими.
    pub(super) fn drawn_for(self, film: (OriginalFrame, FilmMatrix), from: MediaTime) -> Self {
        Self {
            is_drawn: true,
            ..self.standing_for(film, from)
        }
    }

    pub(super) const fn is_drawn(&self) -> bool {
        self.is_drawn
    }

    /// Та же картинка, если владелец сам назвал профиль съёмки. `None` — верить пометкам файла.
    pub(super) fn recorded_as(mut self, profile: Option<Profile>) -> Self {
        if let Some(profile) = profile {
            self.encoding.recording = profile.recording();
            self.encoding.grounds.curve = ColourGround::Profile;
            self.encoding.grounds.primaries = ColourGround::Profile;
            self.profile = Some(profile);
        }
        self
    }

    /// Как прочитан этот кадр.
    fn colour(&self) -> SourceColour {
        let encoding = &self.encoding;
        let recording = &encoding.recording;
        let is_rgb = matches!(self.layout, Layout::Rgba);
        let matrix = if is_rgb {
            Known {
                is: "rgb",
                because: ColourGround::NotNeeded,
            }
        } else {
            Known {
                is: matrix_name(encoding.red_weight),
                because: encoding.grounds.matrix,
            }
        };
        SourceColour {
            matrix,
            range: Known {
                is: if encoding.original_full_range || is_rgb {
                    "full"
                } else {
                    "limited"
                },
                because: if is_rgb {
                    ColourGround::NotNeeded
                } else {
                    encoding.grounds.range
                },
            },
            curve: Known {
                is: match (self.profile, recording.curve) {
                    (Some(profile), _) => profile.key(),
                    (None, Curve::Pq) => Profile::Pq.key(),
                    (None, Curve::Hlg) => Profile::Hlg.key(),
                    // Кривую Log называет только профиль.
                    (None, Curve::Screen | Curve::Log(_)) => Profile::Rec709.key(),
                },
                because: encoding.grounds.curve,
            },
            primaries: Known {
                is: primaries_name(recording.primaries),
                because: encoding.grounds.primaries,
            },
            tone: match recording.curve {
                Curve::Screen => "screen",
                Curve::Pq | Curve::Hlg => "hdr",
                Curve::Log(_) => "camera",
            },
        }
    }

    pub(super) const fn from(&self) -> MediaTime {
        self.from
    }

    /// Размер, в котором картинку видит зритель: с поворотом и формой пикселя.
    ///
    /// У лёгкой копии это размер исходного кадра: клип не должен ни прыгать, ни менять ширину.
    pub(super) fn display_size(&self) -> (f64, f64) {
        self.oriented(self.original.unwrap_or(self.visible))
    }

    /// Сколько точек есть на самом деле: у улучшенного материала их больше, чем в исходном кадре, у лёгкой копии меньше.
    pub(super) fn stored_size(&self) -> (f64, f64) {
        self.oriented(self.visible)
    }

    /// Размер исходного кадра, а если точек больше, то сколько их есть.
    pub(super) fn detailed_size(&self) -> (f64, f64) {
        let (width, height) = self.display_size();
        (width * self.sharpness(), height * self.sharpness())
    }

    /// Во сколько раз подробнее исходного кадра. Меньше единицы не бывает: лёгкую копию рисуют в полном размере.
    pub(super) fn sharpness(&self) -> f64 {
        (self.stored_size().0 / self.display_size().0.max(1.0)).max(1.0)
    }

    fn oriented(&self, size: PixelSize) -> (f64, f64) {
        let width = f64::from(size.width) * self.presentation.pixel_aspect;
        let height = f64::from(size.height);
        if self.presentation.quarter_turns % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Плоскости картинки как входы графа. Шейдер всегда ждёт четыре: на месте тех, которых у
    /// формата нет, стоит первая, и читать её он не станет.
    fn inputs(&self, graph: &mut Graph) -> Vec<Image> {
        let mut images: Vec<_> = self
            .planes
            .iter()
            .map(|plane| graph.external(plane))
            .collect();
        images.resize(MAX_PLANES, images[0]);
        images
    }

    /// Сколько памяти занимает одна поверхность декодера. Ноль — кадр пришёл не от него.
    pub(super) fn surface_bytes(&self) -> u64 {
        let bytes = |plane: &Texture| {
            u64::from(plane.width())
                * u64::from(plane.height())
                * plane.format().bytes_per_pixel() as u64
        };
        self.surface
            .iter()
            .flat_map(|surface| &surface.planes)
            .map(bytes)
            .sum()
    }

    /// Ссылка, которую надо держать до конца работы видеокарты.
    pub(super) fn surface(&self) -> Option<Arc<SharedSurface>> {
        self.surface.clone()
    }

    /// Проявка: исходный кадр любого формата становится картинкой размера `output`.
    pub(super) fn develop(&self, graph: &mut Graph, output: PixelSize) -> Step {
        let [red, green, blue] = match self.layout {
            // Готовым цветам перевод не нужен.
            Layout::Rgba => {
                // У лёгкой копии числа уложены, и вернуть их на место надо и здесь.
                let (gain, shift) = match self.original {
                    Some(_) => self.encoding.signal(),
                    None => (1.0, 0.0),
                };
                let [gain, shift] = [gain, shift].map(|number| number as f32);
                [
                    [gain, 0.0, 0.0, shift],
                    [0.0, gain, 0.0, shift],
                    [0.0, 0.0, gain, shift],
                ]
            }
            _ => yuv_to_rgb(self.encoding, self.samples),
        };
        let alpha_gain = match self.layout {
            Layout::PlanarAlpha => self.samples.codes_in_one() / self.samples.top_code(),
            _ => 1.0,
        };
        let (width, height) = self.oriented(self.visible);
        let taps = [(width, output.width), (height, output.height)].map(|(source, target)| {
            (source / f64::from(target.max(1)) / 2.0)
                .ceil()
                .clamp(1.0, MAX_TAPS)
        });
        let visible = [
            self.visible.width as f32 / self.allocated.width as f32,
            self.visible.height as f32 / self.allocated.height as f32,
        ];
        // Отсчёт цветности стоит у левого пикселя пары, а не между ними. Если он у каждого
        // пикселя свой, сдвигать нечего.
        let chroma_shift = if self.chroma_step > 1 {
            [
                0.25 / self.allocated.width.div_ceil(self.chroma_step) as f32,
                0.0,
            ]
        } else {
            [0.0; 2]
        };
        let mut parameters = vec![
            ("red", Value::Four(red)),
            ("green", Value::Four(green)),
            ("blue", Value::Four(blue)),
            ("planes", Value::One(f32::from(self.layout as u8))),
            ("alpha_gain", Value::One(alpha_gain as f32)),
            (
                "quarter_turns",
                Value::One(f32::from(self.presentation.quarter_turns)),
            ),
            ("visible", Value::Two(visible)),
            ("chroma_shift", Value::Two(chroma_shift)),
        ];
        // Соседние точки усредняются только в свете, поэтому уменьшение идёт полным путём.
        let development = if !self.encoding.is_screen_signal() {
            Development::RecordingDiffers
        } else if taps != [1.0; 2] {
            Development::PictureIsResized
        } else {
            Development::Straight
        };
        let shader = if development == Development::Straight {
            DEVELOP_PLAIN
        } else {
            parameters.extend(self.light_parameters(taps));
            DEVELOP
        };
        Step::new("Develop", shader, parameters)
            .with_data(self.inputs(graph))
            .developing(self.colour(), development)
    }

    /// Сигнал уже уложен для обычного экрана, и светов ярче белого листа в нём нет.
    pub(super) fn is_screen_signal(&self) -> bool {
        self.encoding.is_screen_signal()
    }

    /// Как свет этой картинки показывают на экране.
    pub(super) fn tone(&self) -> Tone {
        self.encoding.recording.tone()
    }

    /// Ручки, которые нужны только пути через свет.
    fn light_parameters(&self, taps: [f64; 2]) -> Parameters {
        let recording = self.encoding.recording;
        // У остальных кривых формулы свои, эти числа их шейдер не читает.
        let unused = LogCurve::default();
        let (transfer, log) = match recording.curve {
            Curve::Screen => (0.0, unused),
            Curve::Pq => (1.0, unused),
            Curve::Hlg => (2.0, unused),
            Curve::Log(curve) => (3.0, curve),
        };
        let log_light = [log.rate, log.shift, log.lift, log.cut].map(|number| number as f32);
        let log_shadows = [log.gain, log.offset, log.power].map(|number| number as f32);
        let to_working = conversion(recording.primaries, WORKING);
        let [red, green, blue] = to_working.rows().map(|row| row.map(|number| number as f32));
        vec![
            ("transfer", Value::One(transfer)),
            ("log_light", Value::Four(log_light)),
            ("log_shadows", Value::Three(log_shadows)),
            ("working_red", Value::Three(red)),
            ("working_green", Value::Three(green)),
            ("working_blue", Value::Three(blue)),
            ("taps", Value::Two(taps.map(|count| count as f32))),
        ]
    }
}

impl ColorEncoding {
    /// Ролик писали мы сами, и как он записан, известно точно.
    const fn take_matrix(&mut self, written: FilmMatrix) {
        (self.red_weight, self.blue_weight) = match written {
            FilmMatrix::Bt709 => BT709_WEIGHTS,
            FilmMatrix::Bt601 => BT601_WEIGHTS,
        };
    }

    /// Числа файла — тот же сигнал, что показывает экран.
    fn is_screen_signal(&self) -> bool {
        self.recording.curve == Curve::Screen && self.recording.primaries == WORKING
    }
}

pub(crate) fn is_jpeg_format(format: Pixel) -> bool {
    matches!(
        format,
        Pixel::YUVJ420P | Pixel::YUVJ422P | Pixel::YUVJ444P | Pixel::YUVJ440P | Pixel::YUVJ411P
    )
}

/// Доли красного и синего в яркости по BT.709.
const BT709_WEIGHTS: (f64, f64) = (0.2126, 0.0722);

/// Доли красного и синего в яркости по BT.601 и BT.2020.
const BT601_WEIGHTS: (f64, f64) = (0.299, 0.114);
const BT2020_WEIGHTS: (f64, f64) = (0.2627, 0.0593);

pub(super) fn matrix_name(red_weight: f64) -> &'static str {
    if red_weight == BT2020_WEIGHTS.0 {
        "bt2020"
    } else if red_weight == BT601_WEIGHTS.0 {
        "bt601"
    } else {
        "bt709"
    }
}

/// Имя основных цветов. Собственные охваты камер называет профиль.
fn primaries_name(primaries: ::color::Primaries) -> &'static str {
    if primaries == ::color::BT709 {
        "bt709"
    } else if primaries == ::color::BT2020 {
        "bt2020"
    } else if primaries == ::color::DISPLAY_P3 {
        "display_p3"
    } else {
        "camera"
    }
}

fn read_encoding(frame: &frame::Video, full_range: bool) -> ColorEncoding {
    use ColourGround::{FileTag, NoTagTakenAsBt709, TagUnknownTakenAsBt709};
    use color::{Primaries as Marked, Range, Space, TransferCharacteristic as Marking};
    let is_small = frame.height() < 720 && frame.width() < 1280;
    let ((red_weight, blue_weight), matrix) = match frame.color_space() {
        Space::BT2020NCL | Space::BT2020CL => (BT2020_WEIGHTS, FileTag),
        Space::BT470BG | Space::SMPTE170M => (BT601_WEIGHTS, FileTag),
        Space::BT709 => (BT709_WEIGHTS, FileTag),
        // Без пометки: HD снимают в BT.709, старое SD — в BT.601.
        _ if is_small => (BT601_WEIGHTS, ColourGround::NoTagSmallTakenAsBt601),
        Space::Unspecified => (BT709_WEIGHTS, NoTagTakenAsBt709),
        _ => (BT709_WEIGHTS, TagUnknownTakenAsBt709),
    };
    let (curve, curve_ground) = match frame.color_transfer_characteristic() {
        Marking::SMPTE2084 => (Curve::Pq, FileTag),
        Marking::ARIB_STD_B67 => (Curve::Hlg, FileTag),
        // Кривые обычного видео и картинок различаются меньше, чем экраны: все они — готовый сигнал.
        Marking::BT709 | Marking::SMPTE170M | Marking::IEC61966_2_1 => (Curve::Screen, FileTag),
        Marking::Unspecified => (Curve::Screen, NoTagTakenAsBt709),
        _ => (Curve::Screen, TagUnknownTakenAsBt709),
    };
    let (primaries, primaries_ground) = match frame.color_primaries() {
        Marked::BT2020 => (::color::BT2020, FileTag),
        Marked::SMPTE432 => (::color::DISPLAY_P3, FileTag),
        Marked::BT709 => (::color::BT709, FileTag),
        Marked::Unspecified => (::color::BT709, NoTagTakenAsBt709),
        _ => (::color::BT709, TagUnknownTakenAsBt709),
    };
    let recording = Recording {
        curve,
        levels: Levels::Signal,
        primaries,
    };
    let range = match frame.color_range() {
        Range::JPEG | Range::MPEG => FileTag,
        Range::Unspecified if full_range => ColourGround::PixelFormat,
        Range::Unspecified => ColourGround::NoTagTakenAsLimited,
    };
    ColorEncoding {
        red_weight,
        blue_weight,
        full_range,
        packing: Packing::NONE,
        original_full_range: full_range,
        recording,
        grounds: Grounds {
            matrix,
            range,
            curve: curve_ground,
            primaries: primaries_ground,
        },
    }
}

impl ColorEncoding {
    /// Множитель и сдвиг, которые делают из чисел ролика сигнал кривой: сначала сигнал
    /// возвращается из ролика, потом отсчитывается от уровней профиля.
    fn signal(self) -> (f64, f64) {
        let levels = self.recording.levels;
        let (gain, shift) = levels.from_signal(self.original_full_range);
        (self.packing.gain * gain, self.packing.shift * gain + shift)
    }
}

/// Строки матрицы «отсчёты текстуры → сигнал». Последнее число строки — сдвиг.
fn yuv_to_rgb(encoding: ColorEncoding, samples: Samples) -> [[f32; 4]; 3] {
    let scale = f64::from(1u32 << (samples.depth - 8));
    let codes = samples.codes_in_one();
    let (luma_offset, luma_span, chroma_span) = if encoding.full_range {
        let top = samples.top_code();
        (0.0, top, top)
    } else {
        (16.0 * scale, 219.0 * scale, 224.0 * scale)
    };
    let luma_gain = codes / luma_span;
    let chroma_gain = codes / chroma_span;
    let luma_shift = -luma_offset / luma_span;
    let chroma_shift = -128.0 * scale / chroma_span;
    let red = encoding.red_weight;
    let blue = encoding.blue_weight;
    let green = 1.0 - red - blue;
    // Доли Cb и Cr в каждом цветовом канале.
    let rows = [
        (0.0, 2.0 * (1.0 - red)),
        (
            -2.0 * blue * (1.0 - blue) / green,
            -2.0 * red * (1.0 - red) / green,
        ),
        (2.0 * (1.0 - blue), 0.0),
    ];
    let (gain, shift) = encoding.signal();
    rows.map(|(cb, cr)| {
        let constant = luma_shift + (cb + cr) * chroma_shift;
        [
            luma_gain * gain,
            cb * chroma_gain * gain,
            cr * chroma_gain * gain,
            constant * gain + shift,
        ]
        .map(|number| number as f32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(rows: [[f32; 4]; 3], y: f32, cb: f32, cr: f32) -> [f32; 3] {
        rows.map(|row| row[0] * y + row[1] * cb + row[2] * cr + row[3])
    }

    #[test]
    fn limited_and_full_range_map_black_and_white_exactly() {
        let ten_bits = Samples {
            depth: 10,
            padding: 0,
        };
        let cases = [
            Samples::EIGHT_BITS,
            Samples::TEN_BITS_ON_TOP,
            ten_bits,
            Samples {
                depth: 12,
                padding: 0,
            },
        ];
        let both = |samples| [(samples, false), (samples, true)];
        for (samples, full_range) in cases.into_iter().flat_map(both) {
            let encoding = ColorEncoding {
                red_weight: 0.2126,
                blue_weight: 0.0722,
                full_range,
                packing: Packing::NONE,
                original_full_range: full_range,
                recording: Profile::Rec709.recording(),
                grounds: Grounds::all(ColourGround::FileTag),
            };
            let rows = yuv_to_rgb(encoding, samples);
            let step = (1u32 << (samples.depth - 8)) as f32;
            let codes = samples.codes_in_one() as f32;
            let (black, white) = if full_range {
                (0.0, 256.0 * step - 1.0)
            } else {
                (16.0 * step, 235.0 * step)
            };
            let neutral = 128.0 * step / codes;
            for (luma, expected) in [(black, 0.0), (white, 1.0)] {
                for channel in apply(rows, luma / codes, neutral, neutral) {
                    assert!(
                        (channel - expected).abs() < 1e-4,
                        "{samples:?} {full_range} {channel}"
                    );
                }
            }
        }
    }
}
