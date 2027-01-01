//! Лица в кадре файла. Окно говорит, на какой кадр смотреть, и никогда не ждёт: ответ приходит за десятые доли секунды.
//! Важен только последний заказ.
use crate::{
    error::{EngineError, Result},
    facets::Study,
    looking::{Watching, answered, still_wanted},
    render::study::{StudyDirection, StudyFit, StudyReader},
    time::MediaTime,
};
use color::Profile;
use gpu::Gpu;
use neural::{Neural, Urgency, faces::FaceFinder};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Duration,
};

pub use neural::faces::Face;

/// Крупнее не нужно: сеть всё равно смотрит на кадр уменьшенным.
const FIT: StudyFit = StudyFit::Shortest(1080);
/// Дольше исправная видеокарта лица не ищет, даже если занята другими заданиями.
const PATIENCE: Duration = Duration::from_secs(60);

/// Какой кадр посмотреть.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceOrder {
    pub file: PathBuf,
    pub profile: Option<Profile>,
    pub at: MediaTime,
    /// Кто меньше, от нуля до единицы, лицом не считается.
    pub least_sure: f32,
}

/// Что известно к этому времени.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceView {
    pub study: Study,
    /// Самые уверенные первыми.
    pub faces: Vec<Face>,
}

#[derive(Default)]
struct State {
    wanted: Option<FaceOrder>,
    /// Кадр, о котором говорит `view`.
    known: Option<FaceOrder>,
    view: FaceView,
    is_closed: bool,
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

pub struct FaceScout {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl FaceScout {
    /// `on_change` зовётся с потока работника, когда ответ готов.
    pub fn start(
        gpu: Gpu,
        neural: Neural,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("face-scout".into())
            .spawn(move || run(&known, &gpu, &FaceFinder::new(neural), &on_change))?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Просит посмотреть кадр. Тот же кадр ещё раз ничего не стоит, `None` — больше не нужно.
    pub fn look(&self, order: Option<FaceOrder>) {
        let mut state = self.shared.lock();
        if state.wanted != order {
            let study = match order {
                Some(_) => Study::Looking { share: 0.0 },
                None => Study::Idle,
            };
            state.view = FaceView {
                study,
                faces: Vec::new(),
            };
            state.wanted = order;
            self.shared.changed.notify_all();
        }
    }

    pub fn view(&self) -> FaceView {
        self.shared.lock().view.clone()
    }
}

impl Drop for FaceScout {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток поиска лиц закончился паникой");
        }
    }
}

fn run(shared: &Shared, gpu: &Gpu, finder: &FaceFinder, on_change: &dyn Fn()) {
    while let Some(order) = next(shared) {
        let outcome = order
            .as_ref()
            .map(|order| faces_of(gpu, finder, order, &|_| true));
        let mut state = shared.lock();
        // Пока смотрели, могли попросить другой кадр: этот ответ уже ни о чём.
        if state.wanted != order {
            continue;
        }
        state.known = order;
        state.view = match outcome {
            None => FaceView::default(),
            Some(Ok(faces)) => FaceView {
                study: Study::Ready,
                faces,
            },
            Some(Err(error)) => {
                eprintln!("Лица в кадре не найти: {error}");
                FaceView {
                    study: Study::Failed(error),
                    faces: Vec::new(),
                }
            }
        };
        drop(state);
        on_change();
    }
}

/// Ждёт нового заказа. `None` снаружи — пора закрываться, внутри — кадр больше не нужен.
fn next(shared: &Shared) -> Option<Option<FaceOrder>> {
    let mut state = shared.lock();
    loop {
        if state.is_closed {
            return None;
        }
        if state.known != state.wanted {
            return Some(state.wanted.clone());
        }
        let woken = shared.changed.wait(state);
        state = woken.unwrap_or_else(PoisonError::into_inner);
    }
}

/// Лица на одном кадре, для того, кто ждёт сам. Самые уверенные первыми.
pub fn faces_in(
    gpu: &Gpu,
    neural: &Neural,
    order: &FaceOrder,
    is_wanted: Watching<'_>,
) -> Result<Vec<Face>> {
    faces_of(gpu, &FaceFinder::new(neural.clone()), order, is_wanted)
}

fn faces_of(
    gpu: &Gpu,
    finder: &FaceFinder,
    order: &FaceOrder,
    is_wanted: Watching<'_>,
) -> Result<Vec<Face>> {
    still_wanted(is_wanted)?;
    let (file, direction) = (order.file.clone(), StudyDirection::Later);
    let opened = StudyReader::open(gpu.clone(), file, order.profile, direction, order.at, FIT)?;
    let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
    let frame = reader.frame(order.at)?.ok_or(EngineError::NothingToTrack)?;
    still_wanted(is_wanted)?;
    let search = finder.find(Urgency::Interactive, &frame.picture, order.least_sure);
    answered(&search, PATIENCE, is_wanted)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::test_support::{gpu, media, seconds};
    use std::time::Instant;

    /// Нарисованное лицо: овал с глазами и ртом. Сеть узнаёт и такое, а живых людей в проверках нет.
    fn portrait() -> PathBuf {
        let oval =
            |x: f64, y: f64, w: f64, h: f64| format!("lte(hypot((X-{x})/{w}\\,(Y-{y})/{h})\\,1)");
        let face = oval(400.0, 180.0, 62.0, 82.0);
        let hair = oval(400.0, 158.0, 74.0, 88.0);
        let eyes = format!(
            "({}+{})",
            oval(375.0, 165.0, 11.0, 6.0),
            oval(425.0, 165.0, 11.0, 6.0)
        );
        let brows = format!(
            "({}+{})",
            oval(375.0, 149.0, 15.0, 3.0),
            oval(425.0, 149.0, 15.0, 3.0)
        );
        let nose = oval(400.0, 192.0, 8.0, 13.0);
        let mouth = oval(400.0, 224.0, 22.0, 6.0);
        let light = format!(
            "if({eyes}+{brows}\\,40\\,if({mouth}\\,95\\,if({nose}\\,150\\,if({face}\\,178-abs(X-400)/3\\,if({hair}\\,45\\,120)))))"
        );
        let blue = format!("if({face}*(1-{eyes})\\,108\\,128)");
        let red = format!("if({mouth}\\,172\\,if({face}*(1-{eyes})\\,152\\,128))");
        media(
            "portrait.nut",
            &format!(
                "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv444p,geq=lum='{light}':cb='{blue}':cr='{red}',\
gblur=1.2 -c:v ffv1 -g 1 -color_range tv -colorspace bt709"
            ),
        )
    }

    /// Весь путь: файл → кадр → сеть → лицо на своём месте, а новый кадр забывает прежний. Кто спросил об одном кадре сам, слышит то же.
    #[test]
    fn a_drawn_face_is_found_in_a_file() {
        let neural = Neural::start(gpu(), || {}).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let scout = FaceScout::start(gpu(), neural.clone(), move || {
            let _ = tell.send(());
        })
        .unwrap();
        let until = |rule: &dyn Fn(&FaceView) -> bool| {
            let deadline = Instant::now() + PATIENCE;
            loop {
                let view = scout.view();
                if rule(&view) {
                    return view;
                }
                assert!(Instant::now() < deadline, "{view:?}");
                let _ = told.recv_timeout(Duration::from_millis(100));
            }
        };
        let order = |file| FaceOrder {
            file,
            profile: None,
            at: seconds(0.5),
            least_sure: 0.6,
        };
        assert_eq!(scout.view().study, Study::Idle);
        scout.look(Some(order(portrait())));
        assert!(matches!(scout.view().study, Study::Looking { .. }));
        let view = until(&|view| view.study == Study::Ready);
        println!("{view:?}");
        let [face] = view.faces[..] else {
            panic!("лицо одно: {view:?}")
        };
        let middle = [0, 1].map(|axis| face.corner[axis] + face.size[axis] / 2.0);
        assert!(
            (middle[0] - 0.625).abs() < 0.03 && (middle[1] - 0.5).abs() < 0.08,
            "{face:?}"
        );
        let asked_once = |is_wanted: crate::looking::Watching<'_>| {
            faces_in(&gpu(), &neural, &order(portrait()), is_wanted)
        };
        assert_eq!(asked_once(&|_| true).unwrap(), view.faces);
        assert_eq!(asked_once(&|_| false), Err(EngineError::Cancelled));
        let empty = media(
            "nobody.nut",
            "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv444p -c:v ffv1 -g 1 -color_range tv -colorspace bt709",
        );
        scout.look(Some(order(empty)));
        assert!(scout.view().faces.is_empty());
        assert!(until(&|view| view.study == Study::Ready).faces.is_empty());
        scout.look(Some(order("/нет/такого.mp4".into())));
        until(&|view| matches!(view.study, Study::Failed(_)));
        scout.look(None);
        assert_eq!(scout.view(), FaceView::default());
    }
}
