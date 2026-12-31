//! Готовая склейка в кадре: нижние дорожки берутся с диска одной картинкой, остальные рисуются.
use super::{
    Assembly, Detail, FrameRenderer, LayerIssue, RenderedFrame, SCREEN_FORMAT,
    colour::Space,
    fusion::Chain,
    passes::{EMPTY_SLOTS, PassRequest, Shader, TRANSPARENT, WORKING_FORMAT},
    readers::Reading,
};
use crate::{
    decode::stream::Footage,
    error::Result,
    films::film_moment,
    journal::{Cache, Lookups},
    stacks::{Printer, StackGrid, StackPrint, StackShelf, SurveyedPart},
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use gpu::{Image, Load, Purpose, Submission, Texture};
use std::{collections::HashMap, sync::Arc};
use trace::FrameTrace;

/// Читатели склеек. Номера клипов до таких чисел не доходят. Куски чередуются, поэтому следующий
/// открывается, пока прежний ещё показан.
const STACK_READERS: [u64; 2] = [u64::MAX - 2, u64::MAX - 3];

/// Что известно о кусках монтажа, который сейчас показывают.
#[derive(Default)]
pub(super) struct StackPlan {
    timeline: Option<Arc<Timeline>>,
    printer: Printer,
    parts: HashMap<i64, SurveyedPart>,
    /// Сколько кадров взято готовыми с диска.
    pub(super) pictures_seen: Lookups,
}

impl StackPlan {
    /// Готовая склейка для момента `at`: отпечаток, сколько дорожек она заменяет и номер кадра в ней.
    fn ready(
        &mut self,
        timeline: &Arc<Timeline>,
        at: MediaTime,
        shelf: &StackShelf,
    ) -> Option<Ready> {
        let is_same = |known: &Arc<Timeline>| Arc::ptr_eq(known, timeline);
        if !self.timeline.as_ref().is_some_and(is_same) {
            // Файлы на диске тоже могли смениться: опрашиваем всё заново.
            *self = Self {
                timeline: Some(timeline.clone()),
                ..Self::default()
            };
        }
        if at >= timeline.duration {
            return None;
        }
        let (part, frame) = StackGrid::of(timeline).place(at);
        if !self.parts.contains_key(&part) {
            // Отпечаток снимают со всего куска. Пока расчёт до его конца не дошёл, готовой склейки быть не может, а кадр,
            // которому хватило бы и первых шагов, ждал бы последнего.
            let frames = StackGrid::of(timeline).frames_of(part, timeline.duration);
            if !timeline.is_known_for(&frames) {
                return None;
            }
        }
        let printer = &mut self.printer;
        let surveyed = self
            .parts
            .entry(part)
            .or_insert_with(|| SurveyedPart::of(printer, timeline, part));
        let (print, height) = surveyed.tallest_ready(shelf)?;
        Some(Ready {
            print,
            height,
            frame,
            reader: STACK_READERS[part.rem_euclid(STACK_READERS.len() as i64) as usize],
        })
    }
}

#[derive(Clone, Copy)]
struct Ready {
    print: StackPrint,
    height: usize,
    frame: usize,
    reader: u64,
}

/// Холст монтажа, ещё не положенный на чёрное.
pub(crate) struct CanvasFrame {
    pub(crate) texture: Texture,
    pub(crate) issues: Vec<LayerIssue>,
    pub(crate) submission: Submission,
}

impl FrameRenderer {
    /// То же, что [`Self::render`], но всё, что уже сведено на полке `shelf`, берётся оттуда.
    pub fn render_with_stacks(
        &mut self,
        timeline: &Arc<Timeline>,
        at: MediaTime,
        output: PixelSize,
        shelf: &StackShelf,
    ) -> Result<RenderedFrame> {
        let ready = self.stacks.ready(timeline, at, shelf);
        match &ready {
            Some(_) => self.stacks.pictures_seen.hit(),
            None => self.stacks.pictures_seen.miss(),
        }
        // Точному кадру склейка мельче экрана не годится.
        let small = |ready: &Ready| {
            let film = shelf.take(ready.print);
            film.is_none_or(|stack| stack.about.width < output.width.min(timeline.canvas.width))
        };
        let is_small = ready.as_ref().is_some_and(small);
        let Some(ready) = ready.filter(|_| !(is_small && self.detail == Detail::Exact)) else {
            return self.render(timeline, at, output);
        };
        let mut assembly = self.begin(timeline, at, output);
        let ground = match self.stack_picture(&mut assembly, ready, shelf) {
            Ok(Some(ground)) => ground,
            // Ролик могли удалить или испортить: кадр рисуется вживую, а ролик сделают снова.
            broken => {
                if let Err(error) = broken {
                    eprintln!("Готовые кадры не прочитаны: {error}");
                }
                shelf.lost(ready.print);
                self.readers.remove([ready.reader].as_slice());
                return self.render(timeline, at, output);
            }
        };
        let canvas = self.draw_tracks(&mut assembly, ground, ready.height)?;
        let mut frame = self.show(canvas, assembly, at, output)?;
        frame.is_rough |= is_small;
        frame.stacked = ready.height;
        Ok(frame)
    }

    /// Заранее открывает то, что понадобится в момент `at`: склейку, а над ней — файлы клипов.
    pub(crate) fn prepare_with_stacks(
        &mut self,
        timeline: &Arc<Timeline>,
        at: MediaTime,
        shelf: &StackShelf,
    ) {
        // Клип под готовым куском не читают, и понадобится он с того места, где кусок кончится.
        let grid = StackGrid::of(timeline);
        let entry = grid.range(grid.place(at).0, timeline.duration).start;
        let Some(ready) = self.stacks.ready(timeline, at, shelf) else {
            return self.prepare_montage(timeline, 0, at, entry, &[], false);
        };
        let key = [ready.reader];
        if let Some(stack) = shelf.take(ready.print) {
            let is_open = self.readers.get(key.as_slice());
            if !is_open.is_some_and(|open| open.reads(&stack.film)) {
                // Прежний хозяин места — позапрошлый кусок: он уже показан.
                self.opener.open(
                    &key,
                    &stack.film,
                    film_moment(ready.frame),
                    READING,
                    self.trace,
                );
            }
        }
        self.prepare_montage(timeline, ready.height, at, entry, &[], false);
    }

    /// `None` — кадра в ролике нет.
    fn stack_picture(
        &mut self,
        assembly: &mut Assembly<'_>,
        ready: Ready,
        shelf: &StackShelf,
    ) -> Result<Option<Image>> {
        let Some(stack) = shelf.take(ready.print) else {
            return Ok(None);
        };
        if ready.frame >= stack.about.frames {
            return Ok(None);
        }
        let moment = film_moment(ready.frame);
        let key = [ready.reader];
        let Some((source, _)) = self.source_picture(&key, &stack.film, moment, READING)? else {
            return Ok(None);
        };
        if let Some(open) = self.readers.get_mut(key.as_slice()) {
            open.awaited = false;
        }
        let size = assembly.scene.output;
        let first = source.develop(&mut assembly.graph, size);
        let mut chain = Chain::from_source(first, size, source.tone());
        let picture = chain.settle_as(&mut self.passes, &mut assembly.graph, Space::Screen)?;
        Ok(Some(picture.image))
    }

    /// Холст монтажа как есть, с пустыми местами: он нужен целиком и без округления до экрана.
    pub(crate) fn canvas_frame(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        size: PixelSize,
    ) -> Result<CanvasFrame> {
        let (canvas, mut assembly) = self.compose(timeline, at, size)?;
        let gpu = self.passes.gpu().clone();
        let texture = gpu.create_texture(Purpose::Picture, size.into(), WORKING_FORMAT)?;
        let target = assembly.graph.external(&texture);
        self.passes.add(
            &mut assembly.graph,
            PassRequest {
                label: "Whole canvas",
                shader: Shader::Copy,
                target,
                load: Load::Clear(TRANSPARENT),
                first: canvas,
                second: None,
                slots: &EMPTY_SLOTS,
            },
        )?;
        let Assembly { graph, issues, .. } = assembly;
        let report = graph.run(&gpu, &mut self.canvases, |_| {})?;
        self.finish_frame();
        Ok(CanvasFrame {
            texture,
            issues,
            submission: report.submission,
        })
    }

    /// Кладёт холст на чёрное и отдаёт картинку для экрана.
    pub(super) fn show(
        &mut self,
        canvas: Image,
        mut assembly: Assembly<'_>,
        at: MediaTime,
        output: PixelSize,
    ) -> Result<RenderedFrame> {
        let gpu = self.passes.gpu().clone();
        let screen = gpu.create_texture(Purpose::Picture, output.into(), SCREEN_FORMAT)?;
        let target = assembly.graph.external(&screen);
        self.passes.add(
            &mut assembly.graph,
            PassRequest {
                label: "To screen",
                shader: Shader::Screen,
                target,
                load: Load::Clear(TRANSPARENT),
                first: canvas,
                second: None,
                slots: &EMPTY_SLOTS,
            },
        )?;
        self.snap_frame(&mut assembly.graph, target);
        let Assembly {
            graph,
            issues,
            software_decoded,
            ..
        } = assembly;
        let report = graph.run(&gpu, &mut self.canvases, |_| {})?;
        self.finish_frame();
        let trace = FrameTrace {
            submission: Some(gpu.numbered(report.submission)),
            ..self.trace
        };
        Ok(RenderedFrame {
            texture: screen,
            size: output,
            at,
            issues,
            software_decoded,
            views: Vec::new(),
            stacked: 0,
            is_rough: self.is_rough,
            lacking: std::mem::take(&mut self.lacking),
            submission: Some(report.submission),
            trace,
            snaps: self
                .snaps
                .finish(&self.passes, report.submission, (trace, at)),
        })
    }

    pub(super) fn finish_frame(&mut self) {
        self.masks.finish_frame();
        self.texts.finish_frame();
        self.outlines.finish_frame();
        self.close_idle_readers();
        for (lookups, cache) in [
            (&mut self.pictures_seen, Cache::DecodedFrame),
            (&mut self.texts.pictures_seen, Cache::Title),
            (&mut self.masks.pictures_seen, Cache::Mask),
            (&mut self.stacks.pictures_seen, Cache::ReadyFrame),
            (&mut self.luts.tables_seen, Cache::ColorTable),
        ] {
            lookups.tell(cache, self.trace);
        }
    }
}

const READING: Reading = Reading {
    backward: false,
    blended: false,
    footage: Footage::Prepared,
};
