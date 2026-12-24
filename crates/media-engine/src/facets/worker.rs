//! Поверхности в своём потоке. Окно говорит, на какой кадр и куда смотрит мышь, и никогда не ждёт.
//!
//! Кадр разглядывают один раз, это секунды; потом на каждую точку ответ приходит сразу. Мышь
//! движется быстрее ответов, поэтому очереди точек нет: важна только последняя.
use super::{
    FacetOrder, Facets,
    edges::Edges,
    finder::{guesses, likeliest},
    scene::Scene,
    shared,
};
use crate::{
    error::{EngineError, Result},
    render::study::{StudyDirection, StudyFit, StudyReader},
};
use gpu::{Gpu, Texture};
use neural::{
    Neural, NeuralError, Ticket, Urgency,
    follow::{Hint, StudiedPicture},
    relief::{Relief, Surveyor},
};
use projection::{Point, Quad};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Крупнее кадр не разбираем: углы уже точнее десятой доли пикселя.
const LONGEST_SIDE: u32 = 1920;
/// Как часто проверять, нужен ли ещё ответ, которого ждём.
const GLANCE: Duration = Duration::from_millis(30);
/// Дольше исправная видеокарта кадр не разглядывает, даже если занята другими заданиями.
const PATIENCE: Duration = Duration::from_secs(120);

/// Готов ли кадр отвечать на вопросы.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Study {
    /// Кадра не дали.
    #[default]
    Idle,
    Looking {
        /// Готовая доля, от нуля до единицы.
        share: f32,
    },
    Ready,
    Failed(EngineError),
}

/// Что известно к этому времени.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FacetView {
    pub study: Study,
    /// Последняя точка, о которой узнали, и что под ней. Пустой список — ничего плоского.
    pub under: Option<(Point, Facets)>,
}

#[derive(Default)]
struct State {
    wanted: Option<FacetOrder>,
    /// Точка в долях ширины картинки от её середины.
    point: Option<Point>,
    /// Кадр, о котором говорит `view`.
    known: Option<FacetOrder>,
    view: FacetView,
    is_closed: bool,
}

impl State {
    fn is_current(&self, order: &FacetOrder) -> bool {
        !self.is_closed && self.wanted.as_ref() == Some(order)
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Под замком только заказ и ответ: паника соседа их не портит.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct FacetScout {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl FacetScout {
    /// `on_change` зовётся с потока работника, когда ответ изменился.
    pub fn start(
        gpu: Gpu,
        neural: Neural,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("facets".into())
            .spawn(move || {
                Worker {
                    shared: known,
                    gpu,
                    neural,
                    on_change: &on_change,
                    edges: None,
                    frame: None,
                }
                .run();
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Просит разглядеть кадр. Тот же кадр ещё раз ничего не стоит, `None` освобождает память.
    pub fn look(&self, order: Option<FacetOrder>) {
        let mut state = self.shared.lock();
        if state.wanted != order {
            state.point = None;
            state.view = FacetView::default();
            if order.is_some() {
                state.view.study = Study::Looking { share: 0.0 };
            }
            state.wanted = order;
            self.shared.changed.notify_all();
        }
    }

    /// Спрашивает, что под точкой кадра. Отсчёт тот же, что у ответа: доли ширины от середины.
    pub fn point(&self, at: Point) {
        let mut state = self.shared.lock();
        if state.point != Some(at) {
            state.point = Some(at);
            self.shared.changed.notify_all();
        }
    }

    pub fn view(&self) -> FacetView {
        self.shared.lock().view.clone()
    }
}

impl Drop for FacetScout {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток поверхностей закончился паникой");
        }
    }
}

/// Кадр, который уже разглядели.
struct StudiedFrame {
    picture: Texture,
    /// `None` — в кадре нет ни одной поверхности, например одно небо.
    scene: Option<Scene>,
    things: Option<StudiedPicture>,
}

enum Work {
    Study(Option<FacetOrder>),
    Answer(FacetOrder, Point),
}

struct Worker<'a> {
    shared: Arc<Shared>,
    gpu: Gpu,
    neural: Neural,
    on_change: &'a dyn Fn(),
    /// Шейдер краёв собирается при первой надобности.
    edges: Option<Edges>,
    frame: Option<StudiedFrame>,
}

impl Worker<'_> {
    fn run(&mut self) {
        while let Some(work) = self.next() {
            match work {
                Work::Study(order) => self.study(order),
                Work::Answer(order, at) => self.answer(&order, at),
            }
            (self.on_change)();
        }
    }

    /// Ждёт дела. `None` — пора закрываться.
    fn next(&self) -> Option<Work> {
        let mut state = self.shared.lock();
        loop {
            if state.is_closed {
                return None;
            }
            if state.known != state.wanted {
                return Some(Work::Study(state.wanted.clone()));
            }
            let answered = state.view.under.as_ref().map(|(at, _)| *at);
            if state.view.study == Study::Ready
                && let (Some(order), Some(at)) = (&state.wanted, state.point)
                && answered != Some(at)
            {
                return Some(Work::Answer(order.clone(), at));
            }
            state = self
                .shared
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn study(&mut self, order: Option<FacetOrder>) {
        // Прежний кадр больше не нужен, а новому понадобится его память.
        self.frame = None;
        let outcome = order.as_ref().map(|order| self.studied(order));
        let mut state = self.shared.lock();
        if state.wanted != order {
            return;
        }
        state.known = order;
        state.view.study = match outcome {
            None => Study::Idle,
            Some(Ok(frame)) => {
                self.frame = Some(frame);
                Study::Ready
            }
            Some(Err(error)) => {
                eprintln!("Поверхности кадра не найдены: {error}");
                Study::Failed(error)
            }
        };
    }

    fn studied(&self, order: &FacetOrder) -> Result<StudiedFrame> {
        let opened = StudyReader::open(
            self.gpu.clone(),
            order.file.clone(),
            order.profile,
            StudyDirection::Later,
            order.at,
            StudyFit::Longest(LONGEST_SIDE),
        )?;
        let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
        let frame = reader.frame(order.at)?.ok_or(EngineError::NothingToTrack)?;
        // Декодер держит свои кадры в видеопамяти, а дальше он не нужен.
        drop(reader);
        let picture = frame.picture;
        let things = order.cutout.as_ref().map(|folder| {
            StudiedPicture::study(
                &self.gpu,
                &self.neural,
                folder.clone(),
                Urgency::Interactive,
                picture.clone(),
            )
        });
        let surveyor = Surveyor::new(self.gpu.clone(), self.neural.clone(), order.relief.clone());
        let relief = surveyor.survey(Urgency::Interactive, &picture)?;
        let relief: Relief = self.awaited(&relief, order)?;
        let things = things.map(|things| self.awaited(&things, order));
        let size = picture.size();
        let aspect = f64::from(size.height) / f64::from(size.width);
        Ok(StudiedFrame {
            scene: Scene::new(&relief, aspect),
            things: things.transpose()?,
            picture,
        })
    }

    /// Ждёт ответа сети, пока он нужен, и рассказывает, сколько готово.
    fn awaited<T>(&self, ticket: &Ticket<T>, order: &FacetOrder) -> Result<T> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(outcome) = ticket.wait(GLANCE) {
                return Ok(outcome?);
            }
            let mut state = self.shared.lock();
            if !state.is_current(order) {
                return Err(EngineError::Cancelled);
            }
            if Instant::now() > deadline {
                return Err(NeuralError::Stopped.into());
            }
            if let Study::Looking { share } = &mut state.view.study {
                *share = share.max(ticket.progress());
            }
            drop(state);
            (self.on_change)();
        }
    }

    fn answer(&mut self, order: &FacetOrder, at: Point) {
        let outcome = self.facets(order, at);
        let mut state = self.shared.lock();
        if !state.is_current(order) {
            return;
        }
        match outcome {
            Ok(facets) => state.view.under = Some((at, facets)),
            Err(error) => {
                eprintln!("Поверхность под точкой не найдена: {error}");
                state.view.study = Study::Failed(error);
            }
        }
    }

    fn facets(&mut self, order: &FacetOrder, at: Point) -> Result<Facets> {
        let Some(frame) = &self.frame else {
            return Ok(Facets::default());
        };
        let Some(scene) = &frame.scene else {
            return Ok(Facets::default());
        };
        let at = shared(at, scene.aspect);
        let cutouts = match &frame.things {
            Some(things) => {
                let ticket = things.ask(
                    Urgency::Interactive,
                    Hint::point(at.map(|share| share as f32)),
                );
                self.awaited(&ticket, order)?
            }
            None => Vec::new(),
        };
        let mut found = guesses(scene, at, &cutouts);
        let edges = match &mut self.edges {
            Some(edges) => edges,
            none => none.insert(Edges::new(self.gpu.clone())?),
        };
        let mut corners: Vec<Quad> = found.iter().map(|facet| facet.corners).collect();
        let clarity = edges.snap(&frame.picture, &mut corners)?;
        for (facet, corners) in found.iter_mut().zip(corners) {
            facet.corners = corners;
        }
        Ok(Facets {
            likely: likeliest(&found, &clarity),
            found,
        })
    }
}
