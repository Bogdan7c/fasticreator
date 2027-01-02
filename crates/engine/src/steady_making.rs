//! Стабилизация глазами приложения: просьбы документа становятся заказами движку, а готовые пути —
//! переводом точек, по которому едут титры, маски и ручки.
use super::timeline::to_media_time;
use crate::model::{
    ids::MediaId,
    knowledge::{Knowledge, Told},
    mask::MaskVector,
    project::Project,
    steadiness::{
        EdgeCover, Steadiness, SteadyMode, SteadyOrder, SteadyPath, SteadyPicture, SteadyPictures,
        SteadyQuestion,
    },
    time::Time,
};
use media_engine::{
    steady::{
        CameraPath, EdgePart, Filmed, HeldFrame, Hold, KnownPath, Steadied, SteadyBy, SteadyNeed,
        SteadyShelf, SteadyWish, steady_known,
    },
    time::MediaRange,
};
use std::{
    any::Any,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    sync::Arc,
};

/// Окно соседей при полной силе, в секундах.
const WIDEST_WINDOW: f64 = 2.0;

/// Готовый путь движка глазами документа.
#[derive(Debug)]
struct MadePath(Arc<Steadied>);

essence::essence! { struct MadePath(path) }

impl SteadyPath for MadePath {
    fn place(&self, moment: Time, point: MaskVector) -> MaskVector {
        let moved = self.0.place(to_media_time(moment), to_engine(point));
        from_engine(moved)
    }

    fn origin(&self, moment: Time, point: MaskVector) -> MaskVector {
        let filmed = self.0.origin(to_media_time(moment), to_engine(point));
        from_engine(filmed)
    }

    fn turn(&self, moment: Time) -> (f32, f32) {
        let (growth, angle) = self.0.turn(to_media_time(moment));
        (growth as f32, angle as f32)
    }

    fn address(&self) -> *const () {
        Arc::as_ptr(&self.0).cast()
    }
}

fn to_engine(point: MaskVector) -> [f64; 2] {
    [f64::from(point.x), f64::from(point.y)]
}

fn from_engine([x, y]: [f64; 2]) -> MaskVector {
    MaskVector::new(x as f32, y as f32)
}

/// Заказ движку. `None` — файла нет на месте или предмет пропал.
pub fn need_of(project: &Project, order: &SteadyOrder) -> Option<SteadyNeed> {
    let source = project.media_source(order.source)?;
    let steadiness = &order.steadiness;
    let hold = match steadiness.mode() {
        SteadyMode::Smooth => Hold::Smooth {
            window: window_of(steadiness),
        },
        SteadyMode::Tripod | SteadyMode::Object(_) => Hold::Tripod,
    };
    let span = order.span;
    let filmed = Filmed {
        source: source.asset_path()?.into(),
        profile: source.color().profile(),
        span: MediaRange::new(to_media_time(span.start()), to_media_time(span.end())),
    };
    let fill = (steadiness.edges() == EdgeCover::Neighbors).then(|| filmed.clone());
    let by = match steadiness.mode() {
        SteadyMode::Smooth | SteadyMode::Tripod => SteadyBy::Camera(filmed),
        SteadyMode::Object(object) => {
            let size = source.frame_size()?;
            let object = project.tracked_objects().get(object)?;
            let points = object.path().points().iter();
            // Кадры за краями клипа незачем: держать предмет там пришлось бы ценой лишнего
            // приближения.
            let seen = points.filter(|point| span.start() <= point.from && point.from < span.end());
            SteadyBy::Object {
                aspect: f64::from(size.height()) / f64::from(size.width()),
                frames: seen
                    .map(|point| HeldFrame {
                        from: to_media_time(point.from),
                        place: to_engine(point.pose.place),
                    })
                    .collect(),
            }
        }
    };
    let wish = SteadyWish {
        hold,
        most_zoom: 1.0 + f64::from(steadiness.most_zoom()) / 100.0,
    };
    Some(SteadyNeed { by, wish, fill })
}

/// Заказы всего монтажа.
pub fn needs_of(project: &Project) -> Vec<(SteadyOrder, SteadyNeed)> {
    let orders = project.steady_orders().into_iter();
    orders
        .filter_map(|order| Some((order, need_of(project, &order)?)))
        .collect()
}

/// Вопрос документа и заказ движку, который на него отвечает.
#[derive(Clone, Debug, PartialEq)]
pub struct SteadyAsk {
    pub question: SteadyQuestion,
    pub need: SteadyNeed,
}

impl SteadyAsk {
    /// `None` — файла нет на месте или предмет пропал: отвечать нечем.
    pub fn of(project: &Project, order: &SteadyOrder) -> Option<Self> {
        Some(Self {
            question: project.steady_question(*order)?,
            need: need_of(project, order)?,
        })
    }

    /// Все просьбы монтажа, каждая один раз.
    pub fn all_of(project: &Project) -> Vec<Self> {
        let orders = project.steady_orders().into_iter();
        orders
            .filter_map(|order| Self::of(project, &order))
            .collect()
    }

    /// Просьбы только об этом файле.
    pub fn all_about(project: &Project, source: MediaId) -> impl Iterator<Item = Self> {
        let orders = project.steady_orders().into_iter();
        let orders = orders.filter(move |order| order.source == source);
        orders.filter_map(|order| Self::of(project, &order))
    }

    /// Отпечаток. Два одинаковых — один и тот же ответ: и просят о том же, и файл всё тот же.
    pub fn print(&self) -> u64 {
        self.with_file(self.need.print())
    }

    /// Отпечаток движения, которое сначала надо измерить по кадрам. От силы стабилизации оно не зависит. `None` — мерить нечего: где был предмет, уже известно.
    pub fn motion(&self) -> Option<u64> {
        let is_filmed = matches!(self.need.by, SteadyBy::Camera(_));
        is_filmed.then(|| self.with_file(self.need.by.print()))
    }

    fn with_file(&self, print: u64) -> u64 {
        let mut whole = DefaultHasher::new();
        (print, self.question.file).hash(&mut whole);
        whole.finish()
    }
}

/// Просьба вместе со своими отпечатками. Считают их один раз: у предмета, который держат, в просьбу входит весь его путь. Копия дешёвая.
#[derive(Clone, Debug)]
pub struct PrintedAsk {
    ask: Arc<SteadyAsk>,
    print: u64,
    motion: Option<u64>,
}

impl From<SteadyAsk> for PrintedAsk {
    fn from(ask: SteadyAsk) -> Self {
        Self {
            print: ask.print(),
            motion: ask.motion(),
            ask: Arc::new(ask),
        }
    }
}

impl PrintedAsk {
    pub fn question(&self) -> &SteadyQuestion {
        &self.ask.question
    }

    pub fn need(&self) -> &SteadyNeed {
        &self.ask.need
    }

    /// См. [`SteadyAsk::print`].
    pub const fn print(&self) -> u64 {
        self.print
    }

    /// См. [`SteadyAsk::motion`].
    pub const fn motion(&self) -> Option<u64> {
        self.motion
    }

    /// Та же ли это просьба, а не такая же.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_the_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.ask, &other.ask)
    }
}

/// Готовый путь глазами документа.
pub fn picture_of(path: Arc<Steadied>) -> SteadyPicture {
    SteadyPicture::new(Arc::new(MadePath(path)))
}

/// Тот же путь, каким его посчитал движок. `None` — посчитал его кто-то другой.
pub fn path_in(picture: &SteadyPicture) -> Option<&Arc<Steadied>> {
    let path: &dyn Any = picture.path();
    path.downcast_ref::<MadePath>().map(|made| &made.0)
}

/// Сила в процентах → окно в секундах. Квадрат: у слабой стабилизации ползунок точнее.
fn window_of(steadiness: &Steadiness) -> f64 {
    WIDEST_WINDOW * (f64::from(steadiness.strength()) / 100.0).powi(2)
}

/// Пути камеры и просьбы, которым они отвечают. Путь бывает прежним: он стоит на экране, пока считается новый.
#[derive(Clone, Debug, Default)]
pub struct ReadyPaths(Arc<[(SteadyOrder, Told<Arc<Steadied>>)]>);

impl ReadyPaths {
    /// Пути, которые документ уже знает. Пока считают новый, вместо него стоит прежний.
    pub fn known_to(project: &Project, knowledge: &Knowledge) -> Self {
        let known = knowledge.steady_pictures();
        let orders = project.steady_orders().into_iter();
        let told = orders.map(|order| {
            let question = project.steady_question(order);
            let question = question.filter(|_| can_be_answered(project, &order));
            let told = question.map(|question| known.told(&question));
            let told = told.map(|told| told.and_then(|own| path_in(&own).map(Arc::clone)));
            (order, told.unwrap_or(settled(None)))
        });
        told.collect()
    }

    /// Чем показать клип с такой просьбой. О просьбе здесь не слышали — значит, пути ещё нет: молча показать снятое и назвать его выправленным нельзя.
    pub(crate) fn camera(&self, order: &SteadyOrder) -> CameraPath {
        let mut known = self.0.iter();
        let own = known.find(|(known, _)| known == order);
        match own.map_or(&Told::NotReady, |(_, told)| told) {
            Told::Exact(None) => CameraPath::AsFilmed,
            Told::Exact(Some(path)) | Told::Rough(path) => CameraPath::Ready(Arc::clone(path)),
            Told::NotReady => CameraPath::Awaited,
        }
    }

    /// Чьи пути ещё не посчитаны: такие клипы показаны, как они сняты.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = &SteadyOrder> {
        let told = self.0.iter();
        told.filter_map(|(order, told)| matches!(told, Told::NotReady).then_some(order))
    }

    /// Сколько путей есть чем показать.
    #[cfg(test)]
    fn len(&self) -> usize {
        let told = self.0.iter();
        told.filter(|(_, told)| told.peek().is_some()).count()
    }

    /// Те же ответы для документа `project`, о котором спрашивали.
    pub fn pictures(&self, project: &Project) -> SteadyPictures {
        let told = self.0.iter();
        told.filter_map(|(order, told)| {
            let picture = |path| Some(picture_of(path));
            Some((
                project.steady_question(*order)?,
                told.clone().and_then(picture),
            ))
        })
        .collect()
    }
}

impl FromIterator<(SteadyOrder, Told<Arc<Steadied>>)> for ReadyPaths {
    fn from_iter<T: IntoIterator<Item = (SteadyOrder, Told<Arc<Steadied>>)>>(told: T) -> Self {
        Self(told.into_iter().collect())
    }
}

/// Есть ли на что отвечать: файл назван, и предмет, который держат, не пропал. Иначе клип показывают, как он снят, и ждать нечего.
fn can_be_answered(project: &Project, order: &SteadyOrder) -> bool {
    let source = project.media_source(order.source);
    let has_file = source.is_some_and(|source| source.asset_path().is_some());
    has_file
        && match order.steadiness.mode() {
            SteadyMode::Smooth | SteadyMode::Tripod => true,
            SteadyMode::Object(object) => {
                let has_size = source.is_some_and(|source| source.frame_size().is_some());
                has_size && project.tracked_objects().get(object).is_some()
            }
        }
}

/// Пути монтажа, известные прямо сейчас: документу, а чего не знает он — полке замеров. Видео здесь не открывают. [`Told::NotReady`] — путь ещё не посчитан.
pub(crate) fn known_paths(
    project: &Project,
    knowledge: &Knowledge,
    shelf: &SteadyShelf,
) -> ReadyPaths {
    let orders = project.steady_orders().into_iter();
    let told = orders.map(|order| {
        let Some(SteadyAsk { question, need }) = SteadyAsk::of(project, &order) else {
            return (order, settled(None));
        };
        // Ответ уже есть, и он же стоит в окне: второй раз считать его незачем, даже если это отказ.
        let told = match knowledge.steady_pictures().settled(&question) {
            Some(answer) => settled(answer.and_then(path_in).map(Arc::clone)),
            None => found(steady_known(shelf, &[need]).0.remove(0)),
        };
        (order, told)
    });
    told.collect()
}

/// То же по одной только полке: так пути ищут помощники, документа с ответами у них нет. Рядом — куски краёв, без которых картинку приближают сильнее.
pub(crate) fn shelved_paths(project: &Project, shelf: &SteadyShelf) -> (ReadyPaths, Vec<EdgePart>) {
    let orders = project.steady_orders();
    let needs: Vec<_> = orders.iter().map(|order| need_of(project, order)).collect();
    let (paths, lacking) =
        steady_known(shelf, &needs.iter().flatten().cloned().collect::<Vec<_>>());
    let mut paths = paths.into_iter();
    let told = orders.into_iter().zip(&needs).map(|(order, need)| {
        let path = need.as_ref().and_then(|_| paths.next());
        (order, path.map_or(settled(None), found))
    });
    (told.collect(), lacking)
}

/// То, что нашлось на полке. Чего не нашлось, то ещё не посчитано; держаться не за что — это ответ, и другого не будет.
fn found(path: KnownPath) -> Told<Arc<Steadied>> {
    match path {
        KnownPath::Ready(path) => settled(Some(path)),
        KnownPath::Hopeless => settled(None),
        KnownPath::Missing => Told::NotReady,
    }
}

/// Окончательный ответ. `None` — не вышло: клип показывают, как он снят.
pub const fn settled(path: Option<Arc<Steadied>>) -> Told<Arc<Steadied>> {
    Told::Exact(path)
}

/// Исполнитель для проверок: ответ задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use media_engine::{error::EngineError, steady::EdgePart};
    use std::sync::{Mutex, MutexGuard};

    /// Чем отвечают на просьбу.
    #[derive(Clone, Debug, PartialEq)]
    pub enum SteadyProgress {
        Working(f32),
        Ready(Arc<Steadied>),
        Failed(EngineError),
    }

    #[derive(Default)]
    pub struct FakeState {
        /// Что мерили, по порядку. Замер стоит здесь, и пока он идёт.
        pub measured: Vec<Filmed>,
        /// Сколько замера позади. `None` — мерят мгновенно.
        pub measuring: Option<f32>,
        /// Почему измерить не выходит.
        pub unmeasurable: Option<EngineError>,
        /// Сколько раз посреди замера рассказали о доле и спросили, нужен ли он ещё.
        pub steps: usize,
        /// На что отвечали, по порядку. Последняя просьба стоит здесь, и пока на неё отвечают.
        pub asked: Vec<SteadyNeed>,
        /// Один ответ на все просьбы. `None` — работа только началась.
        pub progress: Option<SteadyProgress>,
        /// Падает ли счёт, ничего не сказав.
        pub crashes: bool,
        /// Каких кусков краёв ещё нет на диске. Кладёт их туда проверка: она отсюда и убирает.
        pub lacking: Vec<EdgePart>,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeSteadyMaking(Arc<Mutex<FakeState>>);

    impl FakeSteadyMaking {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::DirectEdits;
    use crate::{
        editor::{EditorCommand, EditorController},
        model::{
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            project::{ClipSpec, Place, Speed, TrackKind},
            settings::FrameSize,
            time::{TimeRange, TimeSpan},
        },
    };

    /// Программе рисуют кадр тем же путём, что и окну: он уже посчитан, и искать его на полке незачем. Не вышло — тоже ответ, и ждать больше нечего.
    #[test]
    fn a_path_the_document_knows_is_not_sought_on_the_shelf() {
        let mut project = Project::new(Default::default());
        let length = Time::try_from_secs_f64(2.0).unwrap();
        let film = MediaSourceSpec::new("shaky.mp4", MediaStreams::only(MediaKind::Video), length)
            .with_video_frame_size(FrameSize::new(1920, 1080).unwrap())
            .with_path("/nonexistent/shaky.mp4");
        let media = project.add_source(film).unwrap();
        let track = project.add_track(TrackKind::Video, "V1");
        let range = TimeRange::new(Time::ZERO, length).unwrap();
        let clip = ClipSpec::media("shaky", media, range, Time::ZERO, Speed::NORMAL);
        let clip = project.add_clip(track, clip).unwrap();
        let command = EditorCommand::SetClipSteadiness {
            clip,
            steadiness: Some(Steadiness::default()),
        };
        let mut editor = EditorController::new(project);
        editor.apply(Place::MAIN, command).unwrap();
        let project = editor.document();
        let ask = SteadyAsk::all_of(project).remove(0);
        let shelf = SteadyShelf {
            folder: "/nonexistent".into(),
            edges: "/nonexistent".into(),
            limit: 0,
        };
        let waiting = |told: Option<Told<SteadyPicture>>| {
            let told = told.map(|told| (ask.question.clone(), told));
            let knowledge = Knowledge::default().with_steady_pictures(told.into_iter().collect());
            let paths = known_paths(project, &knowledge, &shelf);
            (paths.waiting().count(), paths.len())
        };
        let path = Arc::new(Steadied::shifted([0.05, 0.0], 1.1, None));
        assert_eq!(waiting(None), (1, 0));
        assert_eq!(waiting(Some(Told::Exact(Some(picture_of(path))))), (0, 1));
        assert_eq!(waiting(Some(Told::Exact(None))), (0, 0));
    }

    /// Плеер спрашивает готовые пути каждый кадр. Те же пути обязаны быть равны прежним, иначе он собирал бы
    /// монтаж заново без конца; а посчитанный заново путь обязан отличаться, даже если ведёт туда же.
    #[test]
    fn the_same_ready_paths_look_the_same_to_the_document() {
        let mut project = Project::new(Default::default());
        let video = MediaStreams::only(MediaKind::Video);
        let length = Time::try_from_secs_f64(2.0).unwrap();
        let source = MediaSourceSpec::new("shaky.mp4", video, length);
        let order = SteadyOrder {
            source: project.add_source(source).unwrap(),
            steadiness: Steadiness::default(),
            span: TimeSpan::new(Time::ZERO, length),
        };
        let made = || Arc::new(Steadied::shifted([0.05, 0.0], 1.1, None));
        let path = made();
        let shown = |path: &Arc<Steadied>| {
            let ready = [(order, settled(Some(path.clone())))];
            let ready: ReadyPaths = ready.into_iter().collect();
            ready.pictures(&project)
        };
        assert_eq!(shown(&path), shown(&path));
        assert_ne!(shown(&path), shown(&made()));

        // И ведёт путь туда, куда сказал движок.
        let pictures = shown(&path);
        let question = project.steady_question(order).unwrap();
        let place = pictures.told(&question).shown().unwrap();
        let place = place.path();
        let moved = place.place(Time::ZERO, MaskVector::new(0.0, 0.0));
        let expected = path.place(to_media_time(Time::ZERO), [0.0; 2]);
        assert_eq!([moved.x, moved.y], expected.map(|side| side as f32));
        assert!(moved.x != 0.0);
    }
}
