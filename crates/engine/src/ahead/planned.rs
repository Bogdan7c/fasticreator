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

    /// Новость, каких бывают десятки в секунду: план от неё почти никогда не меняется, и ждать его из-за неё никто не должен. Ответ — изменился ли.
    fn overhear(&mut self, news: Self::News) -> bool {
        self.note(news);
        true
    }

    /// `is_stale` — спросили уже о другом монтаже, и этот досчитывать незачем. `None` — считать пока нечем или незачем: спросят снова — попробуют снова.
    fn plan(
        &mut self,
        question: &Self::Question,
        is_stale: &dyn Fn() -> bool,
    ) -> Option<Self::Plan>;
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
    /// На какой вопрос окна он отвечает.
    answers: Option<P::Question>,
    calls: Vec<Wake>,
    /// Пока его держат, поток планов окну не отвечает: проверка застаёт пересчёт посередине не по везению.
    #[cfg(any(test, feature = "test-support"))]
    gate: Arc<Mutex<()>>,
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
    /// Новость, из-за которой плана не ждут.
    Aside(P::News),
}

impl<P: Planning> Planned<P> {
    pub fn new(fresh: impl Fn() -> P + Send + Sync + 'static) -> Self {
        Self(Arc::new(Mutex::new(Kept {
            fresh: Arc::new(fresh),
            asked: None,
            plan: Arc::default(),
            answers: None,
            calls: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            gate: Arc::default(),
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

    /// О том ли монтаже последний план, который на экране. Пока считают новый, план ещё о прежнем, и за нынешний его не выдают. Экрана нет — спорить не с кем.
    pub fn is_of_shown(&self) -> bool {
        let kept = self.kept();
        let asked = kept.asked.as_ref();
        asked.is_none_or(|asked| {
            let answered = kept.answers.as_ref();
            answered.is_some_and(|answered| P::is_about(asked, answered))
        })
    }

    /// На какой вопрос отвечает последний план, который на экране. `None` — ни на какой ещё.
    pub fn answered(&self) -> Option<P::Question> {
        self.kept().answers.clone()
    }

    /// План монтажа на экране, если его уже досчитали. За новое берутся только по такому: в прежнем стоит и то, что с тех пор сделали.
    pub fn settled_of_shown(&self) -> Option<Arc<P::Plan>> {
        let kept = self.kept();
        let is_settled = kept.asked.is_some() && kept.given == kept.heard;
        is_settled.then(|| Arc::clone(&kept.plan))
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

    /// То же, но спрашивает не окно: переменилось то, что в прежнем вопросе записано. Окно могли и свернуть, и другого вопроса от него не дождаться. Ответ — есть ли монтаж на
    /// экране: если нет, спрашивать не о чем. `change` зовут под замком, ему можно только помнить.
    pub fn asks_again(&self, change: impl FnOnce(&mut P::Question)) -> bool {
        let mut kept = self.kept();
        let Some(mut question) = kept.asked.clone() else {
            return false;
        };
        change(&mut question);
        if kept.asked.as_ref() != Some(&question) {
            kept.asked = Some(question);
            self.ask(&mut kept, Ask::Shown);
        }
        true
    }

    /// Экрана нет, и спросят, как идут дела, — рассказать больше не о чем, кроме этого плана. Говорит спросивший, а не поток планов: проект, о котором он
    /// спрашивал, к этому мигу могли закрыть.
    pub fn shows_unasked(&self, plan: &Arc<P::Plan>) {
        let mut kept = self.kept();
        if kept.asked.is_none() {
            kept.plan = Arc::clone(plan);
        }
    }

    /// Спрашивает о монтаже, которого на экране нет: ответ придёт один раз. Не пришёл — считать нечем.
    pub fn ask_once(&self, question: P::Question) -> Receiver<Arc<P::Plan>> {
        let (answer, heard) = channel();
        let ask = Ask::Once(Box::new(question), answer);
        self.ask(&mut self.kept(), ask);
        heard
    }

    /// Рассказывает то, чего нет в вопросе. Ни о чём ещё не спрашивали — и помнить это некому: первый вопрос застанет всё как есть.
    pub fn tell(&self, news: P::News) {
        let mut kept = self.kept();
        if kept.planner.is_some() {
            self.ask(&mut kept, Ask::News(news));
        }
    }

    /// То же о мелочи: прежний план остаётся в силе, пока она его не изменит.
    pub fn mention(&self, news: P::News) {
        let mut kept = self.kept();
        if kept.planner.is_some() {
            self.ask(&mut kept, Ask::Aside(news));
        }
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget(&self) {
        let mut kept = self.kept();
        (kept.asked, kept.answers) = (None, None);
        kept.plan = Arc::default();
    }

    /// Держа этот замок, проверка не даёт ответить окну.
    #[cfg(any(test, feature = "test-support"))]
    pub fn gate(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.kept().gate)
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
        let is_awaited = !matches!(ask, Ask::Aside(_));
        if planner.send(ask).is_ok() {
            kept.given += u64::from(is_awaited);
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
        let mut is_moved = false;
        // Пока считали прежнее, могли спросить о многом: об экране отвечают на последнее.
        for ask in std::iter::once(first).chain(asks.try_iter()) {
            heard += u64::from(!matches!(ask, Ask::Aside(_)));
            match ask {
                Ask::Shown => {}
                Ask::Once(question, answer) => once.push((question, answer)),
                Ask::News(news) => planning.note(news),
                Ask::Aside(news) => is_moved |= planning.overhear(news),
            }
        }
        for (question, answer) in once {
            let Some(plan) = planning.plan(&question, &|| false).map(Arc::new) else {
                continue;
            };
            // Спросивший мог и уйти.
            let _ = answer.send(plan);
        }
        let Some(kept) = kept.upgrade() else {
            return;
        };
        if heard > 0 || is_moved {
            answer_the_window(planning, &kept, heard);
        }
    }
}

/// Составляет план того, что на экране. Новости меняют его, даже когда монтаж прежний.
fn answer_the_window<P: Planning>(planning: &mut P, kept: &Mutex<Kept<P>>, heard: u64) {
    #[cfg(any(test, feature = "test-support"))]
    let gate = Arc::clone(&lock(kept).gate);
    #[cfg(any(test, feature = "test-support"))]
    let _passed = gate.lock().unwrap_or_else(PoisonError::into_inner);
    let question = lock(kept).asked.clone();
    let plan = question.as_ref().and_then(|own| {
        let is_stale = || {
            let asked = &lock(kept).asked;
            asked.as_ref().is_none_or(|asked| !P::is_about(asked, own))
        };
        planning.plan(own, &is_stale)
    });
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
        if plan.is_some() {
            kept.answers = question;
        }
        let plan = plan.filter(|plan| *kept.plan != *plan);
        // О мелочи, которая плана не изменила, рассказывать нечего.
        if heard == 0 && plan.is_none() {
            return;
        }
        if let Some(plan) = plan {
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
