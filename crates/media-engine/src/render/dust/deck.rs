//! Силуэты соседей в видеопамяти: по полю расстояний на каждый силуэт, который нужен расчёту.
//!
//! Поле лежит под отпечатком силуэта. Неподвижному предмету хватает одного, а у человека в кадре их столько, сколько
//! тридцатых долей секунды прожила самая старая частица.
use super::super::{
    Assembly, Backdrop, FrameRenderer, LayerIssue, Scene, letters, mask, matte, object_mask,
    passes::{Passes, TRANSPARENT, canvas},
    shapes,
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{Cutout, DustContent, PixelSize, Sight, ToldStep, VisualContent, cutouts_of},
};
use gpu::{Buffer, CanvasPool, Compute, Graph, Image, Purpose, Submission};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// Длинная сторона поля в ячейках: на кадре 1080p ячейка — пять пикселей. Край внутри неё считается по тому, сколько
/// её закрыто, поэтому частица садится точнее.
const LONG_SIDE: u32 = 384;

/// Слов перед ячейками поля: середина, площадь, рамка. То же число — в шейдерах.
const HEADER: u32 = 8;

/// Сторона плитки, которой шейдер собирает общие числа. То же число — в нём.
const TILE: u32 = 16;

/// Меньше полей не заводим: столько уходит на одну отправку шагов.
const LEAST_PLACES: u32 = 64;

/// Столько силуэтов рисуется одной отправкой: видеокарта между ними успевает показать окно.
const AT_ONCE: usize = 16;

/// Больше байтов силуэты одного облака не занимают. Не хватит — их нарисуют ещё раз, когда понадобятся.
const ROOM: u64 = 128 * 1024 * 1024;

const PATIENCE: Duration = Duration::from_secs(10);

/// Размер всех полей одного кадра проекта.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grid {
    pub(super) size: PixelSize,
    /// Сторона ячейки в пикселях проекта.
    pub(super) cell: f64,
}

impl Grid {
    fn of(project: PixelSize) -> Self {
        let longest = project.width.max(project.height).max(1);
        let cell = f64::from(longest) / f64::from(LONG_SIDE);
        // Две ячейки лежат в одном слове: строка обязана быть чётной.
        let side = |units: u32| ((f64::from(units) / cell / 2.0).ceil() as u32).max(8) * 2;
        Self {
            size: PixelSize {
                width: side(project.width),
                height: side(project.height),
            },
            cell,
        }
    }

    /// Слов в одном поле.
    pub(super) const fn words(self) -> u32 {
        HEADER + self.size.width * self.size.height / 2
    }

    /// Плиток, на которые шейдер делит поле.
    fn tiles(self) -> [u32; 2] {
        [self.size.width, self.size.height].map(|side| side.div_ceil(TILE))
    }

    /// Байтов под черновик: расстояния вдоль строк и восемь чисел на плитку.
    fn draft_bytes(self) -> u64 {
        let [across, down] = self.tiles();
        u64::from(self.size.width * self.size.height + across * down * 8) * 4
    }
}

struct Place {
    number: u32,
    used: u64,
}

struct Fields {
    grid: Grid,
    buffer: Buffer,
    draft: Buffer,
    count: u32,
    places: HashMap<u64, Place>,
}

/// Запас картинок для силуэтов. Свой он потому, что силуэты рисуются раньше кадра: чужая картинка, записанная в ещё
/// не отправленный кадр, была бы пустой.
#[derive(Default)]
struct Caches {
    texts: letters::TextCache,
    masks: mask::MaskCache,
    outlines: shapes::OutlineCache,
    objects: object_mask::ObjectCache,
}

impl Caches {
    fn swap(&mut self, renderer: &mut FrameRenderer) {
        std::mem::swap(&mut self.texts, &mut renderer.texts);
        std::mem::swap(&mut self.masks, &mut renderer.masks);
        std::mem::swap(&mut self.outlines, &mut renderer.outlines);
        std::mem::swap(&mut self.objects, &mut renderer.objects);
    }
}

#[derive(Default)]
pub(super) struct Deck {
    fields: Option<Fields>,
    caches: Caches,
    turn: u64,
    /// Последняя отправленная пачка.
    sent: Option<Submission>,
    /// Сколько силуэтов нарисовано: по этому числу тесты видят, что лишнего не рисовали.
    #[cfg(test)]
    pub(super) drawn: u64,
}

/// Чем рисуют силуэты.
pub(super) struct Easel<'a, 'timeline> {
    pub(super) renderer: &'a mut FrameRenderer,
    pub(super) pool: &'a mut CanvasPool,
    pub(super) scene: &'a Scene<'timeline>,
    pub(super) content: &'timeline DustContent,
    /// Что не удалось нарисовать.
    pub(super) issues: Vec<LayerIssue>,
}

/// Поля и их размер: то, что читают шаги.
pub(super) struct Shown<'a> {
    pub(super) buffer: &'a Buffer,
    pub(super) grid: Grid,
}

impl Deck {
    /// Готовит силуэты для шагов и ставит в записи их места.
    pub(super) fn settle(
        &mut self,
        easel: &mut Easel<'_, '_>,
        steps: &mut [ToldStep],
        find: impl Fn(u64) -> Option<Sight>,
    ) -> Result<Option<Shown<'_>>> {
        let mut wanted: Vec<u64> = steps.iter().flat_map(ToldStep::sights).collect();
        wanted.sort_unstable();
        wanted.dedup();
        if wanted.is_empty() {
            for step in steps {
                step.settle(|_| None);
            }
            return Ok(None);
        }
        self.turn += 1;
        self.make_places(easel, wanted.len())?;
        let missing = self.take_places(&wanted);
        for part in missing.chunks(AT_ONCE) {
            let part: Vec<_> = part
                .iter()
                .filter_map(|(print, place)| Some((find(*print)?, *place)))
                .collect();
            if let Err(error) = self.draw(easel, &part) {
                // Наполовину готовые поля дали бы чужой силуэт.
                self.fields = None;
                return Err(error);
            }
        }
        let Some(fields) = &self.fields else {
            return Ok(None);
        };
        for step in steps {
            step.settle(|print| fields.places.get(&print).map(|place| place.number));
        }
        Ok(Some(Shown {
            buffer: &fields.buffer,
            grid: fields.grid,
        }))
    }

    /// Готовит заранее место под столько силуэтов, сколько нужно всему пути: иначе они вытесняли бы друг друга.
    pub(super) fn expect(&mut self, easel: &Easel<'_, '_>, count: usize) -> Result<()> {
        if count > 0 {
            self.make_places(easel, count)?;
        }
        Ok(())
    }

    fn make_places(&mut self, easel: &Easel<'_, '_>, count: usize) -> Result<()> {
        let grid = Grid::of(easel.scene.timeline.canvas);
        let most = (ROOM / (u64::from(grid.words()) * 4)).max(u64::from(LEAST_PLACES)) as u32;
        let wanted = (count as u32)
            .max(LEAST_PLACES)
            .checked_next_power_of_two()
            .unwrap_or(most)
            .min(most);
        let fits = |fields: &Fields| fields.grid == grid && fields.count >= wanted;
        if self.fields.as_ref().is_some_and(fits) {
            return Ok(());
        }
        let gpu = easel.renderer.passes.gpu();
        let bytes = u64::from(grid.words()) * 4 * u64::from(wanted);
        self.fields = Some(Fields {
            grid,
            buffer: gpu.create_storage(Purpose::Simulation, bytes)?,
            draft: gpu.create_storage(Purpose::Simulation, grid.draft_bytes())?,
            count: wanted,
            places: HashMap::new(),
        });
        Ok(())
    }

    /// Занимает места под эти отпечатки. Отдаёт те, которых ещё не рисовали.
    fn take_places(&mut self, wanted: &[u64]) -> Vec<(u64, u32)> {
        let Some(fields) = &mut self.fields else {
            return Vec::new();
        };
        let mut missing = Vec::new();
        for print in wanted {
            match fields.places.get_mut(print) {
                Some(place) => place.used = self.turn,
                None => missing.push(*print),
            }
        }
        let mut free: Vec<u32> = {
            let mut is_taken = vec![false; fields.count as usize];
            for place in fields.places.values() {
                is_taken[place.number as usize] = true;
            }
            let numbers = (0..fields.count).rev();
            numbers
                .filter(|number| !is_taken[*number as usize])
                .collect()
        };
        if free.len() < missing.len() {
            // Уступают те, что нужны были раньше всех.
            let mut idle: Vec<(u64, u64)> = fields
                .places
                .iter()
                .filter(|(_, place)| place.used != self.turn)
                .map(|(print, place)| (place.used, *print))
                .collect();
            idle.sort_unstable();
            for (_, print) in idle.into_iter().take(missing.len() - free.len()) {
                free.extend(fields.places.remove(&print).map(|place| place.number));
            }
        }
        let used = self.turn;
        missing
            .into_iter()
            .zip(free.into_iter().rev())
            .map(|(print, number)| {
                fields.places.insert(print, Place { number, used });
                (print, number)
            })
            .collect()
    }

    /// Рисует силуэты и меряет в них расстояния. Одна отправка.
    fn draw(&mut self, easel: &mut Easel<'_, '_>, sights: &[(Sight, u32)]) -> Result<()> {
        let Some(fields) = &self.fields else {
            return Ok(());
        };
        #[cfg(test)]
        {
            self.drawn += sights.len() as u64;
        }
        let grid = fields.grid;
        let mut assembly = Assembly {
            scene: Scene {
                output: grid.size,
                backdrop: Backdrop::Unknown,
                ..easel.scene.clone()
            },
            graph: Graph::default(),
            issues: Vec::new(),
            software_decoded: Vec::new(),
            mattes: matte::DrawnMattes::default(),
        };
        self.caches.swap(easel.renderer);
        let drawn = silhouettes(easel, &mut assembly, sights);
        self.caches.swap(easel.renderer);
        let images = drawn?;
        let Assembly {
            mut graph, issues, ..
        } = assembly;
        for issue in issues {
            if !easel.issues.contains(&issue) {
                easel.issues.push(issue);
            }
        }
        for ((_, place), image) in sights.iter().zip(images) {
            measure(
                &mut easel.renderer.passes,
                &mut graph,
                fields,
                *place,
                image,
            )?;
        }
        graph.hold(&fields.buffer);
        let report = graph.run(easel.renderer.passes.gpu(), easel.pool, |_| {})?;
        // Видеокарта рисует эту пачку, пока процессор готовит следующую. Дальше убегать нельзя: очередь росла бы без
        // конца, и окно ждало бы её целиком.
        if let Some(before) = self.sent.replace(report.submission) {
            easel.renderer.passes.gpu().wait(before, PATIENCE)?;
        }
        Ok(())
    }
}

/// Картинки соседей в каждый из моментов, каждая на своём прозрачном холсте.
fn silhouettes<'timeline>(
    easel: &mut Easel<'_, 'timeline>,
    assembly: &mut Assembly<'timeline>,
    sights: &[(Sight, u32)],
) -> Result<Vec<Image>> {
    let renderer = &mut *easel.renderer;
    renderer.texts.begin_frame();
    renderer.masks.begin_frame();
    renderer.outlines.begin_frame();
    renderer.objects.begin_frame();
    renderer
        .objects
        .read_ahead(&cutouts_in(easel.content, sights), LONG_SIDE)?;
    let mut images = Vec::new();
    for (sight, _) in sights {
        assembly.scene.at = sight.at;
        let mut picture = canvas(&mut assembly.graph, assembly.scene.output);
        assembly.graph.clear(picture, TRANSPARENT);
        for track in easel.content.neighbours().seen_as(sight.role) {
            picture = renderer.draw_track(assembly, picture, track)?;
        }
        images.push(picture);
    }
    renderer.texts.finish_frame();
    renderer.masks.finish_frame();
    renderer.outlines.finish_frame();
    Ok(images)
}

/// Какие кадры масок понадобятся этим силуэтам.
fn cutouts_in(content: &DustContent, sights: &[(Sight, u32)]) -> Vec<(Arc<Cutout>, MediaTime)> {
    let mut wanted = Vec::new();
    for (sight, _) in sights {
        let tracks = content.neighbours().seen_as(sight.role).iter();
        let clips = tracks.flat_map(|track| &track.clips);
        for clip in clips.filter(|clip| clip.range.contains(sight.at)) {
            let VisualContent::Plate(plate) = &clip.content else {
                continue;
            };
            let passed = sight.at.saturating_sub(clip.range.start);
            let moment = plate.segment.source_time(passed);
            for takes in cutouts_of(clip) {
                wanted.extend(takes.at(moment).map(|(cutout, _)| (cutout.clone(), moment)));
            }
        }
    }
    wanted
}

/// Поля те же, что у `Field` в `dust_field.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Order {
    size: [u32; 2],
    start: u32,
    cell: f32,
}

/// Три прохода: вдоль строк, поперёк них и общие числа силуэта.
fn measure(
    passes: &mut Passes,
    graph: &mut Graph,
    fields: &Fields,
    place: u32,
    silhouette: Image,
) -> Result<()> {
    let Grid { size, cell } = fields.grid;
    let [across, down] = fields.grid.tiles();
    let order = Order {
        size: [size.width, size.height],
        start: place * fields.grid.words(),
        cell: cell as f32,
    };
    for (entry, groups) in [
        ("along_rows", [across, down, 1]),
        (
            "down_columns",
            [size.width.div_ceil(16), size.height.div_ceil(8), 1],
        ),
        ("sum_up", [1, 1, 1]),
    ] {
        graph.compute(Compute {
            label: "Silhouette".to_owned(),
            pipeline: passes.dust_field(entry)?,
            inputs: vec![silhouette],
            buffers: vec![fields.draft.clone(), fields.buffer.clone()],
            parameters: bytemuck::bytes_of(&order).to_vec(),
            groups,
        });
    }
    Ok(())
}
