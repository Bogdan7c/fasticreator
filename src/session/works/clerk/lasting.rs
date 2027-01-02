//! Просьбы, которые остаются в силе.
//!
//! Пока работа шла, её вход поменяли, и она кончилась `outdated`. Чужой программе так и говорят: решать ей. А человек ждёт не работы, а дела — субтитров в файле, ровного звука,
//! найденного предмета, — и окно его могло быть уже свёрнуто. Поэтому своя просьба повторяется сама: о том же, но уже о нынешнем монтаже той же ветки.
//!
//! Билет у неё один на все попытки: до самого конца он говорит о нынешней, а между ними — «в очереди». Повторы кончаются вместе с делом: вышло, отказали, остановили, не стало ветки
//! или проекта. Нужно ли дело ещё, решает служба: повтор для неё — обычная просьба.
//!
//! Остаться в силе — значит посчитать заново, а не переписать более новое решение человека. Что именно работа заменит, она называет сама ([`Craft::replaces`]), и здесь помнят, каким это было
//! при первой попытке. Поправили это, убрали или отменили — повтора не будет, сколько бы попыток ни прошло, и отказ говорит, что именно изменилось: `job.target_changed`.
//!
//! [`Craft::replaces`]: crate::session::works::craft::Craft::replaces
use super::{Early, Fate, Look, Ripeness, Scribe, Terms, Ticket, UNTIL_A_RING};
use crate::{
    editor::DocumentRevision, identity::SystemIdentities, model::identity::IdentitySource as _,
};
use kernel::{Link, Session, View, target_among};
use protocol::{
    Action, InputVersions, JobState, OperationId, Refusal, RefusalCode, Value, VariantId,
};
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

/// Столько монтаж ветки стоит нетронутым, прежде чем просят снова. Не настройка: рука, которая тянет ползунок, меняет его чаще, и работа на каждый его шаг была бы брошена на полпути, а
/// человек этой паузы не замечает.
const CALM: Duration = Duration::from_millis(250);
/// Дольше этого покоя не ждут: правки, которые идут без перерыва, — чужая программа двигает метки, рука так и не отпустила, — откладывали бы повтор вечно. Не настройка: при обычной
/// работе монтаж успокаивается раньше, и срока никто не замечает, а при непрерывных правках повтор раз в несколько секунд не мешает ни им, ни дороже не обходится.
const PATIENCE: Duration = Duration::from_secs(3);

/// Чего просят, пока не выйдет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pursuit {
    /// Ветка, о которой просьба. Она же названа и во входе: другую за человека не выбирают.
    pub variant: VariantId,
    pub former: Former,
}

/// Знает ли повтор, какую работу он повторяет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Former {
    Unnamed,
    /// Ключ самой первой просьбы кладут в это поле входа: служба сверяет с нею, о том ли просят.
    NamedIn(&'static str),
}

/// Судьба такой просьбы: она та же, что у нынешней работы, пока та не устарела.
#[derive(Debug)]
pub(super) struct Lasting {
    now: Ticket,
    if_outdated: Verdict,
}

/// Чем считать просьбу, когда нынешняя работа устарела.
#[derive(Clone, Debug)]
pub(super) enum Verdict {
    /// Повторят. Пока монтаж не успокоился, она стоит в очереди.
    Again,
    GivenUp,
    Refused(Refusal),
}

impl Lasting {
    pub fn now(&self) -> Ticket {
        self.now.clone()
    }

    pub fn ends(&mut self, verdict: Verdict) {
        self.if_outdated = verdict;
    }

    pub fn verdict(&self) -> Verdict {
        self.if_outdated.clone()
    }
}

impl Verdict {
    /// Как дела у просьбы, если у её работы они такие.
    pub fn about(self, look: Look) -> Look {
        if look.state != JobState::Outdated {
            return look;
        }
        let state = match self {
            Self::Again => JobState::Queued { ahead: None },
            Self::GivenUp => JobState::Cancelled,
            Self::Refused(refusal) => JobState::Failed { refusal },
        };
        state.into()
    }
}

/// Сколько монтаж уже стоит и сколько этого ждут.
struct Calm {
    at: Option<DocumentRevision>,
    since: Instant,
    /// Когда впервые спросили: отсюда считают названный срок.
    asked_first: Option<Instant>,
}

impl Calm {
    fn unknown() -> Self {
        Self {
            at: None,
            since: Instant::now(),
            asked_first: None,
        }
    }

    /// Сколько ещё ждать. `None` — он успокоился, или ждали уже достаточно.
    fn left(&mut self, view: &View, now: Instant) -> Option<Duration> {
        let is_moving = self.at != Some(view.revision) || view.gesture.is_some();
        if is_moving {
            self.at = Some(view.revision);
            self.since = now;
        }
        let first = *self.asked_first.get_or_insert(now);
        let stood = now.saturating_duration_since(self.since);
        let calm = CALM.checked_sub(stood)?;
        let patience = PATIENCE.checked_sub(now.saturating_duration_since(first))?;
        Some(calm.min(patience)).filter(|left| !left.is_zero())
    }
}

/// Просьба, о которой, может быть, ещё не просили.
pub(super) type Asked = Arc<OnceLock<Action>>;

/// То, что повторяет поток ожидания.
struct Repeats {
    /// Билет, который у заказчика.
    ticket: Ticket,
    now: Ticket,
    /// О чём просили. Просьба вслед за другой узнаёт это по её итогу, а до тех пор здесь пусто.
    action: Asked,
    pursuit: Pursuit,
    calm: Calm,
    /// Каким при первой работе было всё, что она или её повтор могли бы заменить. Пусто — она ещё не кончилась.
    over: Option<Vec<InputVersions>>,
}

impl Repeats {
    fn look(&mut self, scribe: &Scribe) -> Ripeness {
        let (session, link) = (&scribe.session, scribe.link);
        match self.now.state(session, link) {
            JobState::Outdated => {}
            state if state.is_over() => return Ripeness::NotNeeded,
            _ => return Ripeness::NotYet(UNTIL_A_RING),
        }
        if let Err(refusal) = self.remember_target(session, link) {
            // Сверить повтор было бы не с чем, а вслепую он затёр бы сделанное рукой.
            return Ripeness::Never(refusal);
        }
        let view = match session.view_in(link, self.pursuit.variant) {
            Ok(view) => view,
            // Ветки не стало: класть сделанное было бы некуда.
            Err(refusal) => return Ripeness::Never(refusal),
        };
        if let Some(left) = self.calm.left(&view, Instant::now()) {
            return Ripeness::NotYet(left);
        }
        // Освободившееся место звонит само.
        let Some(seat) = scribe.seat() else {
            return Ripeness::NotYet(UNTIL_A_RING);
        };
        let Some(action) = self.again(&view) else {
            return Ripeness::Never(Refusal::new(RefusalCode::Failed));
        };
        let in_hands = scribe.take_up().seated(seat);
        let former = std::mem::replace(&mut self.now, in_hands.ticket.clone());
        self.calm = Calm::unknown();
        self.ticket.goes_on_as(self.now.clone());
        if self.ticket.0.stop.is_raised() {
            // Передумали в этот самый миг и остановили ещё прежнюю.
            self.now.give_up(session, link);
        }
        let terms = Terms {
            over: self.over.clone(),
            former: Some(former),
            ..Terms::default()
        };
        scribe.compose(in_hands, action, terms);
        Ripeness::NotYet(UNTIL_A_RING)
    }

    /// Запоминает, что заменила бы первая работа. У следующих спрашивать незачем: их приняли, только если это прежнее.
    fn remember_target(&mut self, session: &Session, link: Link) -> Result<(), Refusal> {
        if self.over.is_none() {
            // Ждать здесь нечего: работы устарели, а значит, давно составлены.
            let jobs = self.now.placed()?.jobs();
            let replaced = jobs.map(|job| {
                let job = session.job(link, job)?;
                Ok(target_among(&job.versions))
            });
            self.over = Some(replaced.collect::<Result<_, Refusal>>()?);
        }
        Ok(())
    }

    /// Та же просьба, но о монтаже, каким он стал. `None` — назвать её нечем.
    fn again(&self, view: &View) -> Option<Action> {
        let first = self.action.get()?;
        let mut action = Action {
            operation: OperationId::new(format!("again:{}", SystemIdentities.fresh())).ok()?,
            seen: Some(view.event),
            ..first.clone()
        };
        if let Former::NamedIn(field) = self.pursuit.former {
            let input = action.input.as_object_mut()?;
            // Просьба и сама могла продолжать другую: спрос тогда с той.
            let named = input.entry(field);
            named.or_insert_with(|| Value::from(first.operation.as_str()));
        }
        Some(action)
    }
}

impl Ticket {
    /// Дальше билет говорит об этой работе.
    fn goes_on_as(&self, now: Ticket) {
        *self.fate() = Fate::Lasting(Lasting {
            now,
            if_outdated: Verdict::Again,
        });
    }
}

/// Просьба, за которой уже стоит билет `now`, и тот, кто её повторит.
pub(super) fn begin(
    scribe: &Scribe,
    (action, now): (Asked, Ticket),
    pursuit: Pursuit,
) -> Result<(Ticket, Early), Refusal> {
    let view = scribe.session.view_in(scribe.link, pursuit.variant)?;
    let in_hands = scribe.take_up();
    let ticket = in_hands.ticket.clone();
    ticket.goes_on_as(now.clone());
    let mut repeats = Repeats {
        ticket: ticket.clone(),
        now,
        action,
        pursuit,
        calm: Calm::unknown(),
        over: None,
    };
    let when = Box::new(move |scribe: &Scribe| repeats.look(scribe));
    Ok((ticket, Early::new(in_hands, view.project, when)))
}
