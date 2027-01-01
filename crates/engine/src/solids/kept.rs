//! Посчитанная физика файлом: на другом компьютере и после перезапуска она та же, а не похожая.
//!
//! Файл узнают по отпечатку всего, что было на входе расчёта: предметов, их ручек, ключей и сил ([`shelf`](super::shelf)). В память видеокарты лента возвращается кусками, по мере того как до них
//! доходят, и у каждого куска сверяют сумму: испорченный кусок хуже, чем никакого.
#[cfg(any(test, feature = "test-support"))]
use super::shelved::{DocumentPrint, MontagePhysics};
use super::{
    head::{Edition, Head, Key, Origin, Place},
    health::Health,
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
        mpsc::{SyncSender, sync_channel},
    },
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
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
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
        let head = match health.opened(path) {
            Some(known) => known,
            None => {
                let head = Arc::new(Self::read_head(path)?);
                health.is_opened(path, &head);
                head
            }
        };
        Ok(Arc::new(Self {
            path: path.to_owned(),
            head,
            health: health.clone(),
        }))
    }

    pub(super) fn read_head(path: &Path) -> io::Result<Head> {
        let mut file = BufReader::new(File::open(path)?);
        let short = |error: io::Error| match error.kind() {
            io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidInput => broken("файл обрезан"),
            _ => error,
        };
        let mut mark = [0; 12];
        file.read_exact(&mut mark).map_err(short)?;
        let edition = Edition::of(&mark).ok_or_else(|| broken("файл другого формата"))?;
        let (length, end) = number_before(&mut file, 0).map_err(short)?;
        let (sum, end) = match edition {
            Edition::First => (None, end),
            Edition::Second => {
                let (sum, end) = number_before(&mut file, 8).map_err(short)?;
                (Some(sum), end)
            }
        };
        if length > MOST_HEAD || length > end {
            return Err(broken("описание не на месте"));
        }
        file.seek(SeekFrom::Start(end - length))?;
        let mut packed = Vec::new();
        file.by_ref().take(length).read_to_end(&mut packed)?;
        if sum.is_some_and(|sum| sum != u64::from(sum_of(&packed))) {
            return Err(broken("описание испорчено"));
        }
        let mut head = Vec::new();
        DeflateDecoder::new(&*packed)
            .take(MOST_HEAD)
            .read_to_end(&mut head)
            .map_err(|_| broken("описание испорчено"))?;
        let head = Head::parse(&head, edition).ok_or_else(|| broken("описание испорчено"))?;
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

    pub(super) fn steps(&self) -> &[Counted] {
        &self.head.steps
    }

    /// Чьё это падение по одному документу. `None` — файл первого издания, и этого он не знает.
    pub(super) fn document(&self) -> Option<&Key> {
        self.head.origin.as_ref().map(|own| &own.document)
    }

    /// Чья это физика.
    pub(super) fn is_about_any(&self, clips: &[u64]) -> bool {
        let mut own = self.head.clips.iter();
        own.any(|clip| clips.binary_search(clip).is_ok())
    }

    pub(super) fn clips(&self) -> &[u64] {
        &self.head.clips
    }

    /// Столько ли в записи тел и шагов, сколько в этом мире.
    pub(super) fn fits(&self, layout: &Layout) -> bool {
        let (head, steps) = (&self.head, layout.steps());
        head.shape == layout.shape
            && head.first == layout.first
            && head.steps.len() == steps
            && head.reels.len() == steps.div_ceil(REEL_STEPS)
    }

    /// Собраны ли эти тела здесь же и точно так же.
    pub(super) fn is_laid_as(&self, layout: &Layout) -> bool {
        self.head.layout == layout.print
    }

    /// Записано ли здесь это самое падение. Одинаковых слов для этого мало: картинку под тем же именем могли заменить. Не уверены — значит, нет: посчитать заново можно всегда.
    pub(super) fn is_of(&self, key: &Key, world: &World, layout: &Layout) -> bool {
        if self.head.key != *key || !self.fits(layout) {
            return false;
        }
        self.is_laid_as(layout)
            || match &self.head.origin {
                Some(origin) => origin.shapes.are_like(&layout.shapes),
                // Облика первое издание не знает. Без картинок форму задаёт сам документ, а он тот же.
                None => world.members.iter().all(|member| member.bare.is_none()),
            }
    }

    /// Прочитать каждый кусок и сверить суммы. `false` — велели остановиться. Однажды проверенный файл второй раз не читают.
    pub(super) fn is_whole(&self, should_stop: &dyn Fn() -> bool) -> io::Result<bool> {
        if self.health.is_whole(&self.path) {
            return Ok(true);
        }
        let checked = self.check(should_stop);
        match &checked {
            Ok(true) => self.health.is_whole_now(&self.path),
            Ok(false) => {}
            Err(_) => self.health.is_spoiled_now(&self.path),
        }
        checked
    }

    fn check(&self, should_stop: &dyn Fn() -> bool) -> io::Result<bool> {
        let mut file = File::open(&self.path)?;
        let mut portion = vec![0; PORTION];
        for (number, place) in self.head.reels.iter().enumerate() {
            let Some(expected) = place.sum else {
                if should_stop() {
                    return Ok(false);
                }
                self.unpacked(number)?;
                continue;
            };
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
            if sum.sum() != expected {
                return Err(broken("кусок испорчен"));
            }
        }
        Ok(true)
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
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(place.start))?;
        let mut packed = Vec::new();
        file.take(place.bytes).read_to_end(&mut packed)?;
        if place.sum.is_some_and(|sum| sum != sum_of(&packed)) {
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

    /// Кусок ленты с диска в видеопамять. Не вышло — файлу больше не верят: пересчёт иначе нашёл бы его снова.
    pub(super) fn reel(&self, gpu: &Gpu, number: usize) -> Result<Reel, KeptError> {
        let mut whole = self
            .unpacked(number)
            .inspect_err(|_| self.health.is_spoiled_now(&self.path))?;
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
    /// `None` — всё отдано.
    reels: Option<SyncSender<Vec<u8>>>,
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
    /// Запись из одного шага, в котором ничего не случилось.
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
            layout: 0,
            first: 0,
            shape: ReelShape {
                bodies: 1,
                steps: REEL_STEPS,
                shards: 0,
                grains: 0,
                gas: 0,
                waves: 0,
            },
            steps: vec![step],
            origin: Origin {
                document: document.0,
                solver: u64::from(physics::SOLVER),
                shapes: Default::default(),
            },
        }
    }

    /// Сколько байтов занимает её единственный кусок.
    pub(super) fn reel_bytes(&self) -> usize {
        let shape = ReelShape {
            steps: self.steps.len(),
            ..self.shape
        };
        shape.bytes()
    }
}

/// Сколько кусков ждут записи, самое большее. Больше — больше памяти, а быстрее не станет.
pub(super) const QUEUED: usize = 2;

impl TapeWriter {
    /// `told` — кому рассказывать, `freed` зовут, когда писатель готов взять следующий кусок.
    pub(super) fn start(order: TapeOrder, told: &Arc<Told>, freed: &Wake) -> io::Result<Self> {
        let (reels, queue) = sync_channel::<Vec<u8>>(QUEUED);
        let (told, freed) = (told.clone(), freed.clone());
        std::thread::Builder::new()
            .name("fasticreator-keep-physics".into())
            .spawn(move || {
                let written = write_draft(&order, queue, &|| {
                    told.wrote_one();
                    freed();
                });
                told.finish(written.map_err(KeepFailure::from));
                freed();
            })?;
        Ok(Self { reels: Some(reels) })
    }

    /// `false` — писать уже некому: причина в отчёте.
    pub(super) fn add(&self, reel: Vec<u8>) -> bool {
        self.reels
            .as_ref()
            .is_some_and(|reels| reels.send(reel).is_ok())
    }
}

pub(super) fn write_draft(
    order: &TapeOrder,
    reels: impl IntoIterator<Item = Vec<u8>>,
    wrote_one: &dyn Fn(),
) -> io::Result<()> {
    let mut file = BufWriter::new(File::create(&order.draft)?);
    let mark = Edition::Second.mark();
    file.write_all(mark)?;
    let mut at = mark.len() as u64;
    let mut places = Vec::new();
    for mut reel in reels {
        let left = order.steps.len() - (places.len() * REEL_STEPS).min(order.steps.len());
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
        let packed = packed.finish()?;
        file.write_all(&packed)?;
        places.push(Place {
            start: at,
            bytes: packed.len() as u64,
            sum: Some(sum_of(&packed)),
        });
        at += packed.len() as u64;
        wrote_one();
    }
    if places.len() != order.steps.len().div_ceil(REEL_STEPS) {
        return Err(broken("расчёт прервался"));
    }
    let head = Head {
        key: order.key,
        clips: order.clips.clone(),
        layout: order.layout,
        first: order.first,
        shape: order.shape,
        steps: order.steps.clone(),
        reels: places,
        origin: Some(order.origin.clone()),
    };
    let mut packed = DeflateEncoder::new(Vec::new(), Compression::default());
    packed.write_all(&head.written())?;
    let packed = packed.finish()?;
    file.write_all(&packed)?;
    for number in [u64::from(sum_of(&packed)), packed.len() as u64] {
        file.write_all(&number.to_le_bytes())?;
    }
    file.into_inner()
        .map_err(io::IntoInnerError::into_error)?
        .sync_all()
}

/// Описание с подменёнными числами обязано разобраться или отказаться.
#[cfg(test)]
pub(super) fn survives(whole: &[u8], path: &Path) {
    let parse = |bytes: &[u8]| Head::parse(bytes, Edition::Second);
    let head = KeptTape::read_head(path).unwrap();
    assert_eq!(parse(&head.written()).as_ref(), Some(&head));
    let written = head.written();
    for place in 0..written.len().min(4000) {
        for wrong in [0x00, 0x7f, 0xff] {
            let mut changed = written.clone();
            changed[place] = wrong;
            let _ = parse(&changed);
        }
    }
    for length in [0, 31, 40, written.len() - 1] {
        assert_eq!(parse(&written[..length.min(written.len())]), None);
    }
    for place in (0..whole.len()).step_by(whole.len() / 200 + 1) {
        let mut changed = whole.to_vec();
        changed[place] ^= 0x55;
        std::fs::write(path, changed).unwrap();
        let _ = KeptTape::read_head(path);
    }
}
