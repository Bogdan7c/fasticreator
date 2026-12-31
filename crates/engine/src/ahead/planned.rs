//! План, который считает свой поток: спрашивают о нём в каждом кадре окна, а ходит он на диск.
use media_engine::playback::Wake;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError, Weak,
    mpsc::{Receiver, Sender, channel},
};

/// Чего не хватает монтажу и что об этом стало известно. Живёт в потоке планов и помнит то, чего нет в вопросе: записи о видеокарте, неудачи.
pub(super) trait Planning: Send + 'static {
    /// О чём спрашивают. Сравнивают вопросы в каждом кадре: такой же второй раз не считают.
    type Question: Clone + PartialEq + Send + 'static;
    type Plan: Default + PartialEq + Send + Sync + 'static;
    /// Что стало известно не из вопроса.
    type News: Send + 'static;

    /// Имя потока.
    const NAME: &'static str;

    /// Об одном ли монтаже оба вопроса. План прежнего монтажа новому не показывают.
    fn is_about(one: &Self::Question, other: &Self::Question) -> bool;

    fn note(&mut self, news: Self::News);

    /// `None` — считать пока нечем. Спросят снова — попробуют снова.
    fn plan(&mut self, question: &Self::Question) -> Option<Self::Plan>;
}

/// Копия указывает на ту же память. Поток заводят на первый вопрос, и живёт он, пока жива память.
pub(super) struct Planned<P: Planning>(Arc<Mutex<Kept<P>>>);

impl<P: Planning> Clone for Planned<P> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// Собирает того, кто считает: поток мог и упасть, и следующему вопросу нужен новый.
type Fresh<P> = Arc<dyn Fn() -> P + Send + Sync>;

struct Kept<P: Planning> {
    fresh: Fresh<P>,
    /// О чём спросило окно. `None` — монтажа на экране нет.
    asked: Option<P::Question>,
    plan: Arc<P::Plan>,
    calls: Vec<Wake>,
    planner: Option<Sender<Ask<P>>>,
    /// Сколько вопросов и новостей потоку отдали и сколько он уже учёл.
    given: u64,
    heard: u64,
}

enum Ask<P: Planning> {
    /// Спросило окно. О чём, лежит в [`Kept::asked`]: отвечают на последнее.
    Shown,
    /// Монтаж, которого на экране нет.
    Once(Box<P::Question>, Sender<Arc<P::Plan>>),
    News(P::News),
}

impl<P: Planning> Planned<P> {
    pub fn new(fresh: impl Fn() -> P + Send + Sync + 'static) -> Self {
        Self(Arc::new(Mutex::new(Kept {
            fresh: Arc::new(fresh),
            asked: None,
            plan: Arc::default(),
            calls: Vec::new(),
            planner: None,
            given: 0,
            heard: 0,
        })))
    }

    fn kept(&self) -> MutexGuard<'_, Kept<P>> {
        lock(&self.0)
    }

    /// Кого звать, когда план монтажа на экране готов, пусть и прежний: его ждали.
    pub fn calls(&self, wake: Wake) {
        self.kept().calls.push(wake);
    }

    pub fn call(&self) {
        let calls = self.kept().calls.clone();
        calls.iter().for_each(|call| call());
    }

    /// Что ответило бы окно, спроси его, что на экране.
    pub fn asked(&self) -> Option<P::Question> {
        self.kept().asked.clone()
    }

    /// План монтажа на экране. `None` — его там нет, и готовить самим не для кого.
    pub fn of_shown(&self) -> Option<Arc<P::Plan>> {
        let kept = self.kept();
        kept.asked.is_some().then(|| Arc::clone(&kept.plan))
    }

    /// Последний составленный план, о каком бы монтаже ни спрашивали.
    pub fn plan(&self) -> Arc<P::Plan> {
        Arc::clone(&self.kept().plan)
    }

    /// То же, но `None`, пока считают: судить по прежнему рано.
    pub fn settled(&self) -> Option<Arc<P::Plan>> {
        let kept = self.kept();
        (kept.given == kept.heard).then(|| Arc::clone(&kept.plan))
    }

    /// Спрашивает окно, в каждом кадре. Диска здесь нет: о том же молчат, о другом считают в своём потоке и зовут.
    pub fn seek(&self, question: P::Question) {
        let mut kept = self.kept();
        if kept.asked.as_ref() != Some(&question) {
            kept.asked = Some(question);
            self.ask(&mut kept, Ask::Shown);
        }
    }

    /// Спрашивает о монтаже, которого на экране нет: ответ придёт один раз. Не пришёл — считать нечем.
    pub fn ask_once(&self, question: P::Question) -> Receiver<Arc<P::Plan>> {
        let (answer, heard) = channel();
        let ask = Ask::Once(Box::new(question), answer);
        self.ask(&mut self.kept(), ask);
        heard
    }

    pub fn tell(&self, news: P::News) {
        self.ask(&mut self.kept(), Ask::News(news));
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget(&self) {
        let mut kept = self.kept();
        kept.asked = None;
        kept.plan = Arc::default();
    }

    /// Дальше считает другой: у проверки записи свои.
    #[cfg(any(test, feature = "test-support"))]
    pub fn replaces(&self, fresh: impl Fn() -> P + Send + Sync + 'static) {
        let mut kept = self.kept();
        kept.fresh = Arc::new(fresh);
        (kept.asked, kept.planner) = (None, None);
        kept.heard = kept.given;
    }

    fn ask(&self, kept: &mut Kept<P>, ask: Ask<P>) {
        let planner = match &kept.planner {
            Some(planner) => planner,
            None => match start(Arc::downgrade(&self.0), &kept.fresh) {
                Ok(planner) => kept.planner.insert(planner),
                Err(error) => return eprintln!("Поток {} не завёлся: {error}", P::NAME),
            },
        };
        if planner.send(ask).is_ok() {
            kept.given += 1;
        } else {
            // Слова паники уже в потоке ошибок. Следующий вопрос заведёт новый поток, а этот остаётся без ответа.
            kept.planner = None;
            kept.heard = kept.given;
        }
    }
}

fn start<P: Planning>(
    kept: Weak<Mutex<Kept<P>>>,
    fresh: &Fresh<P>,
) -> std::io::Result<Sender<Ask<P>>> {
    let (asks, heard) = channel();
    let mut planning = fresh();
    let thread = std::thread::Builder::new().name(P::NAME.to_owned());
    thread.spawn(move || run(&mut planning, &kept, &heard))?;
    Ok(asks)
}

fn run<P: Planning>(planning: &mut P, kept: &Weak<Mutex<Kept<P>>>, asks: &Receiver<Ask<P>>) {
    while let Ok(first) = asks.recv() {
        let mut once = Vec::new();
        let mut heard = 0;
        // Пока считали прежнее, могли спросить о многом: об экране отвечают на последнее.
        for ask in std::iter::once(first).chain(asks.try_iter()) {
            heard += 1;
            match ask {
                Ask::Shown => {}
                Ask::Once(question, answer) => once.push((question, answer)),
                Ask::News(news) => planning.note(news),
            }
        }
        for (question, answer) in once {
            let Some(plan) = planning.plan(&question).map(Arc::new) else {
                continue;
            };
            let Some(kept) = kept.upgrade() else {
                return;
            };
            let mut kept = lock(&kept);
            if kept.asked.is_none() {
                // Окна нет, и спросят, как идут дела, — рассказать больше не о чем.
                kept.plan = Arc::clone(&plan);
            }
            drop(kept);
            // Спросивший мог и уйти.
            let _ = answer.send(plan);
        }
        let Some(kept) = kept.upgrade() else {
            return;
        };
        answer_the_window(planning, &kept, heard);
    }
}

/// Составляет план того, что на экране. Новости меняют его, даже когда монтаж прежний.
fn answer_the_window<P: Planning>(planning: &mut P, kept: &Mutex<Kept<P>>, heard: u64) {
    let question = lock(kept).asked.clone();
    let plan = question.as_ref().and_then(|own| planning.plan(own));
    let calls = {
        let mut kept = lock(kept);
        kept.heard += heard;
        let is_about_shown = match (&kept.asked, &question) {
            (Some(asked), Some(own)) => P::is_about(asked, own),
            // Проект закрыли, пока считали, или монтаж уже другой: о нём спросили следом.
            _ => false,
        };
        if !is_about_shown {
            return;
        }
        if let Some(plan) = plan.filter(|plan| *kept.plan != *plan) {
            kept.plan = Arc::new(plan);
        }
        kept.calls.clone()
    };
    calls.iter().for_each(|call| call());
}

fn lock<P: Planning>(kept: &Mutex<Kept<P>>) -> MutexGuard<'_, Kept<P>> {
    // Перемены в памяти неделимы: упавший хозяин её не портит.
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}
