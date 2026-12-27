//! Стабилизация глазами приложения: просьбы документа становятся заказами движку, а готовые пути —
//! переводом точек, по которому едут титры, маски и ручки.
use super::to_media_time;
use crate::model::{
    knowledge::Told,
    mask::MaskVector,
    project::Project,
    steadiness::{
        EdgeCover, Steadiness, SteadyMode, SteadyOrder, SteadyPath, SteadyPicture, SteadyPictures,
    },
    time::Time,
};
use media_engine::{
    steady::{
        EdgePart, Filmed, HeldFrame, Hold, Steadied, SteadyBy, SteadyMaker, SteadyNeed,
        SteadyProgress, SteadyShelf, SteadyWish,
    },
    time::MediaRange,
};
use std::sync::Arc;

/// Окно соседей при полной силе, в секундах.
const WIDEST_WINDOW: f64 = 2.0;

/// Готовый путь движка глазами документа.
#[derive(Debug)]
struct MadePath(Arc<Steadied>);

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
pub(crate) fn need_of(project: &Project, order: &SteadyOrder) -> Option<SteadyNeed> {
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
pub(crate) fn needs_of(project: &Project) -> Vec<(SteadyOrder, SteadyNeed)> {
    let orders = project.steady_orders().into_iter();
    orders
        .filter_map(|order| Some((order, need_of(project, &order)?)))
        .collect()
}

/// Сила в процентах → окно в секундах. Квадрат: у слабой стабилизации ползунок точнее.
fn window_of(steadiness: &Steadiness) -> f64 {
    WIDEST_WINDOW * (f64::from(steadiness.strength()) / 100.0).powi(2)
}

/// Пути камеры и просьбы, которым они отвечают. Путь бывает прежним: он стоит на экране, пока считается новый.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReadyPaths(Arc<[(SteadyOrder, Told<Arc<Steadied>>)]>);

impl ReadyPaths {
    pub(crate) fn get(&self, order: &SteadyOrder) -> Option<&Arc<Steadied>> {
        let mut known = self.0.iter();
        let (_, told) = known.find(|(known, _)| known == order)?;
        told.peek()
    }

    /// Сколько путей есть чем показать.
    pub(crate) fn len(&self) -> usize {
        let told = self.0.iter();
        told.filter(|(_, told)| told.peek().is_some()).count()
    }

    /// Те же ответы для документа `project`, о котором спрашивали.
    pub(crate) fn pictures(&self, project: &Project) -> SteadyPictures {
        let told = self.0.iter();
        told.filter_map(|(order, told)| {
            let picture = |path: Arc<Steadied>| Some(SteadyPicture::new(Arc::new(MadePath(path))));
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

/// То, что нашлось готовым. Чего не нашлось, то ещё не посчитано.
pub(crate) fn found(path: Option<Arc<Steadied>>) -> Told<Arc<Steadied>> {
    path.map_or(Told::NotReady, |path| Told::Exact(Some(path)))
}

/// Окончательный ответ. `None` — не вышло: клип показывают, как он снят.
pub(crate) const fn settled(path: Option<Arc<Steadied>>) -> Told<Arc<Steadied>> {
    Told::Exact(path)
}

/// Тот, кто считает пути открытого монтажа.
pub(crate) trait SteadyMaking {
    /// Говорит, что нужно теперь; прежние просьбы забываются.
    fn want(&mut self, needs: Vec<SteadyNeed>);
    /// `None`: об этом не просили.
    fn progress(&self, need: &SteadyNeed) -> Option<SteadyProgress>;
    /// Что показывать сейчас: готовый путь или прежний, пока считается новый.
    fn shown(&self, need: &SteadyNeed) -> Option<Arc<Steadied>>;
    /// Меняется с каждым готовым ответом.
    fn edition(&self) -> u64;
    /// Куски краёв, без которых картинку приходится приближать сильнее.
    fn lacking_edges(&self) -> Vec<EdgePart>;
    /// Кусок лёг на диск.
    fn edges_arrived(&self, part: &EdgePart);
}

/// Настоящая работа: на видеокарте окна, в своём потоке.
pub(crate) struct GpuSteadyMaking(SteadyMaker);

impl GpuSteadyMaking {
    /// `wake` будит окно, когда готов ещё один путь.
    pub(crate) fn new(
        gpu: gpu::Gpu,
        shelf: SteadyShelf,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        SteadyMaker::start(gpu, shelf, wake).map(Self)
    }
}

impl SteadyMaking for GpuSteadyMaking {
    fn want(&mut self, needs: Vec<SteadyNeed>) {
        self.0.want(needs);
    }

    fn progress(&self, need: &SteadyNeed) -> Option<SteadyProgress> {
        self.0.progress(need)
    }

    fn shown(&self, need: &SteadyNeed) -> Option<Arc<Steadied>> {
        self.0.shown(need)
    }

    fn edition(&self) -> u64 {
        self.0.edition()
    }

    fn lacking_edges(&self) -> Vec<EdgePart> {
        self.0.lacking_edges()
    }

    fn edges_arrived(&self, part: &EdgePart) {
        self.0.edges_arrived(part);
    }
}

/// Работа для проверок окна: ответ задаёт тест.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    #[derive(Default)]
    pub(crate) struct FakeState {
        pub(crate) wanted: Vec<SteadyNeed>,
        /// Один ответ на все просьбы. `None` — работа только началась.
        pub(crate) progress: Option<SteadyProgress>,
        /// Прежний путь: он на экране, пока новый считается.
        pub(crate) earlier: Option<Arc<Steadied>>,
        pub(crate) edition: u64,
        /// Каких кусков краёв не хватает.
        pub(crate) lacking: Vec<EdgePart>,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub(crate) struct FakeSteadyMaking(Arc<Mutex<FakeState>>);

    impl FakeSteadyMaking {
        pub(crate) fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }

        pub(crate) fn answer(&self, progress: SteadyProgress) {
            let mut state = self.state();
            state.progress = Some(progress);
            state.edition += 1;
        }
    }

    impl SteadyMaking for FakeSteadyMaking {
        fn want(&mut self, needs: Vec<SteadyNeed>) {
            self.state().wanted = needs;
        }

        fn progress(&self, need: &SteadyNeed) -> Option<SteadyProgress> {
            let state = self.state();
            let progress = state.progress.clone();
            let is_wanted = state.wanted.contains(need);
            is_wanted.then(|| progress.unwrap_or(SteadyProgress::Working(0.0)))
        }

        fn shown(&self, need: &SteadyNeed) -> Option<Arc<Steadied>> {
            match self.progress(need)? {
                SteadyProgress::Ready(steadied) => Some(steadied),
                SteadyProgress::Working(_) => self.state().earlier.clone(),
                SteadyProgress::Failed(_) => None,
            }
        }

        fn edition(&self) -> u64 {
            self.state().edition
        }

        fn lacking_edges(&self) -> Vec<EdgePart> {
            self.state().lacking.clone()
        }

        fn edges_arrived(&self, part: &EdgePart) {
            self.state().lacking.retain(|known| known != part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        time::TimeSpan,
    };
    use crate::test_support::DirectEdits;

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
