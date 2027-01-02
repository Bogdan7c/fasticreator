//! Исполнитель упал посреди работы. О самой работе ядро скажет правду всегда, а служба помнит о деле и сама, и кончить его в своей памяти упавший уже не мог. Чтение, которое после этого отвечает «идёт»,
//! не кончится никогда: ждать по нему станут вечно.
//!
//! Слов «идёт» у каждого чтения свои, поэтому сверяют не слова, а строки ответа. Чего чтение не говорило ни до работы, ни после удачного её конца, то сказано о самом её ходе, и после падения говорить
//! этого больше нельзя.
use super::{
    world::{Company, World},
    *,
};

/// Что отвечают чтения служб: имя чтения и одна строка его ответа.
pub(super) type Said = Vec<(String, Value)>;

/// Столько не берётся ни за что служба, у которой дел больше нет.
const SETTLES_WITHIN: Duration = Duration::from_millis(100);

impl World<'_> {
    /// Что отвечают сейчас чтения всех служб. Миров у проверки несколько, и версии документа у каждого свои: нынешнюю называют словом.
    pub fn readings(&self) -> Said {
        let all = services::all();
        let names = all.iter().flat_map(|served| served.own.readings());
        let said = names.flat_map(|reading| {
            let name = reading.id;
            let told = self.bench.reads(self.bench.owner, &name, json!({}));
            let lines = match told {
                Ok(Value::Array(lines)) => lines,
                Ok(line) => vec![line],
                // Отказ не скажет «идёт»: отвечать здесь не о чем.
                Err(_) => Vec::new(),
            };
            lines.into_iter().map(move |line| (name.clone(), line))
        });
        let mut said: Said = said.collect();
        let now = json!(self.revision());
        said.iter_mut()
            .for_each(|(_, line)| names_the_revision(line, &now));
        said
    }

    /// Что чтения говорят, когда такая же работа дошла до конца без помех.
    pub fn says_when_done(self) -> Said {
        let (_, awaited) = self.asks();
        self.end(&awaited);
        self.comes_to_rest();
        self.readings()
    }

    /// Чтения забыли о работе, которой больше нет. О её конце служба узнаёт на своём потоке, поэтому ждут, но не дольше срока. `only_then` — что говорилось, только пока она ждала и шла.
    pub fn says_no_longer(&self, only_then: &Said) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let now = self.readings();
            let stale: Vec<_> = only_then.iter().filter(|said| now.contains(said)).collect();
            if stale.is_empty() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "работы нет, а чтения о ней говорят по-прежнему: {stale:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Служба взялась за дело сама. Ответ — номер работы; `None` — сама она за дело не берётся никогда. Берётся, а здесь ей не за что — проверка красная: об этом говорит стенд службы.
    ///
    /// Причину приводят, когда служба уже осмотрелась: иная берётся за дело, только если при ней что-то переменилось.
    fn begins_itself(&self) -> Option<JobId> {
        self.halt.lets_it_begin();
        if !self.waits_for(|| self.halt.begins_itself())? {
            return None;
        }
        let film = self.document_of(VariantId::MAIN);
        let brings = self.midst.brings.iter();
        brings.for_each(|brings| brings(&self.tools, &film));
        let begun = self.waits_for(|| self.halt.made().first().copied());
        assert!(
            begun.is_some(),
            "сама берётся за дело, а в стенде ей браться не за что: назовите причину в `brought_by`"
        );
        begun
    }

    /// Ждёт ответа от потока служб. `None` — вышел срок.
    fn waits_for<T>(&self, answer: impl Fn() -> Option<T>) -> Option<T> {
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline {
            if let Some(answer) = answer() {
                return Some(answer);
            }
            self.bench.engine.attention().stir();
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// Дело, за которое служба взялась сама, доходит до конца без помех: сколько раз она к нему обращается и что после него говорят чтения.
    fn works_by_itself(self) -> Option<(usize, Said)> {
        // Иная берётся за дело, только если о нём кто-нибудь спрашивает.
        self.readings();
        let job = self.begins_itself()?;
        self.comes_to_end(|| self.bench.job(job).state);
        let steps = self.halt.steps();
        self.has_nothing_more_to_do();
        Some((steps, self.readings()))
    }

    /// За одним делом служба берётся и за следующее. Ждёт, пока не кончатся все.
    fn has_nothing_more_to_do(&self) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let made = self.halt.made().len();
            std::thread::sleep(SETTLES_WITHIN);
            let id = self.own.capability.id.as_str();
            let is_idle = self.bench.host.unfinished_jobs(&[id]).is_empty();
            if is_idle && self.halt.made().len() == made {
                return;
            }
            assert!(Instant::now() < deadline, "дел у службы не убывает");
        }
    }

    /// Исполнитель падает над делом, за которое служба взялась сама. Ответ — дошла ли работа до названного места.
    fn falls_by_itself(self, done: &Said) -> bool {
        // Причину взяться за дело приводят уже после этого взгляда: «ещё не готово», которого здесь нет, сказано о нём.
        let silent = self.readings();
        let job = self.begins_itself().expect("такая же только что бралась");
        let deadline = Instant::now() + PATIENCE;
        while !self.halt.is_reached() {
            if self.bench.job(job).state.is_over() {
                return false;
            }
            assert!(Instant::now() < deadline, "до ворот работа не дошла");
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut told = self.readings();
        self.halt.breaks();
        self.halt.open();
        let state = self.comes_to_end(|| self.bench.job(job).state);
        // Сделанное до падения могло сделать её и ненужной: тогда её сняли раньше, чем она упала.
        let is_done = matches!(state, JobState::Done { .. });
        assert!(!is_done, "исполнитель упал, а она {state:?}");
        told.retain(|said| !silent.contains(said) && !done.contains(said));
        self.says_no_longer(&told);
        true
    }
}

/// Ставит слово вместо номера нынешней версии документа, где бы он ни стоял.
fn names_the_revision(line: &mut Value, now: &Value) {
    match line {
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| names_the_revision(item, now)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|item| names_the_revision(item, now)),
        own if own == now => *own = json!("нынешняя"),
        _ => {}
    }
}

/// Исполнитель заказанной работы упал.
#[test]
fn a_fallen_worker_is_told_and_forgotten() {
    survives(Change::Fallen);
}

/// То же о деле, за которое служба взялась сама: заказчика у него нет, и ждут его только по чтениям.
#[test]
fn a_worker_fallen_over_its_own_work_is_forgotten_too() {
    let mut wrong = Vec::new();
    let (mut never, mut tried) = (Vec::new(), 0);
    for served in services::all() {
        let own = Subject::of(&*served.own);
        let id = own.capability.id.as_str();
        let world = |moment| World::of(&own, moment, Asker::Program, Company::Everyone);
        let undisturbed = || world(Moment::Nowhere).works_by_itself();
        let (steps, done) = match catch_unwind(AssertUnwindSafe(undisturbed)) {
            Ok(Some(own)) => own,
            Ok(None) => {
                never.push(id.to_owned());
                continue;
            }
            Err(why) => {
                wrong.push(format!("{id}: {}", words(&*why)));
                continue;
            }
        };
        let mut moments = vec![Moment::Begun, Moment::Ready];
        moments.extend(spread(steps).map(Moment::Step));
        println!("{id}: берётся сама, мест {}", moments.len());
        let (world, done) = (&world, &done);
        std::thread::scope(|scope| {
            let running = moments.into_iter().map(|moment| {
                let run = scope.spawn(move || world(moment).falls_by_itself(done));
                (moment, run)
            });
            let running: Vec<_> = running.collect();
            for (moment, run) in running {
                match run.join() {
                    Ok(is_tried) => tried += usize::from(is_tried),
                    Err(why) => wrong.push(format!("{id}, {moment:?}: {}", words(&*why))),
                }
            }
        });
    }
    println!("сами за дело не берутся никогда: {never:?}");
    println!("случаев {tried}");
    assert!(tried > 0, "проверять не на ком");
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}
