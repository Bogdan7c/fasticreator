//! Службы, которые берутся за дело сами: что им заказывают, что бросают и за что второй раз не берутся.
use super::{
    stands::{SECOND_STOCK, STOCK},
    *,
};
use crate::session::works::attention::SoundsSought;
use crate::{
    model::{
        media::MediaKind,
        project::{ClipSpec, GapPolicy, LinkPolicy, Speed, TrackKind},
        time::{TICKS_PER_SECOND, TimeRange},
    },
    test_support::DirectEdits as _,
};

/// За это время опоздавшие новости уже пришли.
const SILENCE: Duration = Duration::from_millis(100);

/// Монтаж из стольких клипов подряд: «clip-0», «clip-1»…
pub(super) fn film_of(clips: u32) -> Project {
    let (mut project, media, _) = spoken_film();
    let track = project.add_track(TrackKind::Audio, "A2");
    for number in 0..clips {
        let second = |number: u32| Time::from_ticks(TICKS_PER_SECOND * i64::from(number));
        let range = TimeRange::new(second(number), second(number + 1)).unwrap();
        let (name, kind) = (format!("clip-{number}"), MediaKind::Audio);
        let clip = ClipSpec::media_stream(&name, media, kind, range, Time::ZERO, Speed::NORMAL);
        project.add_clip(track, clip).unwrap();
    }
    project
}

impl Bench {
    /// Стенд с таким монтажом. Служба за дело ещё не взялась.
    fn stocking(clips: u32) -> Self {
        let bench = Self::new();
        bench.host.open(Opened::new(film_of(clips))).unwrap();
        bench
    }

    /// Заводит ветку от главной.
    pub(super) fn branch(&self, name: &str) -> VariantId {
        let input = json!({ "name": name, "parent": 1 });
        let made = self.acts(self.owner, "variant.make", input).unwrap();
        VariantId(made["id"].as_u64().unwrap())
    }

    pub(super) fn removes(&self, variant: VariantId) {
        let documents = self.host.everywhere().documents;
        let known = documents.iter().find(|own| own.variant == variant);
        let input = json!({ "variant": variant.0, "at": known.unwrap().revision.0 });
        self.acts(self.owner, "variant.remove", input).unwrap();
    }

    /// Дальше человек правит эту ветку.
    pub(super) fn goes_to(&self, variant: VariantId) {
        let input = json!({ "variant": variant.0 });
        self.acts(self.owner, "variant.choose", input).unwrap();
    }

    fn stock(&self) -> &Stock {
        &self.stock
    }

    fn opens_stock(&self) {
        self.stock.is_open.store(true, Ordering::SeqCst);
        self.edits_beside(0);
    }

    /// Правка, до которой заготовкам нет дела.
    pub(super) fn edits_beside(&self, number: u32) {
        let volume = Volume::from_db(-1.0 - f64::from(number % 20));
        let document = self.document();
        let track = document.tracks()[0].id();
        self.person(EditorCommand::SetTrackState {
            track,
            state: TrackState::Volume(volume),
        });
    }

    fn until(&self, what: &str, is_so: impl Fn(&Stock) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so(&self.stock) {
            assert!(
                Instant::now() < deadline,
                "не дождались: {what}; начато {:?}, брошено {:?}",
                self.begun(),
                self.stock.left.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Ждёт, пока службу спросят о нынешней версии.
    fn is_asked_about_now(&self) {
        let now = self.host.revision().0;
        self.until("вопроса", |stock| {
            stock.seen.load(Ordering::SeqCst) == now
        });
    }

    fn begun(&self) -> Vec<String> {
        self.stock.begun.lock().unwrap().clone()
    }
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

/// Никто не просил, а дело сделано, каждое по разу. Не вышло одно — за него берутся один раз, сколько бы потом ни правили; просят попробовать снова — ещё
/// один. Очистили полки — заново делают всё.
#[test]
fn what_ended_is_not_begun_again_after_every_edit() {
    let bench = Bench::stocking(2);
    bench.stock().spoiled.lock().unwrap().push("clip-0");
    let all = ["voice", "clip-0", "clip-1"];
    bench.opens_stock();
    bench.until("трёх дел", |stock| {
        stock.begun.lock().unwrap().len() == 3
    });
    assert_eq!(bench.begun(), named(&all));
    for number in 1..60 {
        bench.edits_beside(number);
        bench.is_asked_about_now();
    }
    assert_eq!(bench.begun(), named(&all), "неудачу повторяют");

    let afresh = &bench.engine.works.tools().afresh;
    afresh.service("sound.listen");
    bench.edits_beside(60);
    bench.is_asked_about_now();
    assert_eq!(bench.begun().len(), 3, "просили другую службу");
    afresh.service(STOCK);
    bench.until("второй попытки", |stock| {
        stock.begun.lock().unwrap().len() == 6
    });
    afresh.all();
    bench.until("третьей", |stock| {
        stock.begun.lock().unwrap().len() == 9
    });
    bench.edits_beside(61);
    bench.is_asked_about_now();
    assert_eq!(bench.begun(), named(&all.repeat(3)));
}

/// Служба сама узнала, что дел стало больше, и зовёт посмотреть. Правки для этого не нужно, а прежних неудач и сделанного никто не забывает.
#[test]
fn a_call_to_look_brings_only_what_is_new() {
    let bench = Bench::stocking(2);
    bench.stock().spoiled.lock().unwrap().push("clip-0");
    let urgent = |names: &[&'static str]| {
        *bench.stock().urgent.lock().unwrap() = names.to_vec();
    };
    urgent(&["clip-0"]);
    bench.opens_stock();
    bench.until("неудачи", |stock| {
        stock.begun.lock().unwrap().len() == 1
    });
    bench.is_asked_about_now();
    urgent(&["clip-0", "clip-1"]);
    let afresh = &bench.engine.works.tools().afresh;
    afresh.ask_again();
    bench.until("нового", |stock| {
        stock.begun.lock().unwrap().len() == 2
    });
    let asked = || bench.stock().asked.load(Ordering::SeqCst);
    for _ in 0..2 {
        let before = asked();
        afresh.ask_again();
        bench.until("вопроса", |_| asked() > before);
    }
    assert_eq!(bench.begun(), named(&["clip-0", "clip-1"]));
}

/// Служба ждёт того, о чём никто не позвонит, и просит спросить её снова через столько. Спрашивают без единой новости и один раз: попросит ещё — спросят ещё.
#[test]
fn a_service_is_asked_again_when_it_wanted() {
    let bench = Bench::stocking(0);
    bench.opens_stock();
    bench.is_asked_about_now();
    bench.quiet(STOCK);
    let asked = || bench.stock().asked.load(Ordering::SeqCst);
    // Запоздавшие новости о самом открытии.
    std::thread::sleep(SILENCE);
    let before = asked();
    *bench.stock().looks_again_in.lock().unwrap() = Some(SILENCE);
    std::thread::sleep(SILENCE * 3);
    assert_eq!(
        asked(),
        before,
        "её ещё не спрашивали, и просить она не могла"
    );
    bench.engine.works.tools().afresh.ask_again();
    bench.until("второго вопроса", |_| asked() == before + 2);
    std::thread::sleep(SILENCE * 3);
    assert_eq!(asked(), before + 2, "просьба на один раз");
}

/// Одно не вышло, и тут важнее стало другое: называют только его. Вернулись к прежнему — неудачу помнят. А сделанное, о котором перестали говорить, забыто: понадобилось
/// снова — значит, готового больше нет.
#[test]
fn a_failure_is_remembered_while_something_else_is_urgent() {
    let bench = Bench::stocking(3);
    bench.stock().spoiled.lock().unwrap().push("clip-0");
    let urgent = |names: &[&'static str]| {
        *bench.stock().urgent.lock().unwrap() = names.to_vec();
    };
    urgent(&["clip-0", "clip-1"]);
    bench.opens_stock();
    let ended = |count: usize| {
        bench.until("дел", |stock| stock.begun.lock().unwrap().len() == count);
        bench.quiet(STOCK);
    };
    ended(2);
    for (round, count) in [(1, 3), (2, 4)] {
        urgent(&["clip-2"]);
        bench.edits_beside(round);
        ended(count);
        urgent(&["clip-0"]);
        // Кончившееся замечают в следующий раз, поэтому спрашивают дважды.
        for number in [round + 5, round + 10] {
            bench.edits_beside(number);
            bench.is_asked_about_now();
        }
    }
    let begun = bench.begun();
    let tries = |name: &str| begun.iter().filter(|own| *own == name).count();
    assert_eq!(tries("clip-0"), 1, "неудачу повторили: {begun:?}");
    assert_eq!(tries("clip-1"), 1);
    assert_eq!(tries("clip-2"), 2, "сделанное с полки могли и убрать");
}

/// Начатое бросают ради дела, которого ждут глаза человека, а потом берутся за него снова. Дело это не вышло — остальных оно не держит.
#[test]
fn what_the_eyes_wait_for_overtakes() {
    let bench = Bench::stocking(2);
    let stock = bench.stock();
    stock.holds.store(true, Ordering::SeqCst);
    stock.spoiled.lock().unwrap().push("clip-1");
    bench.opens_stock();
    let begun = |count: usize| {
        bench.until("дел", |stock| stock.begun.lock().unwrap().len() == count);
        bench.begun()
    };
    assert_eq!(begun(1), named(&["voice"]));
    stock.overtaking.lock().unwrap().push("clip-1");
    bench.edits_beside(1);
    assert_eq!(begun(2), named(&["voice", "clip-1"]));
    assert_eq!(*stock.left.lock().unwrap(), named(&["voice"]));
    // Обогнавшее само себя не бросает.
    for number in 2..6 {
        bench.edits_beside(number);
        bench.is_asked_about_now();
    }
    assert_eq!(bench.begun().len(), 2);
    stock.holds.store(false, Ordering::SeqCst);
    let all = ["voice", "clip-1", "voice", "clip-0"];
    assert_eq!(begun(4), named(&all));
    bench.edits_beside(6);
    bench.is_asked_about_now();
    assert_eq!(bench.begun().len(), 4);
    assert_eq!(stock.left.lock().unwrap().len(), 1);
}

/// Рука у рода одна, а служб две. Разом заказана одна работа на обеих, и берут руку они по очереди: первая не заслоняет вторую, сколько бы ей ни было нужно.
#[test]
fn services_of_one_kind_share_the_hand() {
    let second = Arc::<Stock>::default();
    second.is_second.store(true, Ordering::SeqCst);
    let bench = Bench::serving(Arc::new(Of(Stocking(Arc::clone(&second)))), |_| ());
    bench.host.open(Opened::new(film_of(5))).unwrap();
    for stock in [&*second, bench.stock()] {
        stock.holds.store(true, Ordering::SeqCst);
        stock.is_open.store(true, Ordering::SeqCst);
    }
    let begun = |stock: &Stock| stock.begun.lock().unwrap().len();
    bench.edits_beside(0);
    bench.until("чьего-нибудь дела", |stock| {
        begun(stock) + begun(&second) > 0
    });
    for number in 1..10 {
        bench.edits_beside(number);
        bench.is_asked_about_now();
    }
    assert_eq!(begun(bench.stock()) + begun(&second), 1, "рука одна");
    for kind in [STOCK, SECOND_STOCK] {
        let extra = bench.host.start_next_job(&[kind]);
        assert!(extra.is_none(), "в очереди стоит лишнее: {kind}");
    }
    let (first, next) = if begun(&second) == 1 {
        (&*second, bench.stock())
    } else {
        (bench.stock(), &*second)
    };
    first.holds.store(false, Ordering::SeqCst);
    bench.until("дела соседки", |_| begun(next) == 1);
    assert_eq!(begun(first), 1, "первая взяла руку дважды подряд");
}

/// Клипов сто, а работа одна: остальных нет даже в очереди. Кончилась — следующую выбирают заново, и человек к тому мигу мог смотреть уже на другое.
#[test]
fn a_hundred_things_are_not_a_hundred_orders() {
    let bench = Bench::stocking(100);
    bench.stock().holds.store(true, Ordering::SeqCst);
    bench.opens_stock();
    bench.until("первого", |stock| {
        !stock.begun.lock().unwrap().is_empty()
    });
    for number in 1..10 {
        bench.edits_beside(number);
        bench.is_asked_about_now();
    }
    assert!(
        bench.host.start_next_job(&[STOCK]).is_none(),
        "в очереди стоит лишнее"
    );
    assert_eq!(bench.begun(), named(&["voice"]));
    // Начатое, до которого больше нет дела, бросают, а за нужное берутся.
    bench.stock().urgent.lock().unwrap().push("clip-42");
    bench.edits_beside(10);
    bench.until("другого", |stock| {
        stock.begun.lock().unwrap().len() == 2
    });
    assert_eq!(bench.begun(), named(&["voice", "clip-42"]));
    assert_eq!(*bench.stock().left.lock().unwrap(), named(&["voice"]));
    // Брошенное сделанным не считают: дойдёт очередь — возьмутся снова.
    bench.stock().urgent.lock().unwrap().clear();
    bench.stock().holds.store(false, Ordering::SeqCst);
    bench.until("всех", |stock| stock.begun.lock().unwrap().len() == 102);
    let mut names = bench.begun().split_off(2);
    assert_eq!(names[0], "voice");
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 100, "что-то сделали дважды");
}

/// Открыли другой проект: прежнее бросили, и то же имя в новом — другое дело. Клип убрали — убрали и работу о нём.
#[test]
fn another_project_begins_from_nothing() {
    let bench = Bench::stocking(1);
    bench.opens_stock();
    bench.until("двух дел", |stock| {
        stock.begun.lock().unwrap().len() == 2
    });
    bench.host.open(Opened::new(film_of(1))).unwrap();
    bench.until("ещё двух", |stock| {
        stock.begun.lock().unwrap().len() == 4
    });

    bench.stock().holds.store(true, Ordering::SeqCst);
    bench.host.open(Opened::new(film_of(0))).unwrap();
    bench.until("пятого", |stock| {
        stock.begun.lock().unwrap().len() == 5
    });
    let document = bench.document();
    let clip = document.tracks()[0].clips()[0].id();
    bench.person(EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Close,
        links: LinkPolicy::IgnoreLinks,
    });
    bench.until("ухода", |stock| stock.left.lock().unwrap().len() == 1);
    bench.edits_beside(1);
    bench.is_asked_about_now();
    assert_eq!(bench.begun().len(), 5);
}

/// Ветку, для которой взялись, убрали. Само дело тут ни при чём: пока оно нужно хоть кому-то, за него берутся снова, каждый раз для живой ветки. Не нужно никому — не берутся.
#[test]
fn a_branch_that_is_gone_does_not_take_its_work_along() {
    let bench = Bench::stocking(0);
    let stock = bench.stock();
    let mut others = ["One", "Two", "Three"]
        .map(|name| bench.branch(name))
        .to_vec();
    stock.holds.store(true, Ordering::SeqCst);
    stock.is_for_newest.store(true, Ordering::SeqCst);
    bench.opens_stock();
    let begun = |count: usize| {
        bench.until("дела", |stock| {
            stock.begun.lock().unwrap().len() == count
        });
        bench.until("ухода от прежнего", |stock| {
            stock.left.lock().unwrap().len() == count - 1
        });
    };
    // Для которой взялись, знает только сама служба: круг мог начаться раньше, чем завели последнюю.
    let customer = || *stock.customers.lock().unwrap().last().unwrap();
    begun(1);
    for number in 2..4 {
        let gone = customer();
        bench.removes(gone);
        others.retain(|own| *own != gone);
        begun(number);
        assert!(others.contains(&customer()), "взялись не для живой ветки");
    }
    // Последняя уходит, когда дело не нужно уже никому.
    stock.urgent.lock().unwrap().push("nothing");
    bench.removes(customer());
    bench.until("ухода", |stock| stock.left.lock().unwrap().len() == 3);
    for number in 1..5 {
        bench.edits_beside(number);
        bench.is_asked_about_now();
    }
    assert_eq!(bench.begun(), named(&["voice"; 3]));
    stock.urgent.lock().unwrap().clear();
    stock.holds.store(false, Ordering::SeqCst);
    bench.edits_beside(5);
    bench.until("конца", |stock| stock.begun.lock().unwrap().len() == 4);
    bench.quiet(STOCK);
    for number in 6..10 {
        bench.edits_beside(number);
        bench.is_asked_about_now();
    }
    assert_eq!(bench.begun(), named(&["voice"; 4]), "сделанное повторяют");
}

/// Служба падает, решая, чего ей не хватает. Остальных это не касается, а её не спрашивают до следующего проекта или пока не попросят попробовать снова: упала бы после каждой
/// правки.
#[test]
fn a_service_that_cannot_decide_is_left_alone() {
    let bench = Bench::stocking(1);
    // Круг мог начаться ещё при прежнем проекте. Упади служба там, в новом её спросили бы снова, и по праву. Второй круг после правки видит уже этот монтаж.
    for number in 20..22 {
        let before = bench.stock().rounds.load(Ordering::SeqCst);
        bench.edits_beside(number);
        bench.until("круга", |stock| {
            stock.rounds.load(Ordering::SeqCst) > before
        });
    }
    bench.stock().is_cursed.store(true, Ordering::SeqCst);
    bench.opens_stock();
    bench.until("вопроса", |stock| {
        stock.asked.load(Ordering::SeqCst) == 1
    });
    for number in 1..20 {
        bench.edits_beside(number);
    }
    let usual = bench.relink(fake::voice().to_str().unwrap());
    let usual = bench.orders(bench.owner, relink::RELINK, usual);
    assert!(matches!(bench.ended(usual), JobState::Done { .. }));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(bench.stock().asked.load(Ordering::SeqCst), 1);
    // Просят попробовать снова — пробует, хотя бы и зря.
    let afresh = &bench.engine.works.tools().afresh;
    afresh.service(STOCK);
    bench.until("второго вопроса", |stock| {
        stock.asked.load(Ordering::SeqCst) == 2
    });
    bench.stock().is_cursed.store(false, Ordering::SeqCst);
    afresh.service(STOCK);
    bench.until("двух дел", |stock| {
        stock.begun.lock().unwrap().len() == 2
    });
    bench.host.open(Opened::new(film_of(1))).unwrap();
    bench.until("ещё двух", |stock| {
        stock.begun.lock().unwrap().len() == 4
    });
}

/// Рук не было, и заказ не взяли. Вернулись — о деле вспоминают без новой правки, и неудачей оно не считается.
#[test]
fn a_thing_nobody_could_do_is_not_forgotten() {
    let bench = Bench::stocking(0);
    bench.host.turn_away_jobs(&[STOCK], &row::without_hands());
    bench.opens_stock();
    bench.is_asked_about_now();
    bench.edits_beside(1);
    bench.is_asked_about_now();
    assert!(bench.begun().is_empty());
    bench.host.take_jobs_again(&[STOCK]);
    bench.until("дела", |stock| stock.begun.lock().unwrap().len() == 1);
}

/// Тянут ползунок, и правки идут одна за другой. Спрашивают не о каждой: накопившееся за круг — один вопрос.
#[test]
fn a_stream_of_edits_is_one_question() {
    let bench = Bench::stocking(500);
    bench.stock().holds.store(true, Ordering::SeqCst);
    bench.opens_stock();
    bench.is_asked_about_now();
    let before = bench.stock().asked.load(Ordering::SeqCst);
    for number in 1..=400 {
        bench.edits_beside(number);
    }
    bench.is_asked_about_now();
    let asked = bench.stock().asked.load(Ordering::SeqCst) - before;
    assert!(asked < 200, "{asked} вопросов на 400 правок");
}

/// Круг идёт после каждой правки, и на трёх тысячах клипов человек не должен его замечать. Предел здесь сторожит от случайного квадрата, а настоящие числа
/// печатаются: `cargo test a_round_over_three_thousand_clips -- --nocapture`.
#[test]
fn a_round_over_three_thousand_clips_is_cheap() {
    let clips = 3_000;
    let bench = Bench::stocking(clips);
    let stock = Arc::<Stock>::default();
    stock.is_open.store(true, Ordering::SeqCst);
    let staff = ClientSettings::default().staff();
    let service = Arc::new(Of(Stocking(Arc::clone(&stock))));
    let mut follower = standing::Follower::of(service);
    // Делать нечего — самый дорогой круг: пройти надо по всем.
    let names = (0..clips).map(|number| format!("clip-{number}"));
    follower.has_done(names.chain(["voice".to_owned()]));
    let memory = bench.engine.works.tools().memory();
    let settings = fake::settings().now();
    let mut rounds: Vec<Duration> = Vec::new();
    for number in 0..40 {
        bench.edits_beside(number);
        let began = Instant::now();
        let open = bench.host.everywhere();
        let now = standing::Situation {
            open: &open,
            settings: &settings,
            memory: &memory,
        };
        let orders = standing::Orders {
            host: &bench.host,
            silence: &staff.silence,
            hands: 1,
        };
        follower.catch_up(&now);
        follower.ask(&now, &orders);
        rounds.push(began.elapsed());
    }
    rounds.sort();
    let usual = rounds[rounds.len() / 2];
    eprintln!(
        "круг по {clips} клипам: {usual:?}, самый долгий {:?}",
        rounds[rounds.len() - 1]
    );
    assert!(stock.begun.lock().unwrap().is_empty());
    assert!(usual < Duration::from_millis(100), "{usual:?}");
}

/// Закрываясь, программа не заводит нового и службу, занятую впрок, не ждёт.
#[test]
fn nothing_is_begun_at_the_end() {
    let mut bench = Bench::stocking(3);
    bench.stock().holds.store(true, Ordering::SeqCst);
    bench.opens_stock();
    bench.until("первого", |stock| {
        !stock.begun.lock().unwrap().is_empty()
    });
    let began = Instant::now();
    bench.engine.close();
    assert!(began.elapsed() < Duration::from_secs(2));
    assert_eq!(bench.begun().len(), 1);
}

/// Список нужных звуков окно отдаёт в каждом кадре, а службы будит, только когда на экране стало другое. Без окна он пуст.
#[test]
fn sounds_ring_only_when_the_screen_has_changed() {
    let bench = Bench::new();
    let attention = bench.engine.attention();
    assert_eq!(*attention.sounds_sought(), SoundsSought::default());
    // Работ с таким именем не бывает, и сама программа в это ухо не позвонит.
    let mut ear = bench.host.ear_for_executors(&["nobody"]);
    let _woken = attention.wakes(ear.waker());
    let mut rings = |sought: &Arc<SoundsSought>| {
        attention.seeks_sounds(sought);
        ear.has_news()
    };
    let on_screen = Arc::new(SoundsSought {
        waves: vec![bench.document().media_sources()[0].content_key()],
        ..Default::default()
    });
    assert!(!rings(&Arc::default()), "пустой список — не новость");
    assert!(rings(&on_screen));
    assert!(!rings(&on_screen));
    assert!(!rings(&Arc::new((*on_screen).clone())), "собрали то же");
    assert_eq!(attention.sounds_sought(), on_screen);
    assert!(rings(&Arc::default()));
}
