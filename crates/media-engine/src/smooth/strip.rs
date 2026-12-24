//! Кадры файла подряд. Здесь решается, между какими двумя рисовать и стоит ли вообще: через склейку рисовать
//! нечего, а повторённый кадр — не остановка, а дыра.
use super::SmoothLook;
use crate::{
    error::{EngineError, Result},
    render::{FrameRenderer, OriginalFrame, RenderPace},
    time::MediaTime,
    timeline::PixelSize,
};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice, Texture};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::Duration,
};

// Числа ниже — свойства видео, а не вкус: их намерили на роликах. Человек выбирает, искать ли склейки и повторы.

/// Клеток, по которым сравнивают кадры.
const ACROSS: u32 = 32;
const DOWN: u32 = 18;
const CELLS: usize = (ACROSS * DOWN) as usize;
/// Если ни одна клетка не изменилась сильнее, это один и тот же кадр. Меньше половины ступени восьми бит: сжатый
/// повтор отличается только округлением, а у живой съёмки шевелится хотя бы зерно.
const SAME_CELL: f32 = 0.0016;
/// Перемена всей картинки слабее этой склейкой не бывает, как бы тихо ни было вокруг.
const LEAST_CUT: f32 = 0.035;
/// Ближе этого, в долях пути между кадрами, показывают сам кадр: глаз разницы не увидит.
const SNAP: f64 = 0.02;
/// Дольше исправная видеокарта не сравнивает.
const PATIENCE: Duration = Duration::from_secs(20);
/// Запас в кадрах перед первым нужным: чтобы узнать склейку, надо видеть, как менялось до неё.
const BEFORE: i64 = 4;

/// Кадр файла, который отличается от прошлого.
struct Taken {
    from: MediaTime,
    /// Когда файл показывает следующий кадр, хотя бы и повтор.
    until: Option<MediaTime>,
    picture: Texture,
    /// Насколько вся картинка изменилась с прошлого кадра. `None` — прошлого не видели.
    jump: Option<f32>,
    /// Тот же кадр, что и прошлый: на экране остановка.
    is_same: bool,
}

/// Что стоит в нужный момент.
pub(super) enum Spot {
    Real(MediaTime, Texture),
    /// Два соседних кадра и доля пути между ними.
    Between([Texture; 2], f32),
}

pub(super) struct Strip {
    gpu: Gpu,
    renderer: FrameRenderer,
    file: PathBuf,
    size: PixelSize,
    original: OriginalFrame,
    look: SmoothLook,
    judge: Judge,
    /// От прежнего к новому. Первый виден в последний спрошенный момент.
    taken: VecDeque<Taken>,
    /// Последний прочитанный кадр, хотя бы и повтор.
    last_from: MediaTime,
    /// Сколько повторов подряд пропущено.
    skipped: u32,
    next: Option<MediaTime>,
}

impl Strip {
    /// Открывает файл немного раньше момента `at`. `longest` — длинная сторона готовых кадров.
    pub(super) fn open(
        gpu: &Gpu,
        file: &Path,
        look: SmoothLook,
        at: MediaTime,
        longest: u32,
    ) -> Result<Self> {
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let frame = renderer.footage_frame(file, at)?;
        let own = frame
            .until
            .map_or(0, |until| until.ticks() - frame.from.ticks());
        let before = MediaTime::from_ticks((frame.from.ticks() - own * BEFORE).max(0));
        let frame = if before < frame.from {
            renderer.footage_frame(file, before)?
        } else {
            frame
        };
        let Some(original) = frame.original else {
            return Err(EngineError::InvalidRequest(
                "у файла есть прозрачность, а плавные кадры её не хранят".into(),
            ));
        };
        let size = fitted(original.size(), longest);
        let picture = renderer.packed_picture(&frame, size)?;
        let mut judge = Judge::new(gpu)?;
        // Сравнение с самим собой запоминает клетки первого кадра.
        judge.compare(gpu, [&picture, &picture])?;
        Ok(Self {
            gpu: gpu.clone(),
            renderer,
            file: file.to_owned(),
            size,
            original,
            look,
            judge,
            last_from: frame.from,
            next: frame.until,
            taken: VecDeque::from([Taken {
                from: frame.from,
                until: frame.until,
                picture,
                jump: None,
                is_same: false,
            }]),
            skipped: 0,
        })
    }

    pub(super) const fn original(&self) -> OriginalFrame {
        self.original
    }

    /// Размер готовых кадров.
    pub(super) const fn size(&self) -> PixelSize {
        self.size
    }

    /// Что видно в момент `at`. Моменты спрашивают по порядку. `step` — сколько файла проходит за кадр монтажа,
    /// `snap` — насколько близкий к моменту кадр файла годится сам, в долях пути между кадрами.
    pub(super) fn spot(&mut self, at: MediaTime, step: i64, snap: f64) -> Result<Spot> {
        self.reach(at)?;
        let [own, next] = [0, 1].map(|place| self.taken.get(place));
        let Some(own) = own else {
            return Err(EngineError::decode(&self.file, "нет ни одного кадра"));
        };
        let real = |taken: &Taken| Spot::Real(taken.from, taken.picture.clone());
        let Some(next) = next else {
            return Ok(real(own));
        };
        let spacing = next.from.saturating_sub(own.from).ticks();
        if spacing <= 0 || next.is_same || self.is_cut() {
            return Ok(real(own));
        }
        // У монтажа и файла почти одна частота: 30 и 29,97. Кадры разъезжаются медленно, и рисовать ради этого
        // весь ролик незачем.
        let native = own.until.map(|until| until.ticks() - own.from.ticks());
        let is_even = (step.abs() - spacing).abs() * 100 < spacing;
        if native == Some(spacing) && is_even {
            return Ok(real(own));
        }
        let share = at.saturating_sub(own.from).ticks() as f64 / spacing as f64;
        let snap = snap.max(SNAP);
        Ok(if share <= snap {
            real(own)
        } else if share >= 1.0 - snap {
            real(next)
        } else {
            let pair = [own.picture.clone(), next.picture.clone()];
            Spot::Between(pair, share as f32)
        })
    }

    /// Сколько файл показывает кадр, который виден в последний спрошенный момент.
    pub(super) fn spacing(&self) -> i64 {
        let own = self.taken.front();
        own.and_then(|own| Some(own.until?.ticks() - own.from.ticks()))
            .unwrap_or_default()
    }

    /// Стоит ли склейка между первыми двумя кадрами: картинка сменилась куда резче, чем до и после.
    fn is_cut(&self) -> bool {
        let jump = |place: usize| self.taken.get(place).and_then(|taken| taken.jump);
        let Some(own) = jump(1).filter(|_| self.look.cut_jump > 0.0) else {
            return false;
        };
        let around = jump(0).into_iter().chain(jump(2)).fold(0.0, f32::max);
        own > LEAST_CUT && own > around * self.look.cut_jump
    }

    /// Читает файл, пока не станет ясно, что стоит вокруг момента `at`.
    pub(super) fn reach(&mut self, at: MediaTime) -> Result<()> {
        // Нужен кадр после момента `at` и ещё один за ним: по нему видно склейку.
        loop {
            while self.taken.get(1).is_some_and(|next| next.from <= at) {
                self.taken.pop_front();
            }
            if self.taken.iter().filter(|taken| taken.from > at).count() >= 2 {
                return Ok(());
            }
            let Some(next) = self.next.take() else {
                return Ok(());
            };
            let frame = self.renderer.footage_frame(&self.file, next)?;
            // Файл кончился: читатель удерживает последний кадр.
            if frame.from <= self.last_from {
                return Ok(());
            }
            self.last_from = frame.from;
            self.next = frame.until;
            let picture = self.renderer.packed_picture(&frame, self.size)?;
            let Some(last) = self.taken.back() else {
                return Ok(());
            };
            let change = self.judge.compare(&self.gpu, [&last.picture, &picture])?;
            if change.is_same && self.skipped < self.look.repeats {
                self.skipped += 1;
                continue;
            }
            self.skipped = 0;
            self.taken.push_back(Taken {
                from: frame.from,
                until: frame.until,
                picture,
                jump: Some(change.jump),
                is_same: change.is_same,
            });
        }
    }
}

/// Размер готового кадра. Кодер принимает только чётные стороны.
fn fitted(PixelSize { width, height }: PixelSize, longest: u32) -> PixelSize {
    let share = f64::from(longest) / f64::from(width.max(height).max(1));
    let side = |side: u32| {
        let exact = f64::from(side) * share.min(1.0);
        ((exact / 2.0).round() as u32 * 2).max(2)
    };
    PixelSize {
        width: side(width),
        height: side(height),
    }
}

/// Насколько кадр не похож на прошлый.
struct Change {
    /// Как сильно в среднем изменились клетки.
    jump: f32,
    is_same: bool,
}

/// Сравнивает кадры на видеокарте по клеткам.
struct Judge {
    pipeline: ComputePipeline,
    cells: Buffer,
    /// Средний цвет клеток прошлого кадра.
    known: Vec<[f32; 4]>,
}

impl Judge {
    fn new(gpu: &Gpu) -> Result<Self> {
        let wgsl = format!(
            "const ACROSS = {ACROSS}u;\nconst DOWN = {DOWN}u;\n{}",
            include_str!("shaders/compare.wgsl")
        );
        Ok(Self {
            pipeline: gpu.create_compute_pipeline(&ComputeSpec {
                label: "smooth/compare",
                wgsl: &wgsl,
                entry: "main",
            })?,
            cells: gpu.create_storage(Purpose::Table, (CELLS * size_of::<[f32; 4]>()) as u64)?,
            known: Vec::new(),
        })
    }

    /// Сравнивает `next` с прошлым показанным кадром `last`.
    fn compare(&mut self, gpu: &Gpu, [last, next]: [&Texture; 2]) -> Result<Change> {
        let mut recorder = gpu.recorder()?;
        let span = recorder.begin_span("Плавные кадры: сравнение");
        recorder.dispatch(&Dispatch {
            pipeline: &self.pipeline,
            textures: &[last, next],
            buffers: &[&self.cells],
            parameters: &[],
            groups: [ACROSS.div_ceil(8), DOWN.div_ceil(8), 1],
        })?;
        recorder.end_span(span);
        let whole = Slice {
            buffer: &self.cells,
            offset: 0,
        };
        let order = recorder.download(whole, self.cells.size())?;
        let submission = recorder.submit()?;
        let cells: &[[f32; 4]] = bytemuck::cast_slice(order.read(gpu, submission, PATIENCE)?);
        let is_same = cells.iter().all(|[.., change]| *change < SAME_CELL);
        let pairs = self.known.iter().zip(cells);
        let moved = pairs.map(|(last, next)| {
            let channels = last.iter().zip(next).take(3);
            channels.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
        });
        let jump = moved.sum::<f32>() / CELLS as f32;
        // Повтор прошлого кадра прежние клетки не меняет, а копить его погрешности незачем.
        if !is_same || self.known.is_empty() {
            self.known = cells.to_vec();
        }
        Ok(Change { jump, is_same })
    }
}
