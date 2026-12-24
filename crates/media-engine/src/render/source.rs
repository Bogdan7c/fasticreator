//! Исходная картинка слоя: кадр декодера в виде текстур.
use super::{
    fusion::{Parameters, Step, Value},
    upload::{self, Layout, Samples, Uploaded},
};
use crate::{
    decode::stream::Presentation, error::Result, surface::SharedSurface, time::MediaTime,
    timeline::PixelSize,
};
use ::color::{Curve, Levels, LogCurve, Profile, Recording, Tone, WORKING, conversion};
use ffmpeg_next::{color, format::Pixel, frame};
use gpu::{EmbeddedShader, Format, Gpu, Graph, Image, SharedUse, Texture};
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
    recording: Recording,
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
        if frame.format() == Pixel::VAAPI {
            let surface = SharedSurface::import(gpu, frame, SharedUse::Sample)?;
            let wide = surface
                .planes
                .first()
                .is_some_and(|plane| plane.format() == Format::R16);
            return Ok(Self {
                from,
                planes: surface.planes.clone(),
                allocated: surface.allocated,
                surface: Some(Arc::new(surface)),
                layout: Layout::Paired,
                samples: if wide {
                    Samples::TEN_BITS_ON_TOP
                } else {
                    Samples::EIGHT_BITS
                },
                chroma_step: 2,
                encoding: read_encoding(frame, frame.color_range() == color::Range::JPEG),
                presentation,
                visible,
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
            allocated: visible,
        })
    }

    /// Та же картинка, если владелец сам назвал профиль съёмки. `None` — верить пометкам файла.
    pub(super) fn recorded_as(mut self, profile: Option<Profile>) -> Self {
        if let Some(profile) = profile {
            self.encoding.recording = profile.recording();
        }
        self
    }

    pub(super) const fn from(&self) -> MediaTime {
        self.from
    }

    /// Размер, в котором картинку видит зритель: с поворотом и формой пикселя.
    pub(super) fn display_size(&self) -> (f64, f64) {
        let width = f64::from(self.visible.width) * self.presentation.pixel_aspect;
        let height = f64::from(self.visible.height);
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
            Layout::Rgba => [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            _ => yuv_to_rgb(self.encoding, self.samples),
        };
        let alpha_gain = match self.layout {
            Layout::PlanarAlpha => self.samples.codes_in_one() / self.samples.top_code(),
            _ => 1.0,
        };
        let (width, height) = self.display_size();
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
        let shader = if self.encoding.is_screen_signal() && taps == [1.0; 2] {
            DEVELOP_PLAIN
        } else {
            parameters.extend(self.light_parameters(taps));
            DEVELOP
        };
        Step::new("Develop", shader, parameters).with_data(self.inputs(graph))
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
    /// Числа файла — тот же сигнал, что показывает экран.
    fn is_screen_signal(&self) -> bool {
        self.recording.curve == Curve::Screen && self.recording.primaries == WORKING
    }
}

fn is_jpeg_format(format: Pixel) -> bool {
    matches!(
        format,
        Pixel::YUVJ420P | Pixel::YUVJ422P | Pixel::YUVJ444P | Pixel::YUVJ440P | Pixel::YUVJ411P
    )
}

fn read_encoding(frame: &frame::Video, full_range: bool) -> ColorEncoding {
    use color::{Primaries as Marked, Space, TransferCharacteristic as Marking};
    let (red_weight, blue_weight) = match frame.color_space() {
        Space::BT2020NCL | Space::BT2020CL => (0.2627, 0.0593),
        Space::BT470BG | Space::SMPTE170M => (0.299, 0.114),
        Space::BT709 => (0.2126, 0.0722),
        // Без пометки: HD снимают в BT.709, старое SD — в BT.601.
        _ if frame.height() >= 720 || frame.width() >= 1280 => (0.2126, 0.0722),
        _ => (0.299, 0.114),
    };
    let recording = Recording {
        curve: match frame.color_transfer_characteristic() {
            Marking::SMPTE2084 => Curve::Pq,
            Marking::ARIB_STD_B67 => Curve::Hlg,
            _ => Curve::Screen,
        },
        levels: Levels::Signal,
        primaries: match frame.color_primaries() {
            Marked::BT2020 => ::color::BT2020,
            Marked::SMPTE432 => ::color::DISPLAY_P3,
            _ => ::color::BT709,
        },
    };
    ColorEncoding {
        red_weight,
        blue_weight,
        full_range,
        recording,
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
    let (gain, shift) = encoding.recording.levels.from_signal(encoding.full_range);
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
                recording: Profile::Rec709.recording(),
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
