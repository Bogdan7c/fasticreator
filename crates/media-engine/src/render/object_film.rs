//! Плёнки одного вырезанного предмета в видеопамяти: кадр, его соседи и сдвиги между ними.
use super::{
    mask::MASK_FORMAT,
    object_mask::Moments,
    passes::{Inputs, Passes, Shader},
};
use crate::{
    cutouts::{Films, LONGEST_MOVE, OpenFilm, moves_table},
    error::Result,
    time::{MediaRange, MediaTime},
    timeline::Cutout,
};
use gpu::{Format, Gpu, Graph, Image, Purpose, Size, Texture};
use std::{path::Path, sync::Arc};

/// Столько показов картинка ждёт, что понадобится снова: следующий кадр берёт почти все те же.
const SPARE_SHOWS: u64 = 2;

pub(super) struct Known {
    cutout: Arc<Cutout>,
    films: Films,
    rough: Option<OpenFilm>,
    fine: Option<OpenFilm>,
    moves: Option<OpenFilm>,
    frames: Vec<Frame>,
    tables: Vec<Table>,
    used_at: u64,
}

/// Маска одного кадра файла.
#[derive(Clone)]
struct Frame {
    seen: MediaRange,
    /// Лучше уже не будет: форма без края подменяет её, пока край не готов.
    is_final: bool,
    texture: Texture,
    used_at: u64,
}

/// Сдвиги кадра к обоим соседям.
#[derive(Clone)]
struct Table {
    from: MediaTime,
    nodes: Size,
    texture: Texture,
    used_at: u64,
}

impl Known {
    pub(super) const fn new(cutout: Arc<Cutout>, films: Films) -> Self {
        Self {
            cutout,
            films,
            rough: None,
            fine: None,
            moves: None,
            frames: Vec::new(),
            tables: Vec::new(),
            used_at: 0,
        }
    }

    pub(super) const fn cutout(&self) -> &Arc<Cutout> {
        &self.cutout
    }

    pub(super) const fn used_at(&self) -> u64 {
        self.used_at
    }

    /// Предмет понадобился кадру с этим номером.
    pub(super) fn begin(&mut self, show: u64) {
        self.used_at = show;
        self.frames.retain(|it| it.used_at + SPARE_SHOWS >= show);
        self.tables.retain(|it| it.used_at + SPARE_SHOWS >= show);
    }

    /// Маска показанной картинки. `quiet` — насколько успокоить край. `None` — предмет здесь ещё не вырезан.
    pub(super) fn picture(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        moments: &Moments,
        quiet: f64,
    ) -> Result<Option<Image>> {
        let mut mixed: Option<(Image, Size)> = None;
        for (moment, share) in moments {
            let Some((next, size)) = self.one(passes, graph, *moment, quiet)? else {
                return Ok(None);
            };
            let before = mixed.filter(|(_, before)| *before == size);
            mixed = Some(match before {
                Some((before, _)) => {
                    let target = graph.canvas(size, MASK_FORMAT);
                    let numbers = [*share];
                    let request = Inputs {
                        label: "Mixed masks",
                        shader: Shader::MixedMasks,
                        target,
                        images: vec![before, next],
                        parameters: bytemuck::cast_slice(&numbers),
                    };
                    passes.add_inputs(graph, request)?;
                    (target, size)
                }
                // Форма и край разного размера не смешиваются: остаётся то, что позже.
                None => (next, size),
            });
        }
        Ok(mixed.map(|(image, _)| image))
    }

    /// Маска одного кадра файла.
    fn one(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        moment: MediaTime,
        quiet: f64,
    ) -> Result<Option<(Image, Size)>> {
        let gpu = passes.gpu().clone();
        let Some(own) = self.frame(&gpu, moment)? else {
            return Ok(None);
        };
        let size = own.texture.size();
        let plain = graph.external(&own.texture);
        if quiet <= 0.0 || !own.is_final {
            return Ok(Some((plain, size)));
        }
        let Some((before, after, table)) = self.around(&gpu, &own)? else {
            return Ok(Some((plain, size)));
        };
        let nodes = [table.nodes.width as f32, table.nodes.height as f32];
        // Сдвиги записаны в ширинах кадра. Клетки сетки квадратные, поэтому стороны кадра видны по ней.
        let longest = [LONGEST_MOVE, LONGEST_MOVE * nodes[0] / nodes[1]];
        let strength = quiet.min(1.0) as f32;
        // Размер параметров шейдера кратен восьми байтам, отсюда пустое число.
        let numbers = [nodes, longest, [strength, 0.0]];
        let target = graph.canvas(size, MASK_FORMAT);
        let mut images = vec![plain];
        images
            .extend([&before.texture, &after.texture, &table.texture].map(|it| graph.external(it)));
        let request = Inputs {
            label: "Quiet edge",
            shader: Shader::QuietEdge,
            target,
            images,
            parameters: bytemuck::cast_slice(numbers.as_flattened()),
        };
        passes.add_inputs(graph, request)?;
        Ok(Some((target, size)))
    }

    /// Кадр плёнки в видеопамяти: готовый с мягким краем или хотя бы форма.
    fn frame(&mut self, gpu: &Gpu, moment: MediaTime) -> Result<Option<Frame>> {
        let show = self.used_at;
        let known = self.frames.iter_mut().find(|it| it.seen.contains(moment));
        if let Some(known) = known.filter(|known| known.is_final) {
            known.used_at = show;
            return Ok(Some(known.clone()));
        }
        let best = self.films.fine.as_deref();
        let fine = best.and_then(|path| Some((opened(&mut self.fine, path, moment)?, true)));
        let found = match fine {
            Some(fine) => Some(fine),
            None => {
                let rough = opened(&mut self.rough, &self.films.rough, moment);
                rough.map(|film| (film, best.is_none()))
            }
        };
        let Some((film, is_final)) = found else {
            return Ok(None);
        };
        let Some((seen, cover)) = film.seen_at(moment).zip(film.cover_at(moment)) else {
            return Ok(None);
        };
        let size = Size::new(cover.width, cover.height);
        let row = cover.width as usize;
        let texture = gpu.upload_texture(Purpose::Table, size, Format::R8, &cover.points, row)?;
        let frame = Frame {
            seen,
            is_final,
            texture,
            used_at: show,
        };
        self.frames.retain(|it| !it.seen.contains(moment));
        self.frames.push(frame.clone());
        Ok(Some(frame))
    }

    /// Соседние кадры и сдвиги к ним. `None` — чего-то ещё нет или файл здесь кончается.
    fn around(&mut self, gpu: &Gpu, own: &Frame) -> Result<Option<(Frame, Frame, Table)>> {
        let MediaRange { start, end } = own.seen;
        let earlier = start.saturating_sub(MediaTime::from_ticks(1));
        if earlier == start {
            return Ok(None);
        }
        let Some(before) = self.frame(gpu, earlier)? else {
            return Ok(None);
        };
        let Some(after) = self.frame(gpu, end)? else {
            return Ok(None);
        };
        // У крайнего кадра файла соседа нет: на его месте он сам.
        let is_whole = before.is_final && after.is_final;
        if !is_whole || before.seen == own.seen || after.seen == own.seen {
            return Ok(None);
        }
        let table = self.table(gpu, before.seen.start, start)?;
        Ok(table.map(|table| (before, after, table)))
    }

    /// Сдвиги кадра, который начинается в `own`, к прошлому кадру и к следующему.
    fn table(&mut self, gpu: &Gpu, before: MediaTime, own: MediaTime) -> Result<Option<Table>> {
        let show = self.used_at;
        if let Some(known) = self.tables.iter_mut().find(|it| it.from == own) {
            known.used_at = show;
            return Ok(Some(known.clone()));
        }
        let mut grid =
            |moment| opened(&mut self.moves, &self.films.moves, moment)?.cover_at(moment);
        let Some((nodes, bytes)) = grid(before)
            .zip(grid(own))
            .and_then(|(before, own)| moves_table(&before, &own))
        else {
            return Ok(None);
        };
        let row = nodes.width as usize * 8;
        let table = Table {
            from: own,
            nodes,
            texture: gpu.upload_texture(Purpose::Table, nodes, Format::Rgba16, &bytes, row)?,
            used_at: show,
        };
        self.tables.push(table.clone());
        Ok(Some(table))
    }
}

/// Плёнка, на которой есть этот момент. Её, возможно, ещё пишут.
fn opened<'a>(
    film: &'a mut Option<OpenFilm>,
    path: &Path,
    moment: MediaTime,
) -> Option<&'a OpenFilm> {
    if film.is_none() {
        *film = OpenFilm::open(path);
    }
    let open = film.as_mut()?;
    if open.seen_at(moment).is_none() && !open.catch_up() {
        *film = None;
        return None;
    }
    film.as_ref().filter(|film| film.seen_at(moment).is_some())
}
