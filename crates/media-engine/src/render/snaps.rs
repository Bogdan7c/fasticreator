//! Снимки кадра во время сборки. Каждый — вычисление в графе этого же кадра: уменьшенная копия ложится в свой буфер, и дальше
//! кадр о ней не помнит. Не вышло снять — снимка нет, а кадр остаётся.
use super::{
    Assembly, ClipPath, FrameRenderer, colour::Space, fusion::Chain, passes::Passes,
    source::SourcePicture,
};
use crate::{
    snaps::{
        FrameSnaps, Snap, SnapColour, SnapContent, SnapNumbers, SnapOrder, SnapPixel, SnapPoint,
        SnapRefusal, SnapSide, TakenRoom, storage,
    },
    time::MediaTime,
    timeline::{Matter, PixelSize},
};
use bytemuck::bytes_of;
use gpu::{Buffer, Compute, EmbeddedShader, Format, Graph, Image, Submission};
use std::sync::Arc;
use trace::FrameTrace;

const SNAP: EmbeddedShader = EmbeddedShader {
    file: "snap.wgsl",
    text: include_str!("shaders/snap.wgsl"),
};
const SNAP_NUMBERS: EmbeddedShader = EmbeddedShader {
    file: "snap_numbers.wgsl",
    text: include_str!("shaders/snap_numbers.wgsl"),
};
/// Стороны рабочих групп этих шейдеров.
const GROUP: u32 = 8;
const NUMBERS_GROUP: u32 = 64;
/// Больше групп по одной оси не обещает ни один драйвер, поэтому и чисел за один раз берут не больше.
const MOST_GROUPS: u32 = 65_535;
const WORD: u64 = 4;

#[cfg(test)]
thread_local! {
    /// Сколько адресов клипов сложили ради снимков в этом потоке.
    pub(super) static PATHS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Буфер, в который лёг снимок, и занятое им место. Не вышло снять — место возвращается само.
type Taken = Result<(Buffer, TakenRoom), SnapRefusal>;

/// Заказ на ближайший кадр и то, что в нём уже снято. Пустой не занимает ничего.
#[derive(Default)]
pub(super) struct Snapper {
    order: Option<Arc<SnapOrder>>,
    pieces: Vec<Snap>,
    refused: Vec<(SnapPoint, SnapRefusal)>,
}

impl Snapper {
    /// Кадр начали собирать, может быть и заново: снятое раньше к нему не относится.
    pub(super) fn begin(&mut self) {
        self.pieces.clear();
        self.refused.clear();
    }

    /// Полный адрес клипа, если снять его здесь просили. Складывают адрес только после этого вопроса: пока захват никому не нужен, он не
    /// берёт памяти вовсе.
    fn wanted(&self, point: SnapPoint, assembly: &Assembly<'_>, clip: u64) -> Option<ClipPath> {
        let order = self.order.as_ref()?;
        let is_own = |own| own == clip || assembly.scene.inside.contains(&own);
        let is_wanted = order.points.contains(&point) && order.clip.is_none_or(is_own);
        is_wanted.then(|| {
            #[cfg(test)]
            PATHS_MADE.set(PATHS_MADE.get() + 1);
            assembly.path_to(clip)
        })
    }

    /// Место под снимок, если оно ещё есть.
    fn reserve(order: &SnapOrder, passes: &Passes, bytes: u64) -> Taken {
        let taken = Some(bytes).filter(|bytes| *bytes > 0);
        let taken = taken.and_then(|bytes| order.room.take(bytes));
        let taken = taken.ok_or(SnapRefusal::NoRoom)?;
        let buffer = storage(passes.gpu(), bytes).map_err(|_| SnapRefusal::Failed)?;
        Ok((buffer, taken))
    }

    fn picture(
        &mut self,
        (passes, graph): (&mut Passes, &mut Graph),
        (point, clip): (SnapPoint, ClipPath),
        (image, colour): (Image, SnapColour),
    ) {
        let Some(order) = self.order.clone() else {
            return;
        };
        let whole = graph.size(image);
        let from = PixelSize {
            width: whole.width,
            height: whole.height,
        };
        let size = shrunk(from, order.longest_side.get());
        let pixel = pixel_of(graph.format(image));
        let bytes = u64::from(size.width) * u64::from(size.height) * pixel.words() * WORD;
        let reserved = Self::reserve(&order, passes, bytes);
        let taken = reserved.and_then(|(buffer, place)| -> Taken {
            let pipeline = passes.tool(SNAP, "main");
            let pipeline = pipeline.map_err(|_| SnapRefusal::Failed)?;
            let groups = [size.width, size.height].map(|side| side.div_ceil(GROUP));
            graph.compute(Compute {
                label: "Snapshot".to_owned(),
                pipeline,
                inputs: vec![image],
                buffers: vec![buffer.clone()],
                parameters: bytes_of(&[size.width, size.height, number_of(pixel), 0]).to_vec(),
                groups: [groups[0], groups[1], 1],
            });
            graph.hold(&buffer);
            Ok((buffer, place))
        });
        let content = SnapContent::Picture {
            size,
            from,
            pixel,
            colour,
        };
        self.note((point, clip), content, taken);
    }

    fn numbers(
        &mut self,
        (passes, graph): (&mut Passes, &mut Graph),
        clip: ClipPath,
        (what, side): (SnapNumbers, SnapSide),
        (numbers, first, count): (Buffer, usize, usize),
    ) {
        let Some(order) = self.order.clone() else {
            return;
        };
        let (Ok(first), of) = (u32::try_from(first), count as u64) else {
            return self.refused.push((SnapPoint::Matter, SnapRefusal::Failed));
        };
        let most = u64::from(MOST_GROUPS * NUMBERS_GROUP).min(order.most_numbers / WORD);
        let words = of.min(most) as u32;
        let bytes = u64::from(words) * WORD;
        let reserved = Self::reserve(&order, passes, bytes);
        let taken = reserved.and_then(|(buffer, place)| -> Taken {
            let pipeline = passes.tool(SNAP_NUMBERS, "main");
            let pipeline = pipeline.map_err(|_| SnapRefusal::Failed)?;
            graph.compute(Compute {
                label: "Snapshot of physics".to_owned(),
                pipeline,
                inputs: Vec::new(),
                buffers: vec![numbers, buffer.clone()],
                parameters: bytes_of(&[first, words]).to_vec(),
                groups: [words.div_ceil(NUMBERS_GROUP), 1, 1],
            });
            graph.hold(&buffer);
            Ok((buffer, place))
        });
        let words = u64::from(words);
        let content = SnapContent::Numbers {
            what,
            side,
            words,
            of,
        };
        self.note((SnapPoint::Matter, clip), content, taken);
    }

    fn note(&mut self, (point, clip): (SnapPoint, ClipPath), content: SnapContent, taken: Taken) {
        match taken {
            Ok((buffer, taken)) => self.pieces.push(Snap {
                point,
                clip,
                content,
                buffer,
                taken,
            }),
            Err(why) => self.refused.push((point, why)),
        }
    }

    /// Кадр ушёл к видеокарте: заказ исполнен.
    pub(super) fn finish(
        &mut self,
        passes: &Passes,
        submission: Submission,
        (frame, at): (FrameTrace, MediaTime),
    ) -> Option<Arc<FrameSnaps>> {
        self.order.take()?;
        Some(Arc::new(FrameSnaps {
            frame,
            at,
            pieces: std::mem::take(&mut self.pieces),
            refused: std::mem::take(&mut self.refused),
            gpu: passes.gpu().clone(),
            submission,
        }))
    }
}

impl FrameRenderer {
    /// Снимает ближайший показанный кадр изнутри. `None` — не снимать ничего. Картинку это не меняет.
    pub fn snap_next(&mut self, order: Option<Arc<SnapOrder>>) {
        self.snaps.order = order;
    }

    /// Кадр файла сразу после декодера, в своём настоящем размере и до единой правки.
    pub(super) fn snap_source(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: u64,
        source: &SourcePicture,
    ) {
        let Some(path) = self.snaps.wanted(SnapPoint::Source, assembly, clip) else {
            return;
        };
        let (width, height) = source.stored_size();
        let side = |length: f64| (length.round() as u32).max(1);
        let size = PixelSize {
            width: side(width),
            height: side(height),
        };
        let graph = &mut assembly.graph;
        let first = source.develop(graph, size);
        let mut chain = Chain::from_source(first, size, source.tone());
        // Проявка ради снимка — не стадия кадра: в путь цвета она не идёт.
        let light = self
            .passes
            .unnoted(|passes| chain.settle_as(passes, graph, Space::Light));
        match light {
            Ok(light) => self.snaps.picture(
                (&mut self.passes, graph),
                (SnapPoint::Source, path),
                (light.image, SnapColour::Light),
            ),
            Err(_) => self
                .snaps
                .refused
                .push((SnapPoint::Source, SnapRefusal::Failed)),
        }
    }

    /// Готовая картинка или маска клипа.
    pub(super) fn snap_image(
        &mut self,
        assembly: &mut Assembly<'_>,
        (point, clip): (SnapPoint, u64),
        image: Option<Image>,
    ) {
        let Some(image) = image else {
            return;
        };
        let Some(path) = self.snaps.wanted(point, assembly, clip) else {
            return;
        };
        let colour = match point {
            SnapPoint::Mask => SnapColour::Coverage,
            _ => SnapColour::Screen,
        };
        self.snaps.picture(
            (&mut self.passes, &mut assembly.graph),
            (point, path),
            (image, colour),
        );
    }

    /// Числа расчёта на записи перед показанным мгновением и после него.
    pub(super) fn snap_matter(
        &mut self,
        assembly: &mut Assembly<'_>,
        clip: u64,
        matter: Option<&Matter>,
    ) {
        let Some(matter) = matter else {
            return;
        };
        let Some(path) = self.snaps.wanted(SnapPoint::Matter, assembly, clip) else {
            return;
        };
        let (what, moments) = match matter {
            Matter::Grains { flow, .. } => {
                let (corner, sides) = (flow.corner, flow.sides);
                let moments = [&flow.before, &flow.after];
                let ranges = moments.map(|moment| (moment, flow.range(moment)));
                (SnapNumbers::Grains { corner, sides }, ranges)
            }
            Matter::Gas { flow, .. } => {
                let size = flow.size;
                let what = if flow.burns {
                    SnapNumbers::Flame { size }
                } else {
                    SnapNumbers::Smoke { size }
                };
                let moments = [&flow.before, &flow.after];
                (what, moments.map(|moment| (moment, flow.range(moment))))
            }
        };
        let sides = [SnapSide::Before, SnapSide::After];
        for (((tape, _), range), side) in moments.into_iter().zip(sides) {
            match tape.buffer() {
                Ok(numbers) => self.snaps.numbers(
                    (&mut self.passes, &mut assembly.graph),
                    path.clone(),
                    (what, side),
                    (numbers, range.start, range.len()),
                ),
                Err(_) => self
                    .snaps
                    .refused
                    .push((SnapPoint::Matter, SnapRefusal::Failed)),
            }
        }
    }

    /// Готовый кадр, каким его получит окно.
    pub(super) fn snap_frame(&mut self, graph: &mut Graph, screen: Image) {
        let order = self.snaps.order.as_ref();
        if order.is_some_and(|order| order.points.contains(&SnapPoint::Frame)) {
            self.snaps.picture(
                (&mut self.passes, graph),
                (SnapPoint::Frame, ClipPath::new()),
                (screen, SnapColour::Screen),
            );
        }
    }
}

/// Уменьшенный размер: длинная сторона не больше `longest`, пропорции прежние. Крупнее, чем есть, снимок не станет.
fn shrunk(from: PixelSize, longest: u32) -> PixelSize {
    let side = from.width.max(from.height).max(1);
    let fitted = |length: u32| {
        let wide = u64::from(length) * u64::from(longest.min(side));
        // Не длиннее исходной стороны, поэтому помещается в её же тип.
        (wide.div_ceil(side.into()) as u32).clamp(1, length.max(1))
    };
    PixelSize {
        width: fitted(from.width),
        height: fitted(from.height),
    }
}

const fn pixel_of(format: Format) -> SnapPixel {
    match format {
        Format::Rgba8 | Format::Bgra8 => SnapPixel::Rgba8,
        Format::R8 | Format::R16 | Format::R16Float => SnapPixel::R16Float,
        Format::Rg8 | Format::Rg16 | Format::Rgba16 | Format::Rgba16Float | Format::Rgba32Float => {
            SnapPixel::Rgba16Float
        }
    }
}

/// Номер вида точки в `snap.wgsl`.
const fn number_of(pixel: SnapPixel) -> u32 {
    match pixel {
        SnapPixel::Rgba8 => 0,
        SnapPixel::Rgba16Float => 1,
        SnapPixel::R16Float => 2,
    }
}

#[cfg(test)]
#[path = "snaps_tests.rs"]
mod tests;
