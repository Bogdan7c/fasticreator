//! Плёнки одного вырезанного предмета в видеопамяти: кадр, его соседи и сдвиги между ними.
use super::{
    mask::MASK_FORMAT,
    passes::{Inputs, Passes, Shader},
};
use crate::{
    cutouts::{Cover, Films, LONGEST_MOVE, OpenFilm, moves_table},
    error::Result,
    time::{MediaRange, MediaTime},
    timeline::Cutout,
};
use gpu::{Draw, Format, Gpu, Graph, Image, Purpose, Size, Texture};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// По скольким соседним кадрам с каждой стороны успокаивают край. По этому числу маски и готовят.
pub(crate) const QUIET_NEIGHBOURS: usize = 1;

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
    /// Кадры лучшей плёнки, распакованные заранее.
    unpacked: Vec<(MediaRange, Cover)>,
    /// Плёнка с кадром, который понадобился и не прочёлся.
    damaged: Option<PathBuf>,
    used_at: u64,
}

/// Маска одного кадра в видеопамяти.
pub(super) struct Pictured {
    pub(super) image: Image,
    pub(super) size: Size,
    /// Лучше уже не будет.
    pub(super) is_final: bool,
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
            unpacked: Vec::new(),
            damaged: None,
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

    /// Плёнка, кадр которой понадобился с прошлого вопроса и не прочёлся.
    pub(super) fn take_damaged(&mut self) -> Option<PathBuf> {
        self.damaged.take()
    }

    /// Маска одного кадра файла. `quiet` — насколько успокоить край. `None` — предмет здесь ещё не вырезан.
    pub(super) fn picture(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        moment: MediaTime,
        quiet: f64,
    ) -> Result<Option<Pictured>> {
        let gpu = passes.gpu().clone();
        let Some(own) = self.frame(&gpu, moment)? else {
            return Ok(None);
        };
        let size = own.texture.size();
        let plain = graph.external(&own.texture);
        let pictured = |image| Pictured {
            image,
            size,
            is_final: own.is_final,
        };
        if quiet <= 0.0 || !own.is_final {
            return Ok(Some(pictured(plain)));
        }
        let Some((before, after, table)) = self.around(&gpu, &own)? else {
            return Ok(Some(pictured(plain)));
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
            bands: Draw::WHOLE,
            places: Vec::new(),
        };
        passes.add_inputs(graph, request)?;
        Ok(Some(pictured(target)))
    }

    /// Распаковывает кадры этих моментов все сразу: распаковка стоит дороже всего остального, а кадры друг от друга
    /// не зависят. Чего ещё нет, того не ждёт. Длинная сторона маски — около `side`: крупнее силуэту не нужно, а
    /// возить мегабайты в видеопамять дольше, чем считать.
    pub(super) fn read_ahead(&mut self, moments: &[MediaTime], side: u32) {
        self.unpacked.clear();
        let path = self.films.fine.as_deref().unwrap_or(&self.films.rough);
        let place = if self.films.fine.is_some() {
            &mut self.fine
        } else {
            &mut self.rough
        };
        let mut wanted: Vec<(MediaRange, MediaTime)> = Vec::new();
        for moment in moments {
            let is_known = wanted.iter().any(|(seen, _)| seen.contains(*moment))
                || self.frames.iter().any(|frame| frame.seen.contains(*moment));
            let film = (!is_known).then(|| opened(place, path, *moment)).flatten();
            if let Some(seen) = film.and_then(|film| film.seen_at(*moment)) {
                wanted.push((seen, *moment));
            }
        }
        let Some(film) = place else {
            return;
        };
        let film = &*film;
        std::thread::scope(|scope| {
            let threads: Vec<_> = wanted
                .into_iter()
                .map(|(seen, moment)| {
                    // О порче скажет сам кадр, когда до него дойдёт очередь.
                    scope.spawn(move || Some((seen, film.cover_at(moment).ok()??.shrunk(side))))
                })
                .collect();
            let read = threads.into_iter().filter_map(|thread| thread.join().ok()?);
            self.unpacked.extend(read);
        });
    }

    /// Кадр плёнки в видеопамяти: готовый с мягким краем или хотя бы форма.
    fn frame(&mut self, gpu: &Gpu, moment: MediaTime) -> Result<Option<Frame>> {
        let show = self.used_at;
        let known = self.frames.iter_mut().find(|it| it.seen.contains(moment));
        if let Some(known) = known.filter(|known| known.is_final) {
            known.used_at = show;
            return Ok(Some(known.clone()));
        }
        let ready = self.unpacked.iter();
        let ready = ready
            .clone()
            .position(|(seen, _)| seen.contains(moment))
            .map(|place| self.unpacked.swap_remove(place));
        let (rough, spoiled) = (&self.films.rough, &mut self.damaged);
        let (best, film) = match &self.films.fine {
            Some(fine) => (fine, &mut self.fine),
            None => (rough, &mut self.rough),
        };
        let found = match ready.or_else(|| read(film, best, moment, spoiled)) {
            Some(best) => Some((best, true)),
            // Пока край не готов, видна хотя бы форма.
            None if self.films.fine.is_some() => {
                let rough = read(&mut self.rough, rough, moment, spoiled);
                rough.map(|rough| (rough, false))
            }
            None => None,
        };
        let Some(((seen, cover), is_final)) = found else {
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
        // Без сдвигов край просто не успокаивают: предмет от этого не меняется.
        let mut grid = |moment| {
            let film = opened(&mut self.moves, &self.films.moves, moment)?;
            film.cover_at(moment).ok()?
        };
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

/// Плёнка, дочитанная до этого момента, если он на ней уже есть. Её, возможно, ещё пишут.
fn caught_up<'a>(
    film: &'a mut Option<OpenFilm>,
    path: &Path,
    moment: MediaTime,
) -> Option<&'a mut OpenFilm> {
    if film.is_none() {
        *film = OpenFilm::open(path);
    }
    let open = film.as_mut()?;
    if open.seen_at(moment).is_none() && !open.catch_up() {
        *film = None;
    }
    film.as_mut()
}

/// Плёнка, на которой есть этот момент.
fn opened<'a>(
    film: &'a mut Option<OpenFilm>,
    path: &Path,
    moment: MediaTime,
) -> Option<&'a OpenFilm> {
    let film = caught_up(film, path, moment)?;
    film.seen_at(moment).is_some().then_some(film)
}

/// Кадр с плёнки. Испорченный — всё равно что неготовый, но сам он уже не появится, и о нём говорят через `damaged`.
fn read(
    film: &mut Option<OpenFilm>,
    path: &Path,
    moment: MediaTime,
    damaged: &mut Option<PathBuf>,
) -> Option<(MediaRange, Cover)> {
    let open = caught_up(film, path, moment)?;
    let found = match open.cover_at(moment) {
        // Его могли уже посчитать заново.
        Err(_) if open.look_again() => open.cover_at(moment),
        found => found,
    };
    match found {
        Ok(cover) => open.seen_at(moment).zip(cover),
        Err(_) => {
            *damaged = Some(path.to_owned());
            None
        }
    }
}
