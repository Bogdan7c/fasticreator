//! Цветовые приборы: волна, парад, векторскоп и гистограмма готового кадра.
//!
//! Всё считает видеокарта: один шейдер раскладывает точки кадра по счётчикам, другой рисует по
//! ним картинку прибора. Кадр в процессор не попадает, оттуда приходят только готовые числа:
//! сколько пересвечено и какой цвет под указателем. Проигрыватель о приборах не знает, поэтому
//! открытые приборы не могут ни задержать кадр, ни испортить его.
mod measure;
mod pending;
mod shaders;
/// Формулы, общие для шейдеров и подписей.
mod signal;
#[cfg(test)]
mod tests;
mod tones;

pub use measure::{Direction, ScopeNumbers, WaveColumn};
pub use pending::Pending;
pub use signal::{
    FALSE_COLOR_STEPS, FalseColorStep, LAST_STEP, PARADE_MARGIN, chroma, luma, with_chroma,
};
pub use tones::{ToneBand, Tones};

use crate::{color_range::ColorRange, error::Result, timeline::PixelSize};
use gpu::{Buffer, Dispatch, Format, Gpu, Purpose, Recorder, Slice, Texture};
use shaders::{Shaders, bins};

/// Больше точек кадра не считаем: на вид прибора это уже не влияет.
const MAX_POINTS: u32 = 1_100_000;
/// Сторона рабочей группы шейдеров, которые обходят картинку.
const GROUP: u32 = 8;
/// Сторона картинки прибора: меньше ничего не разобрать, больше не бывает экрана.
const SIDES: std::ops::RangeInclusive<u32> = 8..=4096;
/// Цвет под указателем усредняется по квадрату в столько точек от середины.
const PROBE_RADIUS: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScopeKind {
    /// Яркость трёх цветов слева направо, как в самом кадре.
    Waveform,
    /// То же, но цвета стоят рядом.
    Parade,
    /// Оттенок и насыщенность.
    Vectorscope,
    /// Сколько точек каждой яркости.
    Histogram,
}

/// Какой прибор нарисовать.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScopeOrder {
    pub kind: ScopeKind,
    pub size: PixelSize,
    /// Во сколько раз растянуть середину векторскопа. Остальным приборам безразлично.
    pub zoom: f32,
}

/// Чем рисовать: цвета принадлежат теме интерфейса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    pub red: [f32; 3],
    pub green: [f32; 3],
    pub blue: [f32; 3],
    /// Пунктир «до правки».
    pub before: [f32; 3],
}

/// Что изображают приборы.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    pub picture: &'a Texture,
    /// Светлое на этой картинке — место, которое считать. Без неё считается весь кадр.
    pub within: Option<&'a Texture>,
    /// Тот же кадр до правки: его след обведён пунктиром. На векторскопе его нет.
    pub before: Option<&'a Texture>,
    /// Образцовый кадр: на векторскопе его след обведён контуром. Он может быть другого размера.
    pub sample: Option<&'a Texture>,
}

impl<'a> From<&'a Texture> for Subject<'a> {
    fn from(picture: &'a Texture) -> Self {
        Self {
            picture,
            within: None,
            before: None,
            sample: None,
        }
    }
}

/// Доли посчитанного, в которых детали уже потеряны.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extremes {
    /// Чисто белое.
    pub burnt: f32,
    /// Чисто чёрное.
    pub crushed: f32,
}

impl Extremes {
    /// Пересвеченные, провалившиеся и все посчитанные точки.
    fn of([burnt, crushed, counted]: [u32; 3]) -> Self {
        // Под маской могло не оказаться ни одной точки.
        let counted = counted.max(1) as f32;
        Self {
            burnt: burnt as f32 / counted,
            crushed: crushed as f32 / counted,
        }
    }
}

/// Нарисованные приборы.
pub struct DrawnScopes {
    /// В том же порядке, что и заказ.
    pub pictures: Vec<Texture>,
    pub extremes: Pending<Extremes>,
}

/// Что показать поверх кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    /// Заштриховать белое и чёрное, в которых нет деталей.
    Extremes,
    /// Заштриховать цвета из диапазона.
    Range(ColorRange),
    /// Затемнить всё, кроме места. Картинка — само место, белое на чёрном.
    Outside,
    /// Раскрасить кадр по яркости.
    FalseColor,
}

/// Цвета штриховки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HatchInks {
    pub light: [f32; 3],
    pub dark: [f32; 3],
    /// Ширина полосы в точках картинки.
    pub stripe: f32,
}

/// Рисует приборы. Шейдеры собираются при первом заказе.
pub struct ScopePainter {
    gpu: Gpu,
    shaders: Option<Shaders>,
    /// Счётчики. Одни на все заказы: видеокарта выполняет их по очереди.
    bins: Option<Buffer>,
    /// Счётчики кадра до правки.
    before: Option<Buffer>,
    /// Счётчики образца.
    sample: Option<Buffer>,
}

impl ScopePainter {
    pub const fn new(gpu: Gpu) -> Self {
        Self {
            gpu,
            shaders: None,
            bins: None,
            before: None,
            sample: None,
        }
    }

    /// Считает кадр и рисует заказанные приборы. Видеокарту не ждёт.
    pub fn draw<'a>(
        &mut self,
        subject: impl Into<Subject<'a>>,
        orders: &[ScopeOrder],
        inks: &Inks,
    ) -> Result<DrawnScopes> {
        let subject = subject.into();
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Приборы");
        let counted = Counted::of(subject.picture);
        let bins = counters(&mut self.bins, &self.gpu)?;
        let before = match subject.before {
            Some(_) => Some(counters(&mut self.before, &self.gpu)?),
            None => None,
        };
        let sample = match subject.sample {
            Some(_) => Some(counters(&mut self.sample, &self.gpu)?),
            None => None,
        };
        let shaders = Shaders::ready(&mut self.shaders, &self.gpu)?;
        count(
            &mut recorder,
            shaders,
            subject.picture,
            subject.within,
            &bins,
        )?;
        if let (Some(picture), Some(before)) = (subject.before, &before) {
            count(&mut recorder, shaders, picture, subject.within, before)?;
            find_edges(&mut recorder, shaders, before)?;
        }
        if let (Some(picture), Some(sample)) = (subject.sample, &sample) {
            count(&mut recorder, shaders, picture, None, sample)?;
        }
        let mut pictures = Vec::with_capacity(orders.len());
        for order in orders {
            // Второй след на приборе один: на векторскопе это образец, на остальных — «до правки».
            let other = match order.kind {
                ScopeKind::Vectorscope => sample.as_ref(),
                ScopeKind::Waveform | ScopeKind::Parade | ScopeKind::Histogram => before.as_ref(),
            };
            let size = drawable(order.size);
            let mut parameters = words(&[
                size.width,
                size.height,
                kind_number(order.kind),
                counted.columns,
            ]);
            parameters.extend(numbers(&[order.zoom]));
            parameters.extend(words(&[u32::from(other.is_some())]));
            parameters.extend(numbers(&[counted.points() as f32, 0.0]));
            for ink in [inks.red, inks.green, inks.blue, inks.before] {
                parameters.extend(color(ink));
            }
            let points = points_of(&self.gpu, size)?;
            recorder.dispatch(&Dispatch {
                pipeline: &shaders.paint,
                textures: &[],
                // Без второго следа шейдер второй буфер не читает, но место его занято.
                buffers: &[&bins, other.unwrap_or(&bins), &points],
                parameters: &parameters,
                groups: groups(size),
            })?;
            pictures.push(picture_from(&mut recorder, size, &points)?);
        }
        let totals = Slice {
            buffer: &bins,
            offset: bins::TOTALS_AT,
        };
        let marked = recorder.download(totals, bins::TOTALS_BYTES)?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        Ok(DrawnScopes {
            pictures,
            extremes: Pending::new(self.gpu.clone(), marked, submission, move |bytes| {
                let number = |place| pending::number(bytes, place, u32::from_le_bytes);
                Extremes::of([0, 1, 2].map(number))
            }),
        })
    }

    /// Цвет кадра в точке `at` (доли ширины и высоты от левого верхнего угла).
    pub fn probe(&mut self, picture: &Texture, at: [f32; 2]) -> Result<Pending<[f32; 3]>> {
        let shaders = Shaders::ready(&mut self.shaders, &self.gpu)?;
        let result = self.gpu.create_storage(Purpose::Table, 16)?;
        let mut parameters = numbers(&at.map(|share| share.clamp(0.0, 1.0)));
        parameters.extend(PROBE_RADIUS.to_le_bytes());
        // Размер блока параметров кратен самому широкому полю.
        parameters.extend([0; 4]);
        let mut recorder = self.gpu.recorder()?;
        recorder.dispatch(&Dispatch {
            pipeline: &shaders.probe,
            textures: &[picture],
            buffers: &[&result],
            parameters: &parameters,
            groups: [1, 1, 1],
        })?;
        let from = Slice {
            buffer: &result,
            offset: 0,
        };
        let numbers = recorder.download(from, 12)?;
        let submission = recorder.submit()?;
        Ok(Pending::new(
            self.gpu.clone(),
            numbers,
            submission,
            |bytes| [0, 1, 2].map(|place| pending::number(bytes, place, f32::from_le_bytes)),
        ))
    }

    /// Картинка размера `size`, которую кладут поверх кадра.
    pub fn read(
        &mut self,
        picture: &Texture,
        reading: Reading,
        size: PixelSize,
        inks: &HatchInks,
    ) -> Result<Texture> {
        let shaders = Shaders::ready(&mut self.shaders, &self.gpu)?;
        let size = drawable(size);
        let (kind, range) = match reading {
            Reading::Extremes => (0, ColorRange::ANY),
            Reading::Range(range) => (1, range),
            Reading::Outside => (2, ColorRange::ANY),
            Reading::FalseColor => (3, ColorRange::ANY),
        };
        let mut parameters = words(&[size.width, size.height, kind]);
        parameters.extend(numbers(&[inks.stripe.max(1.0)]));
        parameters.extend(numbers(range.numbers().as_flattened()));
        parameters.extend(color(inks.light));
        parameters.extend(color(inks.dark));
        let points = points_of(&self.gpu, size)?;
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Вид поверх кадра");
        recorder.dispatch(&Dispatch {
            pipeline: &shaders.reading,
            textures: &[picture],
            buffers: &[&points],
            parameters: &parameters,
            groups: groups(size),
        })?;
        let shown = picture_from(&mut recorder, size, &points)?;
        recorder.end_span(span);
        recorder.submit()?;
        Ok(shown)
    }
}

/// Буфер счётчиков: создаётся один раз.
fn counters(place: &mut Option<Buffer>, gpu: &Gpu) -> Result<Buffer> {
    if let Some(ready) = place {
        return Ok(ready.clone());
    }
    let made = gpu.create_storage(Purpose::Table, bins::BYTES)?;
    Ok(place.insert(made).clone())
}

/// Раскладывает точки `picture` по счётчикам `bins`.
fn count(
    recorder: &mut Recorder,
    shaders: &Shaders,
    picture: &Texture,
    within: Option<&Texture>,
    bins: &Buffer,
) -> Result<()> {
    let counted = Counted::of(picture);
    recorder.clear_buffer(bins);
    recorder.dispatch(&Dispatch {
        pipeline: &shaders.count,
        // Без ограничения шейдер вторую картинку не читает, но место её занято.
        textures: &[picture, within.unwrap_or(picture)],
        buffers: &[bins],
        parameters: &words(&[
            counted.stride,
            counted.points_per_column,
            u32::from(within.is_some()),
            0,
        ]),
        groups: groups(counted.size),
    })?;
    recorder.dispatch(&Dispatch {
        pipeline: &shaders.summary,
        textures: &[],
        buffers: &[bins],
        parameters: &[],
        groups: [1, bins::PLANES, 1],
    })?;
    Ok(())
}

/// Находит края следа в каждом столбце волны.
fn find_edges(recorder: &mut Recorder, shaders: &Shaders, bins: &Buffer) -> Result<()> {
    recorder.dispatch(&Dispatch {
        pipeline: &shaders.edges,
        textures: &[],
        buffers: &[bins],
        parameters: &[],
        groups: [bins::COLUMNS.div_ceil(GROUP), 1, 1],
    })?;
    Ok(())
}

/// Место под точки будущей картинки.
fn points_of(gpu: &Gpu, size: PixelSize) -> Result<Buffer> {
    let bytes = u64::from(size.width) * u64::from(size.height) * 4;
    Ok(gpu.create_storage(Purpose::Table, bytes)?)
}

/// Превращает посчитанные точки в текстуру для окна.
fn picture_from(recorder: &mut Recorder, size: PixelSize, points: &Buffer) -> Result<Texture> {
    let picture = recorder
        .gpu()
        .create_texture(Purpose::Interface, size.into(), Format::Rgba8)?;
    let from = Slice {
        buffer: points,
        offset: 0,
    };
    recorder.fill_from(&picture, from)?;
    Ok(picture)
}

/// Какие точки кадра попадут в счётчики.
struct Counted {
    stride: u32,
    points_per_column: u32,
    columns: u32,
    /// Сколько точек считается по каждой стороне.
    size: PixelSize,
}

impl Counted {
    const fn points(&self) -> u32 {
        self.size.width * self.size.height
    }

    fn of(picture: &Texture) -> Self {
        let (width, height) = (picture.width(), picture.height());
        let mut stride = 1;
        while width.div_ceil(stride) * height.div_ceil(stride) > MAX_POINTS {
            stride += 1;
        }
        let size = PixelSize {
            width: width.div_ceil(stride),
            height: height.div_ceil(stride),
        };
        let points_per_column = size.width.div_ceil(bins::COLUMNS);
        Self {
            stride,
            points_per_column,
            // У узкого кадра столбцов меньше, иначе в волне появились бы пустые полосы.
            columns: size.width.div_ceil(points_per_column),
            size,
        }
    }
}

fn drawable(size: PixelSize) -> PixelSize {
    PixelSize {
        width: size.width.clamp(*SIDES.start(), *SIDES.end()),
        height: size.height.clamp(*SIDES.start(), *SIDES.end()),
    }
}

const fn groups(size: PixelSize) -> [u32; 3] {
    [size.width.div_ceil(GROUP), size.height.div_ceil(GROUP), 1]
}

/// Номера те же, что в `paint.wgsl`.
const fn kind_number(kind: ScopeKind) -> u32 {
    match kind {
        ScopeKind::Waveform => 0,
        ScopeKind::Parade => 1,
        ScopeKind::Vectorscope => 2,
        ScopeKind::Histogram => 3,
    }
}

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn numbers(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn color([red, green, blue]: [f32; 3]) -> Vec<u8> {
    numbers(&[red, green, blue, 1.0])
}
