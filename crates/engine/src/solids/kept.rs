//! Посчитанная физика файлом: на другом компьютере и после перезапуска она та же, а не похожая.
//!
//! Файл узнают по отпечатку всего, что было на входе расчёта: предметов, их ручек, ключей и сил ([`shelf`](super::shelf)). В память видеокарты лента возвращается кусками, по мере того как до них
//! доходят, и у каждого куска сверяют сумму: испорченный кусок хуже, чем никакого.
#[cfg(any(test, feature = "test-support"))]
use super::shelved::{DocumentPrint, MontagePhysics};
use super::{
    head::{Head, Key, MARK, Origin, Place},
    health::{Health, Look, look_at, look_of, replaced},
    recording::{KeepFailure, Told},
    rig::Layout,
    shelf::{clips_of, key_of},
    track::{Counted, REEL_STEPS},
};
use crate::plan::World;
use flate2::{Compression, Crc, read::DeflateDecoder, write::DeflateEncoder};
use gpu::Gpu;
use media_engine::playback::Wake;
use physics::{PhysicsError, Reel, ReelShape};
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread::JoinHandle,
};

/// Больше описания, чем это, в файле быть не может: там по сотне байтов на шаг.
const MOST_HEAD: u64 = 256 * 1024 * 1024;

/// Столько читают между двумя вопросами, не пора ли бросить. Не настройка: ответ от этого не меняется.
const PORTION: usize = 4 * 1024 * 1024;

/// Открытый файл с посчитанной физикой.
#[derive(Debug)]
pub(super) struct KeptTape {
    path: PathBuf,
    head: Arc<Head>,
    health: Health,
    /// Каким он был, когда его открыли. Всё, что о нём сказано, сказано об этом файле, а не о том, который лежит под его именем теперь.
    look: Look,
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// Отдаёт прочитанное, если файл всё это время был тем, который открыли.
fn unchanged<Read>(file: &File, look: Look, read: Read) -> io::Result<Read> {
    (look_at(file)? == look)
        .then_some(read)
        .ok_or_else(replaced)
}

fn sum_of(bytes: &[u8]) -> u32 {
    let mut sum = Crc::new();
    sum.update(bytes);
    sum.sum()
}

/// Восемь байтов перед местом `end`, от конца файла.
fn number_before(file: &mut (impl Read + Seek), end: i64) -> io::Result<(u64, u64)> {
    let at = file.seek(SeekFrom::End(-end - 8))?;
    let mut number = [0; 8];
    file.read_exact(&mut number)?;
    Ok((u64::from_le_bytes(number), at))
}

impl KeptTape {
    /// Файл открывают один раз за сеанс, а дальше помнят: описание бывает и в мегабайт, а спрашивают о нём после каждой правки.
    pub(super) fn open(path: &Path, health: &Health) -> io::Result<Arc<Self>> {
        let file = File::open(path)?;
        let look = look_at(&file)?;
        let head = match health.opened(path, look) {
            Some(known) => known,
            None => {
                let head = Self::head_in(&file).and_then(|head| unchanged(&file, look, head));
                let head = head.inspect_err(|error| health.has_trouble(path, look, error))?;
                let head = Arc::new(head);
                health.is_opened(path, look, &head);
                head
            }
        };
        Ok(Arc::new(Self {
            path: path.to_owned(),
            head,
            health: health.clone(),
            look,
        }))
    }

    pub(super) fn read_head(path: &Path) -> io::Result<Head> {
        Self::head_in(&File::open(path)?)
    }

    fn head_in(file: &File) -> io::Result<Head> {
        let mut file = BufReader::new(file);
        let short = |error: io::Error| match error.kind() {
            io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidInput => broken("файл обрезан"),
            _ => error,
        };
        let mut mark = [0; 12];
        file.read_exact(&mut mark).map_err(short)?;
        if mark != *MARK {
            return Err(broken("файл другого формата"));
        }
        let (length, _) = number_before(&mut file, 0).map_err(short)?;
        let (sum, end) = number_before(&mut file, 8).map_err(short)?;
        if length > MOST_HEAD || length > end {
            return Err(broken("описание не на месте"));
        }
        file.seek(SeekFrom::Start(end - length))?;
        let mut packed = Vec::new();
        file.by_ref().take(length).read_to_end(&mut packed)?;
        if sum != u64::from(sum_of(&packed)) {
            return Err(broken("описание испорчено"));
        }
        let mut head = Vec::new();
        DeflateDecoder::new(&*packed)
            .take(MOST_HEAD)
            .read_to_end(&mut head)
            .map_err(|_| broken("описание испорчено"))?;
        let head = Head::parse(&head).ok_or_else(|| broken("описание испорчено"))?;
        let is_inside = |place: &Place| {
            let end_of_piece = place.start.checked_add(place.bytes);
            end_of_piece.is_some_and(|piece| piece <= end - length)
        };
        if !head.reels.iter().all(is_inside) {
            return Err(broken("куски не помещаются в файл"));
        }
        Ok(head)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) const fn look(&self) -> Look {
        self.look
    }

    /// Перестали ли ему верить, пока из него играли.
    pub(super) fn is_rejected(&self) -> bool {
        self.health.is_rejected(&self.path, self.look)
    }

    /// Прочесть не вышло. Испорченному больше не верят: пересчёт иначе нашёл бы его снова.
    fn note_trouble(&self, error: &io::Error) {
        self.health.has_trouble(&self.path, self.look, error);
    }

    /// Этот самый файл, открытый снова. Под его именем могли положить другой: описание у того своё, и по нашему его не читают.
    fn reopened(&self) -> io::Result<File> {
        let file = File::open(&self.path)?;
        unchanged(&file, self.look, ())?;
        Ok(file)
    }

    pub(super) fn steps(&self) -> &[Counted] {
        &self.head.steps
    }

    /// Чьё это падение по одному документу.
    pub(super) fn document(&self) -> &Key {
        &self.head.origin.document
    }

    /// То же ли это падение на бумаге.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn is_on_paper(&self, fall: u64) -> bool {
        self.head.layout == fall
    }

    /// По нынешнему ли документу этот файл узнают.
    pub(super) fn is_named_for(&self, world: &World) -> bool {
        self.head.key == key_of(world)
    }

    /// Чья это физика.
    pub(super) fn is_about_any(&self, clips: &[u64]) -> bool {
        let mut own = self.head.clips.iter();
        own.any(|clip| clips.binary_search(clip).is_ok())
    }

    pub(super) fn clips(&self) -> &[u64] {
        &self.head.clips
    }

    /// Тем ли решателем это посчитано, который считает здесь. Другой ответил бы иначе: продолжить за ним или выдать его ответ за нынешний нельзя.
    pub(super) fn is_solved_as_here(&self) -> bool {
        self.head.origin.solver == u64::from(physics::SOLVER)
    }

    /// Тот же ли решатель и столько ли в записи тел и шагов, сколько в этом мире.
    pub(super) fn fits(&self, layout: &Layout) -> bool {
        let (head, steps) = (&self.head, layout.steps());
        self.is_solved_as_here()
            && head.shape == layout.shape
            && head.first == layout.first
            && head.steps.len() == steps
            && head.reels.len() == steps.div_ceil(REEL_STEPS)
    }

    /// Собраны ли эти тела здесь же и точно так же.
    pub(super) fn is_laid_as(&self, layout: &Layout) -> bool {
        self.head.layout == layout.print
    }

    /// Записано ли здесь это самое падение. Одинаковых слов для этого мало: картинку под тем же именем могли заменить. Не уверены — значит, нет: посчитать заново можно всегда.
    pub(super) fn is_of(&self, key: &Key, layout: &Layout) -> bool {
        let is_same_body = || self.is_laid_as(layout) || self.has_shapes_of(layout);
        self.head.key == *key && self.fits(layout) && is_same_body()
    }

    fn has_shapes_of(&self, layout: &Layout) -> bool {
        self.head.origin.shapes.are_like(&layout.shapes)
    }

    /// Прочитать каждый кусок и сверить суммы. `false` — велели остановиться. Однажды проверенный файл второй раз не читают. Ответ — о том, что лежит под его именем и в миг ответа: положили другой —
    /// это отказ ([`is_replaced`](super::health::is_replaced)), и выбирают заново.
    pub(super) fn is_whole(&self, should_stop: &dyn Fn() -> bool) -> io::Result<bool> {
        let checked = if self.health.is_whole(&self.path, self.look) {
            Ok(true)
        } else {
            self.check(should_stop)
        };
        let checked = checked.and_then(|is_whole| {
            let is_here = !is_whole || look_of(&self.path) == Some(self.look);
            is_here.then_some(is_whole).ok_or_else(replaced)
        });
        match &checked {
            Ok(true) => self.health.is_whole_now(&self.path, self.look),
            Ok(false) => {}
            Err(error) => self.note_trouble(error),
        }
        checked
    }

    fn check(&self, should_stop: &dyn Fn() -> bool) -> io::Result<bool> {
        let mut file = self.reopened()?;
        let mut portion = vec![0; PORTION];
        for place in &self.head.reels {
            file.seek(SeekFrom::Start(place.start))?;
            let mut sum = Crc::new();
            let mut left = place.bytes;
            while left > 0 {
                if should_stop() {
                    return Ok(false);
                }
                let most = usize::try_from(left).unwrap_or(PORTION).min(PORTION);
                file.read_exact(&mut portion[..most])?;
                sum.update(&portion[..most]);
                left -= most as u64;
            }
            if sum.sum() != place.sum {
                return Err(broken("кусок испорчен"));
            }
        }
        unchanged(&file, self.look, true)
    }

    fn shape_of(&self, number: usize) -> ReelShape {
        let left = self.head.steps.len().saturating_sub(number * REEL_STEPS);
        ReelShape {
            steps: left.min(REEL_STEPS),
            ..self.head.shape
        }
    }

    /// Кусок ленты, каким его пишут на диск.
    fn unpacked(&self, number: usize) -> io::Result<Vec<u8>> {
        let reels = &self.head.reels;
        let place = *reels
            .get(number)
            .ok_or_else(|| broken("такого куска нет"))?;
        let shape = self.shape_of(number);
        let mut file = self.reopened()?;
        file.seek(SeekFrom::Start(place.start))?;
        let mut packed = Vec::new();
        file.take(place.bytes).read_to_end(&mut packed)?;
        if place.sum != sum_of(&packed) {
            return Err(broken("кусок испорчен"));
        }
        let mut whole = Vec::with_capacity(shape.bytes());
        DeflateDecoder::new(&*packed)
            .take(shape.bytes() as u64 + 1)
            .read_to_end(&mut whole)
            .map_err(|_| broken("кусок испорчен"))?;
        if whole.len() != shape.bytes() {
            return Err(broken("кусок другой длины"));
        }
        Ok(whole)
    }

    /// Переписывает то же самое падение для нынешнего документа: предметы перекрасили или переименовали, а тела и шаги прежние. Считать ничего не надо, и лента остаётся той же до байта. `false` —
    /// велели остановиться. `did` — какая доля переписана.
    pub(super) fn rewrite_for(
        &self,
        world: &World,
        (layout, document): (&Layout, Key),
        draft: &Path,
        should_stop: &dyn Fn() -> bool,
        did: &mut dyn FnMut(f32),
    ) -> io::Result<bool> {
        let mut file = DraftTape::create(draft)?;
        let mut source = self
            .reopened()
            .inspect_err(|error| self.note_trouble(error))?;
        for (number, place) in self.head.reels.iter().enumerate() {
            if should_stop() {
                return Ok(false);
            }
            source.seek(SeekFrom::Start(place.start))?;
            let mut packed = Vec::new();
            (&source).take(place.bytes).read_to_end(&mut packed)?;
            if place.sum != sum_of(&packed) {
                let error = broken("кусок испорчен");
                self.note_trouble(&error);
                return Err(error);
            }
            file.add(&packed)?;
            did((number + 1) as f32 / self.head.reels.len() as f32);
        }
        let head = Head {
            key: key_of(world),
            clips: clips_of(world),
            layout: layout.print,
            origin: Origin {
                document,
                solver: self.head.origin.solver,
                shapes: layout.shapes.clone(),
            },
            ..(*self.head).clone()
        };
        file.close(head)?;
        Ok(true)
    }

    /// Кусок ленты с диска в видеопамять.
    pub(super) fn reel(&self, gpu: &Gpu, number: usize) -> Result<Reel, KeptError> {
        let mut whole = self
            .unpacked(number)
            .inspect_err(|error| self.note_trouble(error))?;
        let shape = self.shape_of(number);
        gathered(&mut whole, shape);
        Ok(Reel::restored(gpu, shape, &whole)?)
    }
}

#[derive(Debug, thiserror::Error)]
pub(super) enum KeptError {
    #[error(transparent)]
    File(#[from] io::Error),
    #[error(transparent)]
    Physics(#[from] PhysicsError),
}

/// Сколько чисел в каждой части ленты приходится на один шаг. Узор осколков от шага не зависит.
fn strides(shape: ReelShape) -> impl Iterator<Item = (usize, usize)> {
    let sections = shape.sections();
    let [.., cells] = sections;
    let moving = sections.into_iter().take(4);
    let steps = shape.steps.max(1);
    moving
        .map(move |bytes| (bytes / 4, bytes / 4 / steps))
        .chain([(cells / 4, cells / 4)])
}

fn words(bytes: &mut [u8]) -> impl DoubleEndedIterator<Item = &mut [u8; 4]> {
    bytes.as_chunks_mut().0.iter_mut()
}

/// Оставляет от каждого шага только разницу с прошлым: за шаг почти ничего не меняется, и такое сжимается вдвое лучше.
fn spread(whole: &mut [u8], shape: ReelShape) {
    let mut rest = whole;
    for (count, stride) in strides(shape) {
        let (own, next) = rest.split_at_mut(count * 4);
        rest = next;
        let mut last = vec![0u32; stride];
        for (place, word) in words(own).enumerate() {
            let value = u32::from_le_bytes(*word);
            let before = std::mem::replace(&mut last[place % stride.max(1)], value);
            *word = value.wrapping_sub(before).to_le_bytes();
        }
    }
}

/// Обратное к [`spread`].
fn gathered(whole: &mut [u8], shape: ReelShape) {
    let mut rest = whole;
    for (count, stride) in strides(shape) {
        let (own, next) = rest.split_at_mut(count * 4);
        rest = next;
        let mut last = vec![0u32; stride];
        for (place, word) in words(own).enumerate() {
            let before = &mut last[place % stride.max(1)];
            *before = before.wrapping_add(u32::from_le_bytes(*word));
            *word = before.to_le_bytes();
        }
    }
}

/// Пишет ленту на диск в своём потоке: сжатие не должно задерживать расчёт.
pub(super) struct TapeWriter {
    /// Закроется очередь — писатель допишет конец файла и расскажет, чем кончилось.
    reels: SyncSender<Vec<u8>>,
    /// Писали не то: рассказывать не о чем.
    is_abandoned: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Чья лента и куда её писать.
pub(super) struct TapeOrder {
    /// Черновик: на своё место файл поставит тот, кто о нём попросил.
    pub(super) draft: PathBuf,
    key: Key,
    clips: Vec<u64>,
    layout: u64,
    first: i64,
    shape: ReelShape,
    steps: Vec<Counted>,
    origin: Origin,
}

impl TapeOrder {
    /// `document` — отпечаток того же падения по одному документу.
    pub(super) fn new(
        world: &World,
        (layout, steps): (&Layout, Vec<Counted>),
        document: Key,
        draft: PathBuf,
    ) -> Self {
        Self {
            draft,
            key: key_of(world),
            clips: clips_of(world),
            layout: layout.print,
            first: layout.first,
            shape: layout.shape,
            steps,
            origin: Origin {
                document,
                solver: u64::from(physics::SOLVER),
                shapes: layout.shapes.clone(),
            },
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl TapeOrder {
    /// Запись, в которой ничего не случилось.
    pub(super) fn on_paper(
        physics: &MontagePhysics,
        document: DocumentPrint,
        draft: &Path,
    ) -> Self {
        let step = Counted {
            print: 0,
            chain: 0,
            shown: 0,
            news: Default::default(),
        };
        Self {
            draft: draft.to_owned(),
            key: *physics.key(),
            clips: physics.clips(),
            layout: physics.fall_on_paper(),
            first: 0,
            shape: ReelShape {
                bodies: 1,
                steps: REEL_STEPS,
                shards: 0,
                grains: 0,
                gas: 0,
                waves: 0,
            },
            // Куска три: портят и один из них, и несколько.
            steps: vec![step; 2 * REEL_STEPS + 1],
            origin: Origin {
                document: document.0,
                solver: u64::from(physics::SOLVER),
                shapes: Default::default(),
            },
        }
    }

    /// Её куски. У каждого падения они свои.
    /// То же падение, но предметы вырезаны иначе.
    pub(super) fn outlined(self, layout: u64) -> Self {
        Self { layout, ..self }
    }

    pub(super) fn reels_on_paper(&self) -> impl Iterator<Item = Vec<u8>> {
        let steps = self.steps.chunks(REEL_STEPS);
        let shapes = steps.map(|steps| ReelShape {
            steps: steps.len(),
            ..self.shape
        });
        let ink = self.layout.to_le_bytes()[0];
        shapes.map(move |shape| vec![ink; shape.bytes()])
    }
}

/// Сколько кусков ждут записи, самое большее. Больше — больше памяти, а быстрее не станет.
pub(super) const QUEUED: usize = 2;

impl TapeWriter {
    /// `told` — кому рассказывать, `freed` зовут, когда писатель готов взять следующий кусок.
    pub(super) fn start(order: TapeOrder, told: &Arc<Told>, freed: &Wake) -> io::Result<Self> {
        let (reels, queue) = sync_channel::<Vec<u8>>(QUEUED);
        let (told, freed) = (told.clone(), freed.clone());
        let is_abandoned = Arc::new(AtomicBool::new(false));
        let is_left = is_abandoned.clone();
        let thread = std::thread::Builder::new()
            .name("fasticreator-keep-physics".into())
            .spawn(move || {
                let written = write_draft(&order, queue, &|| {
                    told.wrote_one();
                    freed();
                });
                if !is_left.load(Ordering::Acquire) {
                    told.finish(written.map_err(KeepFailure::from));
                    freed();
                }
            })?;
        Ok(Self {
            reels,
            is_abandoned,
            thread,
        })
    }

    /// `false` — писать уже некому: причина в отчёте.
    pub(super) fn add(&self, reel: Vec<u8>) -> bool {
        self.reels.send(reel).is_ok()
    }

    /// Бросает недописанное. Когда вернулись отсюда, черновик уже ничей, и начать в нём можно с начала.
    pub(super) fn abandon(self) {
        let Self {
            reels,
            is_abandoned,
            thread,
        } = self;
        is_abandoned.store(true, Ordering::Release);
        drop(reels);
        if thread.join().is_err() {
            eprintln!("Писатель физики упал");
        }
    }
}

pub(super) fn write_draft(
    order: &TapeOrder,
    reels: impl IntoIterator<Item = Vec<u8>>,
    wrote_one: &dyn Fn(),
) -> io::Result<()> {
    let mut file = DraftTape::create(&order.draft)?;
    for mut reel in reels {
        let left = order.steps.len() - (file.places.len() * REEL_STEPS).min(order.steps.len());
        let shape = ReelShape {
            steps: left.min(REEL_STEPS),
            ..order.shape
        };
        if reel.len() != shape.bytes() {
            return Err(broken("кусок ленты другой длины"));
        }
        spread(&mut reel, shape);
        let mut packed = DeflateEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(&reel)?;
        file.add(&packed.finish()?)?;
        wrote_one();
    }
    if file.places.len() != order.steps.len().div_ceil(REEL_STEPS) {
        return Err(broken("расчёт прервался"));
    }
    file.close(Head {
        key: order.key,
        clips: order.clips.clone(),
        layout: order.layout,
        first: order.first,
        shape: order.shape,
        steps: order.steps.clone(),
        reels: Vec::new(),
        origin: order.origin.clone(),
    })
}

/// Файл, который пишут: сначала куски, а когда известно, где какой лежит, — описание.
struct DraftTape {
    file: BufWriter<File>,
    at: u64,
    places: Vec<Place>,
}

impl DraftTape {
    fn create(path: &Path) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(MARK)?;
        Ok(Self {
            file,
            at: MARK.len() as u64,
            places: Vec::new(),
        })
    }

    /// Кладёт сжатый кусок.
    fn add(&mut self, packed: &[u8]) -> io::Result<()> {
        self.file.write_all(packed)?;
        self.places.push(Place {
            start: self.at,
            bytes: packed.len() as u64,
            sum: sum_of(packed),
        });
        self.at += packed.len() as u64;
        Ok(())
    }

    fn close(mut self, head: Head) -> io::Result<()> {
        let head = Head {
            reels: self.places,
            ..head
        };
        let mut packed = DeflateEncoder::new(Vec::new(), Compression::default());
        packed.write_all(&head.written())?;
        let packed = packed.finish()?;
        self.file.write_all(&packed)?;
        for number in [u64::from(sum_of(&packed)), packed.len() as u64] {
            self.file.write_all(&number.to_le_bytes())?;
        }
        self.file
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()
    }
}

/// Файл с тем же падением, каким его посчитал бы другой компьютер: предметы те же, а собраны они там иначе, и места у них другие. Здесь два первых куска меняются местами.
#[cfg(test)]
pub(super) fn counted_elsewhere(path: &Path) {
    let tape = KeptTape::open(path, &Health::default()).unwrap();
    let whole = |number: usize| {
        let mut reel = tape.unpacked(number).unwrap();
        gathered(&mut reel, tape.shape_of(number));
        reel
    };
    let mut reels: Vec<_> = (0..tape.head.reels.len()).map(whole).collect();
    reels.swap(0, 1);
    let head = (*tape.head).clone();
    let order = TapeOrder {
        draft: path.to_owned(),
        key: head.key,
        clips: head.clips,
        layout: !head.layout,
        first: head.first,
        shape: head.shape,
        steps: head.steps,
        origin: head.origin,
    };
    write_draft(&order, reels, &|| ()).unwrap();
}

/// Тот же файл, но считал его решатель с этим номером.
#[cfg(test)]
pub(super) fn solved_by(path: &Path, solver: u64) {
    let tape = KeptTape::open(path, &Health::default()).unwrap();
    let mut head = (*tape.head).clone();
    head.origin.solver = solver;
    let mut file = DraftTape::create(path.with_extension("draft").as_path()).unwrap();
    let bytes = std::fs::read(path).unwrap();
    for place in &tape.head.reels {
        let start = place.start as usize;
        file.add(&bytes[start..start + place.bytes as usize])
            .unwrap();
    }
    file.close(head).unwrap();
    std::fs::rename(path.with_extension("draft"), path).unwrap();
}

/// Одна ли и та же лента в двух файлах.
#[cfg(test)]
pub(super) fn has_the_same_reels(one: &Path, other: &Path) -> bool {
    let [one, other] = [one, other].map(|path| KeptTape::open(path, &Health::default()).unwrap());
    let count = one.head.reels.len();
    one.head.steps == other.head.steps
        && count == other.head.reels.len()
        && (0..count).all(|number| one.unpacked(number).unwrap() == other.unpacked(number).unwrap())
}

/// Портит в файле байт куска `number`.
#[cfg(test)]
pub(super) fn spoil(path: &Path, number: usize) {
    let place = KeptTape::read_head(path).unwrap().reels[number];
    let mut whole = std::fs::read(path).unwrap();
    whole[place.start as usize + 5] ^= 0x55;
    std::fs::write(path, whole).unwrap();
}

/// Описание с подменёнными числами обязано разобраться или отказаться.
#[cfg(test)]
pub(super) fn survives(whole: &[u8], path: &Path) {
    let head = KeptTape::read_head(path).unwrap();
    assert_eq!(Head::parse(&head.written()).as_ref(), Some(&head));
    let written = head.written();
    for place in 0..written.len().min(4000) {
        for wrong in [0x00, 0x7f, 0xff] {
            let mut changed = written.clone();
            changed[place] = wrong;
            let _ = Head::parse(&changed);
        }
    }
    for length in [0, 31, 40, written.len() - 1] {
        assert_eq!(Head::parse(&written[..length.min(written.len())]), None);
    }
    for place in (0..whole.len()).step_by(whole.len() / 200 + 1) {
        let mut changed = whole.to_vec();
        changed[place] ^= 0x55;
        std::fs::write(path, changed).unwrap();
        let _ = KeptTape::read_head(path);
    }
}
