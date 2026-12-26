//! Посчитанная физика файлом: на другом компьютере и после перезапуска она та же, а не похожая.
//!
//! Файл узнают по отпечатку всего, что было на входе расчёта: предметов, их ручек, ключей и сил. Другой вход — другой
//! отпечаток, поэтому устаревшее падение за верное сойти не может. Лежит файл в кеше или рядом с проектом, а в память
//! видеокарты возвращается кусками, по мере того как до них доходят.
use super::track::{Counted, REEL_STEPS};
use crate::{
    engine::{
        cache_care::CacheKind,
        cache_folder::cache_folder,
        plan::{Purpose, World},
    },
    model::ids::ClipId,
};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use gpu::Gpu;
use physics::{Knock, News, PhysicsError, Reel, ReelShape};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::Duration,
};

/// Начало каждого такого файла вместе с номером формата. Номер растёт, когда меняется сам файл, а не расчёт: старое падение
/// обязано играть и в новой программе. Прежнее имя программы в нём поэтому не меняется.
const MARK: &[u8; 12] = b"FASTICUT-FL1";
/// Расширение файла рядом с проектом. В кеше имена без расширения: по ним его и чистят.
pub(crate) const EXTENSION: &str = "physics";
/// Больше описания, чем это, в файле быть не может: там по сотне байтов на шаг.
const MOST_HEAD: u64 = 256 * 1024 * 1024;

type Key = [u8; 32];

/// Где искать и куда класть посчитанную физику.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptShelf {
    /// Папка рядом с проектом. `None` — проект ещё не сохраняли.
    pub(crate) beside_project: Option<PathBuf>,
    /// Папка в кеше. `None` бывает только в проверках.
    pub(crate) cache: Option<PathBuf>,
}

/// Куда положить посчитанное.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeepPlace {
    /// В кеш этого компьютера: посчитано впрок.
    Cache,
    /// Рядом с проектом: поедет вместе с ним.
    Project,
}

/// Что известно о закреплённой физике одного монтажа.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KeptStanding {
    /// Готовый файл в кеше.
    pub(crate) is_prepared: bool,
    /// Сколько байтов занимает верный файл рядом с проектом и где он.
    pub(crate) kept: Option<u64>,
    pub(crate) own: Option<PathBuf>,
    /// Файлы рядом с проектом от прежнего вида того же монтажа.
    pub(crate) outdated: Vec<PathBuf>,
}

/// Описание файла: всё, кроме самих мест.
#[derive(Clone, Debug, PartialEq)]
struct Head {
    key: Key,
    /// Чья это физика: по этим клипам узнают файл, который устарел.
    clips: Vec<u64>,
    /// Отпечаток собранных тел. Верен только на той же машине, зато не замечает правок, которые на расчёт не влияют.
    layout: u64,
    first: i64,
    /// Вид полного куска.
    shape: ReelShape,
    steps: Vec<Counted>,
    /// Где в файле лежит каждый кусок и сколько там байтов.
    reels: Vec<(u64, u64)>,
}

/// Открытый файл с посчитанной физикой.
#[derive(Debug)]
pub(super) struct KeptTape {
    path: PathBuf,
    head: Head,
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// Отпечаток входа. Черновик и чистовик различают не здесь: файл всегда чистовой.
pub(super) fn key_of(world: &World) -> Key {
    struct Digesting(Sha256);
    impl std::fmt::Write for Digesting {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0.update(text.as_bytes());
            Ok(())
        }
    }
    let mut mark = Digesting(Sha256::new());
    // Запись в память не бывает неудачной.
    let _ = write!(mark, "{:?}", world.essence());
    mark.0.finalize().into()
}

fn name_of(key: &Key) -> String {
    key[..8].iter().fold(String::new(), |mut name, byte| {
        let _ = write!(name, "{byte:02x}");
        name
    })
}

fn clips_of(world: &World) -> Vec<u64> {
    let mut clips: Vec<u64> = world.takers().map(ClipId::value).collect();
    clips.sort_unstable();
    clips.dedup();
    clips
}

impl KeptShelf {
    /// Полка этой программы. Рядом с каким проектом искать, скажет тот, кто его открыл.
    pub(crate) fn of_system() -> Self {
        Self {
            beside_project: None,
            cache: Some(cache_folder(CacheKind::Physics.folder())),
        }
    }

    fn path(&self, place: KeepPlace, key: &Key) -> Option<PathBuf> {
        let name = name_of(key);
        match place {
            KeepPlace::Cache => Some(self.cache.as_ref()?.join(name)),
            KeepPlace::Project => {
                let folder = self.beside_project.as_ref()?;
                Some(folder.join(name).with_extension(EXTENSION))
            }
        }
    }

    pub(super) fn path_for(&self, place: KeepPlace, world: &World) -> Option<PathBuf> {
        self.path(place, &key_of(world))
    }

    /// Все файлы, какие есть. Папки обычно нет вовсе, и обход ничего не стоит.
    fn files(&self) -> Vec<PathBuf> {
        let folders = [self.beside_project.as_ref(), self.cache.as_ref()];
        folders
            .into_iter()
            .flatten()
            .flat_map(|path| files_in(path))
            .collect()
    }

    /// Готовый файл для этого мира. Мир при этом становится чистовым: закрепляют только чистовик.
    pub(super) fn dress(&self, world: &mut World) -> Option<Arc<KeptTape>> {
        if self.files().is_empty() {
            return None;
        }
        let key = key_of(world);
        let places = [KeepPlace::Project, KeepPlace::Cache];
        let paths = places
            .into_iter()
            .filter_map(|place| self.path(place, &key));
        let tape = paths.filter(|path| path.is_file()).find_map(|path| {
            let tape = KeptTape::open(&path);
            let tape = tape.and_then(|tape| {
                let is_own = tape.head.key == key;
                is_own
                    .then_some(tape)
                    .ok_or_else(|| broken("чужое падение"))
            });
            // Испорченный файл — не беда: посчитаем сами. Но молчать о нём нельзя.
            tape.inspect_err(|error| eprintln!("Физика из {} не годится: {error}", path.display()))
                .ok()
        })?;
        world.purpose = Purpose::Final;
        Some(Arc::new(tape))
    }

    /// Файл с теми же телами и теми же шагами. Так находят своё после правки, которая расчёта не касается: цвета, имени.
    pub(super) fn with_same_steps(
        &self,
        layout: u64,
        first: i64,
        prints: impl Fn(usize) -> u64,
        length: usize,
    ) -> Option<Arc<KeptTape>> {
        let tapes = self
            .files()
            .into_iter()
            .filter_map(|path| KeptTape::open(&path).ok());
        let mut tapes = tapes.filter(|tape| {
            let head = &tape.head;
            head.layout == layout && head.first == first && head.steps.len() == length
        });
        tapes
            .find(|tape| {
                let mut steps = tape.head.steps.iter().enumerate();
                steps.all(|(number, step)| step.print == prints(number))
            })
            .map(Arc::new)
    }

    /// Что закреплено за этим миром. `current` — файл, из которого он играет сейчас.
    pub(super) fn standing(&self, world: &World, current: Option<&KeptTape>) -> KeptStanding {
        if self.files().is_empty() {
            return KeptStanding::default();
        }
        let key = key_of(world);
        let is_there = |place| self.path(place, &key).filter(|path| path.is_file());
        let beside = |path: &Path| self.beside_project.as_deref() == path.parent();
        let current = current.map(|tape| tape.path.clone());
        let own =
            is_there(KeepPlace::Project).or_else(|| current.clone().filter(|path| beside(path)));
        let clips = clips_of(world);
        let folder = self
            .beside_project
            .iter()
            .flat_map(|folder| files_in(folder));
        let outdated = folder
            .filter(|path| Some(path) != own.as_ref())
            .filter(|path| {
                let head = KeptTape::open(path).map(|tape| tape.head);
                head.is_ok_and(|head| {
                    head.clips
                        .iter()
                        .any(|clip| clips.binary_search(clip).is_ok())
                })
            });
        KeptStanding {
            is_prepared: is_there(KeepPlace::Cache).is_some()
                || current.as_ref().is_some_and(|path| !beside(path)),
            outdated: outdated.collect(),
            kept: own
                .as_ref()
                .and_then(|path| Some(path.metadata().ok()?.len())),
            own,
        }
    }
}

/// Папка для посчитанного рядом с файлом проекта: «Реклама Physics» возле «Реклама.fcreator».
pub(crate) fn folder_beside(project: &Path) -> PathBuf {
    let stem = project.file_stem().unwrap_or_default().to_string_lossy();
    project.with_file_name(format!("{stem} Physics"))
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        // Папки может и не быть: никто ещё ничего не закреплял.
        return Vec::new();
    };
    let is_ours = |path: &PathBuf| {
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        stem.is_some_and(|stem| stem.len() == 16 && stem.bytes().all(|it| it.is_ascii_hexdigit()))
            && path.extension().is_none_or(|own| own == EXTENSION)
    };
    let files = entries.filter_map(|entry| Some(entry.ok()?.path()));
    let mut files: Vec<_> = files.filter(is_ours).collect();
    files.sort();
    files
}

impl KeptTape {
    fn open(path: &Path) -> io::Result<Self> {
        let mut file = BufReader::new(File::open(path)?);
        let mut mark = [0; MARK.len()];
        file.read_exact(&mut mark)?;
        if &mark != MARK {
            return Err(broken("файл другого формата"));
        }
        let whole = file.seek(SeekFrom::End(-8))?;
        let mut length = [0; 8];
        file.read_exact(&mut length)?;
        let length = u64::from_le_bytes(length);
        if length > MOST_HEAD || length > whole {
            return Err(broken("описание не на месте"));
        }
        file.seek(SeekFrom::Start(whole - length))?;
        let mut head = Vec::new();
        DeflateDecoder::new(file.take(length))
            .take(MOST_HEAD)
            .read_to_end(&mut head)?;
        let head = Head::parse(&head).ok_or_else(|| broken("описание испорчено"))?;
        let is_inside = |(start, bytes): &(u64, u64)| {
            start
                .checked_add(*bytes)
                .is_some_and(|end| end <= whole - length)
        };
        if !head.reels.iter().all(is_inside) {
            return Err(broken("куски не помещаются в файл"));
        }
        Ok(Self {
            path: path.to_owned(),
            head,
        })
    }

    pub(super) fn steps(&self) -> &[Counted] {
        &self.head.steps
    }

    /// Подходит ли записанное телам этого мира.
    pub(super) fn fits(&self, shape: ReelShape, (first, last): (i64, i64)) -> bool {
        let head = &self.head;
        let length = usize::try_from(last - first).unwrap_or(0);
        head.shape == shape
            && head.first == first
            && head.steps.len() == length
            && head.reels.len() == length.div_ceil(REEL_STEPS)
    }

    /// Кусок ленты с диска в видеопамять.
    pub(super) fn reel(&self, gpu: &Gpu, number: usize) -> Result<Reel, KeptError> {
        let (start, bytes) = *self
            .head
            .reels
            .get(number)
            .ok_or_else(|| broken("такого куска нет"))?;
        let left = self.head.steps.len() - number * REEL_STEPS;
        let shape = ReelShape {
            steps: left.min(REEL_STEPS),
            ..self.head.shape
        };
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(start))?;
        let mut whole = Vec::with_capacity(shape.bytes());
        DeflateDecoder::new(BufReader::new(file.take(bytes)))
            .take(shape.bytes() as u64 + 1)
            .read_to_end(&mut whole)?;
        if whole.len() != shape.bytes() {
            return Err(broken("кусок другой длины").into());
        }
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

/// Сколько записано и чем кончилось. Спрашивает это окно, а отвечает поток, который пишет.
#[derive(Debug, Default)]
pub(crate) struct KeepReport {
    /// Кусков записано и кусков всего.
    done: AtomicU64,
    all: AtomicU64,
    outcome: Mutex<Option<Result<(), String>>>,
}

impl KeepReport {
    pub(super) fn expect(&self, reels: usize) {
        self.all.store(reels as u64, Ordering::Relaxed);
    }

    /// Доля готового.
    pub(crate) fn share(&self) -> f32 {
        let all = self.all.load(Ordering::Relaxed).max(1);
        (self.done.load(Ordering::Relaxed) as f32 / all as f32).min(1.0)
    }

    pub(crate) fn outcome(&self) -> Option<Result<(), String>> {
        let outcome = self.outcome.lock().unwrap_or_else(PoisonError::into_inner);
        outcome.clone()
    }

    pub(super) fn finish(&self, outcome: Result<(), String>) {
        *self.outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
    }
}

/// Пишет ленту на диск в своём потоке: сжатие не должно задерживать расчёт.
pub(super) struct TapeWriter {
    /// `None` — всё отдано.
    reels: Option<SyncSender<Vec<u8>>>,
}

/// Чья лента и куда её писать.
pub(super) struct TapeOrder {
    pub(super) path: PathBuf,
    pub(super) key: Key,
    pub(super) clips: Vec<u64>,
    pub(super) layout: u64,
    pub(super) first: i64,
    pub(super) shape: ReelShape,
    pub(super) steps: Vec<Counted>,
}

impl TapeOrder {
    pub(super) fn about(world: &World, path: PathBuf) -> Self {
        Self {
            path,
            key: key_of(world),
            clips: clips_of(world),
            layout: 0,
            first: 0,
            shape: ReelShape {
                bodies: 0,
                steps: REEL_STEPS,
                shards: 0,
                grains: 0,
                gas: 0,
                waves: 0,
            },
            steps: Vec::new(),
        }
    }
}

impl TapeWriter {
    /// `finished` зовут, когда файл уже на месте.
    pub(super) fn start(
        order: TapeOrder,
        report: Arc<KeepReport>,
        finished: impl FnOnce(KeptTape) + Send + 'static,
    ) -> io::Result<Self> {
        /// Больше кусков в очереди — больше памяти, а быстрее не станет.
        const WAITING: usize = 2;
        let (reels, queue) = sync_channel::<Vec<u8>>(WAITING);
        std::thread::Builder::new()
            .name("fasticreator-keep-physics".into())
            .spawn(move || {
                let written = write(&order, queue, &report.done);
                let written = written.and_then(|()| KeptTape::open(&order.path));
                let outcome = written.map(finished).map_err(|error| error.to_string());
                report.finish(outcome);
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

fn write(
    order: &TapeOrder,
    reels: impl IntoIterator<Item = Vec<u8>>,
    done: &AtomicU64,
) -> io::Result<()> {
    let folder = order
        .path
        .parent()
        .ok_or_else(|| broken("у файла нет папки"))?;
    std::fs::create_dir_all(folder)?;
    sweep(folder)?;
    // Недописанный файл под настоящим именем не показывается никому.
    let draft = order
        .path
        .with_extension(format!("{}{UNFINISHED}", std::process::id()));
    let written =
        write_draft(order, reels, done, &draft).and_then(|()| std::fs::rename(&draft, &order.path));
    if written.is_err() && draft.exists() {
        std::fs::remove_file(&draft)?;
    }
    written
}

/// Конец имени файла, который ещё пишут.
const UNFINISHED: &str = "-part";

/// Убирает недописанное: программу могли закрыть посреди записи.
fn sweep(folder: &Path) -> io::Result<()> {
    /// Живой писатель дополняет свой файл каждые несколько секунд, поэтому соседнему окну это не помешает.
    /// Не настройка: видно это только по месту на диске.
    const ABANDONED: Duration = Duration::from_secs(600);
    for file in std::fs::read_dir(folder)? {
        let file = file?;
        let is_unfinished = file.file_name().to_string_lossy().ends_with(UNFINISHED);
        let age = file.metadata()?.modified()?.elapsed();
        // Время из будущего бывает после перевода часов: такой файл не трогаем.
        if is_unfinished && age.is_ok_and(|age| age > ABANDONED) {
            std::fs::remove_file(file.path())?;
        }
    }
    Ok(())
}

fn write_draft(
    order: &TapeOrder,
    reels: impl IntoIterator<Item = Vec<u8>>,
    done: &AtomicU64,
    draft: &Path,
) -> io::Result<()> {
    let mut file = BufWriter::new(File::create(draft)?);
    file.write_all(MARK)?;
    let mut at = MARK.len() as u64;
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
        places.push((at, packed.len() as u64));
        at += packed.len() as u64;
        done.fetch_add(1, Ordering::Relaxed);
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
    };
    let mut packed = DeflateEncoder::new(Vec::new(), Compression::default());
    packed.write_all(&head.written())?;
    let packed = packed.finish()?;
    file.write_all(&packed)?;
    file.write_all(&(packed.len() as u64).to_le_bytes())?;
    file.into_inner()
        .map_err(io::IntoInnerError::into_error)?
        .sync_all()
}

impl Head {
    fn written(&self) -> Vec<u8> {
        let mut bytes = self.key.to_vec();
        let mut long = |number: u64| bytes.extend(number.to_le_bytes());
        long(self.clips.len() as u64);
        self.clips.iter().for_each(|clip| long(*clip));
        long(self.layout);
        long(self.first as u64);
        let shape = self.shape;
        for side in [
            shape.bodies,
            shape.steps,
            shape.shards,
            shape.grains,
            shape.gas,
            shape.waves,
        ] {
            long(side as u64);
        }
        long(self.reels.len() as u64);
        for (start, length) in &self.reels {
            long(*start);
            long(*length);
        }
        long(self.steps.len() as u64);
        for step in &self.steps {
            long(step.print);
            long(step.chain);
            long(step.shown);
            let news = &step.news;
            for number in [news.fastest, news.spin, news.swiftest, news.flowing] {
                long(u64::from(number.to_bits()));
            }
            long(u64::from(news.overflows));
            long(news.hits.len() as u64);
            for hit in &news.hits {
                long(hit.body as u64);
                for number in [hit.speed, hit.place[0], hit.place[1]] {
                    long(u64::from(number.to_bits()));
                }
            }
        }
        bytes
    }

    /// `None` — чисел не хватило или они нелепы.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let (key, rest) = bytes.split_first_chunk::<32>()?;
        let mut numbers = rest
            .as_chunks::<8>()
            .0
            .iter()
            .map(|word| u64::from_le_bytes(*word));
        // Длина списка не больше самого файла: заводить память под обещанное нельзя.
        let most = rest.len() / 8;
        let count = |number: u64| usize::try_from(number).ok().filter(|count| *count <= most);
        let clips = count(numbers.next()?)?;
        let clips = numbers.by_ref().take(clips).collect::<Vec<_>>();
        let layout = numbers.next()?;
        let first = numbers.next()? as i64;
        let mut side = || {
            /// Больше ни тел, ни крупинок, ни клеток не бывает, а произведение таких чисел ещё не переполняется.
            const MOST_SIDE: u64 = 1 << 26;
            usize::try_from(numbers.next().filter(|side| *side <= MOST_SIDE)?).ok()
        };
        let shape = ReelShape {
            bodies: side()?,
            steps: side().filter(|steps| *steps == REEL_STEPS)?,
            shards: side()?,
            grains: side()?,
            gas: side()?,
            waves: side()?,
        };
        let reels = count(numbers.next()?)?;
        let reels = (0..reels).map(|_| Some((numbers.next()?, numbers.next()?)));
        let reels = reels.collect::<Option<Vec<_>>>()?;
        let steps = count(numbers.next()?)?;
        let real = |number: u64| Some(f32::from_bits(u32::try_from(number).ok()?));
        let steps = (0..steps).map(|_| {
            let [print, chain, shown] = [numbers.next()?, numbers.next()?, numbers.next()?];
            let mut next = || real(numbers.next()?);
            let (fastest, spin, swiftest, flowing) = (next()?, next()?, next()?, next()?);
            let overflows = u32::try_from(numbers.next()?).ok()?;
            let hits = count(numbers.next()?)?;
            let hits = (0..hits).map(|_| {
                Some(Knock {
                    body: usize::try_from(numbers.next()?)
                        .ok()
                        .filter(|body| *body < shape.bodies)?,
                    speed: real(numbers.next()?)?,
                    place: [real(numbers.next()?)?, real(numbers.next()?)?],
                })
            });
            Some(Counted {
                print,
                chain,
                shown,
                news: News {
                    fastest,
                    spin,
                    swiftest,
                    flowing,
                    overflows,
                    hits: hits.collect::<Option<_>>()?,
                },
            })
        });
        Some(Self {
            key: *key,
            layout,
            first,
            shape,
            steps: steps.collect::<Option<_>>()?,
            clips,
            reels,
        })
    }
}

/// Описание с подменёнными числами обязано разобраться или отказаться.
#[cfg(test)]
pub(super) fn survives(whole: &[u8], path: &Path) {
    let head = KeptTape::open(path).unwrap().head;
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
        let _ = KeptTape::open(path);
    }
}
