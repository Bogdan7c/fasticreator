//! Собранные графы звука: одна мастерская на программу.
//!
//! Граф — это узлы один за другим: инструмент и обработки. Какие стоят ручки и какие звучат ноты, к сборке не относится,
//! поэтому одна сборка служит всем клипам с такой же цепочкой.
//!
//! Шейдеры собираются долго, а окну ждать нельзя. Пока сборка для видеокарты идёт в своём потоке, звук считает процессорный
//! эталон: он готов сразу и звучит так же. Помощник с файлом ждёт. Пока ни одному клипу граф не нужен, нет ни мастерской, ни
//! потока.
use media_engine::{
    Gpu,
    audio::{GraphFailure, GraphSettings, LatePolicy, PreparedGraph, SoundWorkshop},
    playback::Wake,
};
use property::Id;
use serde::{Deserialize, Serialize};
use sound::{Graph, Link, NodeKey, Origin, Passage};
use std::{
    collections::HashMap,
    fmt::{Debug, Formatter},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{Sender, channel},
    },
    time::Duration,
};

/// Что из настроек графа звука выбирает человек; остальное решает движок. Хранит выбор файл настроек, а помощникам он
/// приезжает вместе с заданием.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct SoundChoices {
    /// Отсчётов в одном блоке, пока слушают.
    pub(crate) live_block: u32,
    pub(crate) live_blocks_ahead: u32,
    /// Сколько ждать опоздавший блок.
    pub(crate) patience: Duration,
    /// Сколько ждать первый звук после пуска.
    pub(crate) start_patience: Duration,
    /// Сколько прошлого звука вспоминать при пуске с середины.
    pub(crate) longest_catch_up: Duration,
    /// Отсчётов в одном блоке, когда пишут файл.
    pub(crate) file_block: u32,
    /// Тише этого звука уже не слышно: по нему отмеряют хвосты.
    pub(crate) quiet_db: f32,
    /// Слышен ли звук без обработки там, где обработанного не дождались.
    pub(crate) late_is_heard: bool,
    /// Сколько самое большее звучит хвост за концом клипа: эхо без затухания не кончилось бы никогда.
    pub(crate) longest_tail: Duration,
}

impl Default for SoundChoices {
    fn default() -> Self {
        let graph = GraphSettings::default();
        Self {
            live_block: graph.live.block_frames,
            live_blocks_ahead: graph.live.blocks_ahead,
            patience: graph.live.patience,
            start_patience: graph.live.start_patience,
            longest_catch_up: graph.longest_catch_up,
            file_block: graph.file.block_frames,
            quiet_db: graph.quiet_db,
            late_is_heard: graph.late == LatePolicy::Unprocessed,
            // Длиннее самого большого зала каталога.
            longest_tail: Duration::from_secs(30),
        }
    }
}

impl SoundChoices {
    /// Настройки движка. Нелепые числа он прижимает к своим пределам.
    pub(crate) fn graph(&self) -> GraphSettings {
        let mut graph = GraphSettings::default();
        graph.live.block_frames = self.live_block;
        graph.live.blocks_ahead = self.live_blocks_ahead;
        graph.live.patience = self.patience;
        graph.live.start_patience = self.start_patience;
        graph.longest_catch_up = self.longest_catch_up;
        graph.file.block_frames = self.file_block;
        graph.quiet_db = self.quiet_db;
        graph.late = if self.late_is_heard {
            LatePolicy::Unprocessed
        } else {
            LatePolicy::Silence
        };
        graph.within_reason()
    }
}

/// Узлы графа по порядку, от источника звука к выходу.
type Chain = Vec<Id>;

/// Полка готовых графов. Копия дешёвая и указывает на ту же полку.
#[derive(Clone)]
pub(crate) struct SoundGraphs(Arc<Shelf>);

struct Shelf {
    choices: SoundChoices,
    /// `None` — видеокарты нет: звук считает процессор.
    card: Option<Card>,
    ready: Mutex<HashMap<Chain, Built>>,
    /// Растёт, когда для знакомой цепочки доспела сборка видеокарты.
    edition: Arc<AtomicU64>,
}

struct Card {
    gpu: Gpu,
    workshop: Arc<OnceLock<SoundWorkshop>>,
    haste: Haste,
}

/// Что делать, пока шейдеры не собраны.
enum Haste {
    /// Собрать тут же.
    Waits,
    /// Собрать в стороне, а до тех пор играть эталоном.
    Hurries {
        wake: Wake,
        /// Заказы потоку, который собирает. Пусто, пока никому ничего не нужно.
        orders: Mutex<Option<Sender<Chain>>>,
    },
}

/// Что известно об одной цепочке.
struct Built {
    best: Result<PreparedGraph, GraphFailure>,
}

impl SoundGraphs {
    /// Полка без видеокарты.
    pub(crate) fn on_processor(choices: SoundChoices) -> Self {
        Self::new(choices, None)
    }

    /// Полка окна. `wake` зовут, когда доспела новая сборка: монтаж пора показать проигрывателю заново.
    pub(crate) fn of_window(gpu: Gpu, wake: Wake, choices: SoundChoices) -> Self {
        let orders = Mutex::new(None);
        Self::new(
            choices,
            Some(Card::new(gpu, Haste::Hurries { wake, orders })),
        )
    }

    /// Полка помощника, который пишет файл: здесь ждут, зато звук один от начала до конца.
    pub(crate) fn of_helper(gpu: Gpu, choices: SoundChoices) -> Self {
        Self::new(choices, Some(Card::new(gpu, Haste::Waits)))
    }

    fn new(choices: SoundChoices, card: Option<Card>) -> Self {
        Self(Arc::new(Shelf {
            choices,
            card,
            ready: Mutex::default(),
            edition: Arc::default(),
        }))
    }

    pub(crate) fn choices(&self) -> &SoundChoices {
        &self.0.choices
    }

    /// Число, по которому видно, что собранный раньше монтаж пора собрать снова.
    pub(crate) fn edition(&self) -> u64 {
        self.0.edition.load(Ordering::Acquire)
    }

    /// Заводил ли звук вычисления на видеокарте.
    #[cfg(test)]
    pub(crate) fn has_workshop(&self) -> bool {
        let card = self.0.card.as_ref();
        card.is_some_and(|card| card.workshop.get().is_some())
    }

    /// Граф из этих узлов, готовый звучать прямо сейчас.
    pub(super) fn prepared(&self, chain: &[Id]) -> Result<PreparedGraph, GraphFailure> {
        let mut ready = self.ready();
        if let Some(known) = ready.get(chain) {
            return known.best.clone();
        }
        let choices = &self.0.choices;
        let on_processor =
            || SoundWorkshop::on_processor(choices.graph()).prepare(&graph_of(chain));
        let best = match &self.0.card {
            None => on_processor(),
            Some(card) => match &card.haste {
                Haste::Waits => card.prepare(choices, chain).or_else(|failure| {
                    // Эталон есть у каждого своего узла и звучит так же: файл из-за шейдера не пропадает.
                    eprintln!("Граф звука собран для процессора: {failure}");
                    on_processor()
                }),
                Haste::Hurries { .. } => on_processor(),
            },
        };
        let built = Built { best: best.clone() };
        ready.insert(chain.to_vec(), built);
        drop(ready);
        if best.is_ok() {
            self.order(chain);
        }
        best
    }

    /// Просит собрать цепочку для видеокарты. Нужно это только окну: остальные своего уже дождались.
    fn order(&self, chain: &[Id]) {
        let Some(Card {
            haste: Haste::Hurries { orders, .. },
            ..
        }) = &self.0.card
        else {
            return;
        };
        let mut orders = orders.lock().unwrap_or_else(PoisonError::into_inner);
        let sender = orders.get_or_insert_with(|| self.start_making());
        // Поток не запустился или упал: звук так и останется за эталоном, об этом уже сказано.
        let _ = sender.send(chain.to_vec());
    }

    /// Запускает поток сборки. Он живёт, пока жива полка: вместе с ней пропадает и отправитель заказов.
    fn start_making(&self) -> Sender<Chain> {
        let (sender, orders) = channel::<Chain>();
        let shelf = Arc::downgrade(&self.0);
        let started = std::thread::Builder::new()
            .name("sound-graphs".into())
            .spawn(move || {
                for chain in orders {
                    let Some(shelf) = shelf.upgrade() else {
                        return;
                    };
                    Self(shelf).make(chain);
                }
            });
        if let Err(error) = started {
            eprintln!("Графы звука считает процессор: поток сборки не запустился: {error}");
        }
        sender
    }

    /// Собирает цепочку для видеокарты и кладёт на полку вместо эталона.
    fn make(&self, chain: Chain) {
        let Some(card) = &self.0.card else {
            return;
        };
        match card.prepare(&self.0.choices, &chain) {
            Ok(graph) => {
                self.ready().insert(chain, Built { best: Ok(graph) });
                self.0.edition.fetch_add(1, Ordering::Release);
                if let Haste::Hurries { wake, .. } = &card.haste {
                    wake();
                }
            }
            Err(failure) => eprintln!("Граф звука остаётся за процессором: {failure}"),
        }
    }

    fn ready(&self) -> MutexGuard<'_, HashMap<Chain, Built>> {
        // Записи кладут целиком: паника соседа их не портит.
        self.0.ready.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Card {
    fn new(gpu: Gpu, haste: Haste) -> Self {
        Self {
            gpu,
            workshop: Arc::default(),
            haste,
        }
    }

    fn prepare(&self, choices: &SoundChoices, chain: &[Id]) -> Result<PreparedGraph, GraphFailure> {
        let make = || SoundWorkshop::on_card(self.gpu.clone(), choices.graph());
        self.workshop.get_or_init(make).prepare(&graph_of(chain))
    }
}

/// Описан один выбор человека: на чём графы считаются, у окна и помощника своё, а звучат они одинаково.
impl Debug for SoundGraphs {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("SoundGraphs")
            .field(&self.0.choices)
            .finish()
    }
}

/// Ключ узла, который стоит в цепочке на этом месте.
pub(super) const fn key_at(place: usize) -> NodeKey {
    NodeKey(place as u32 + 1)
}

/// Узлы один за другим. Первый слышит вход графа, если ему есть чем слушать.
fn graph_of(chain: &[Id]) -> Graph {
    let nodes = chain.iter().enumerate();
    let nodes: Vec<_> = nodes
        .filter_map(|(place, id)| Some((key_at(place), sound::built_in_node(*id)?.clone())))
        .collect();
    let links = nodes.iter().enumerate().filter_map(|(place, (key, node))| {
        let port = node.inputs().first()?;
        let from = place
            .checked_sub(1)
            .map_or(Origin::Entry, |before| Origin::Node(nodes[before].0));
        Some(Link {
            from,
            to: *key,
            port: port.id,
            passage: Passage::Instant,
        })
    });
    Graph {
        links: links.collect(),
        exit: nodes.last().map_or(key_at(0), |(key, _)| *key),
        nodes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_engine::test_support::gpu;
    use std::sync::mpsc;

    fn chain(names: &[&str]) -> Chain {
        names.iter().map(|name| Id::new(name).unwrap()).collect()
    }

    /// Окно не ждёт: граф звучит сразу, а собранный для видеокарты приходит следом и об этом известно.
    #[test]
    fn a_window_plays_at_once_and_gets_the_card_later() {
        let (told, news) = mpsc::channel();
        let told = Mutex::new(told);
        let wake: Wake = Arc::new(move || {
            told.lock().unwrap().send(()).unwrap();
        });
        let graphs = SoundGraphs::of_window(gpu().clone(), wake, SoundChoices::default());
        assert!(!graphs.has_workshop(), "пока графы никому не нужны");
        let first = graphs.prepared(&chain(&["bell", "reverb"])).unwrap();
        assert_eq!(graphs.edition(), 0);
        news.recv_timeout(Duration::from_secs(60)).unwrap();
        assert_eq!(graphs.edition(), 1);
        assert!(graphs.has_workshop());
        let second = graphs.prepared(&chain(&["bell", "reverb"])).unwrap();
        assert_ne!(format!("{first:?}"), "");
        assert_eq!(first.graph().nodes, second.graph().nodes);
    }

    #[test]
    fn a_helper_waits_and_a_machine_without_a_card_manages() {
        let graphs = SoundGraphs::of_helper(gpu().clone(), SoundChoices::default());
        graphs.prepared(&chain(&["drum"])).unwrap();
        assert!(graphs.has_workshop());
        let plain = SoundGraphs::on_processor(SoundChoices::default());
        plain.prepared(&chain(&["wind", "echo", "filter"])).unwrap();
        assert!(!plain.has_workshop());
    }
}
