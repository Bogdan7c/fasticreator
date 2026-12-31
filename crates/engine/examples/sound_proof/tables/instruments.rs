//! Инструменты и обработки по одному и набросок ролика целиком.
use super::{Bench, Engine, blocks, id, montage, runs, sketch};
use media_engine::audio::{Store, TrackGraph};
use sound::{
    Graph, Link, NodeKey, NodeKind, Note, NoteId, Origin, Passage, Pitch, ProjectTime, Score,
    Strike, TICKS_PER_SECOND,
};

/// Голосов у инструмента: восемь держат оба аккорда рояля сразу.
const VOICES: u8 = 8;
/// Самое густое место наброска: играет всё, что в нём есть.
const THICKEST_SECOND: u32 = 24;

/// Узел в обычной работе. Инструмент держит восемь нот, обработка слышит чистый тон.
fn at_work(name: &str) -> (Graph, Score) {
    let own = sound::built_in_node(id(name)).unwrap().clone();
    let key = NodeKey(2);
    let mut nodes = vec![(key, own.clone())];
    let mut links = Vec::new();
    if own.kind() != NodeKind::Generator {
        let tone = sound::built_in_node(id("sine")).unwrap();
        nodes.push((NodeKey(1), tone.clone()));
        links.extend(own.inputs().iter().map(|port| Link {
            from: Origin::Node(NodeKey(1)),
            to: key,
            port: port.id,
            passage: Passage::Instant,
        }));
    }
    let moment = |seconds: i64| ProjectTime::from_ticks(seconds * TICKS_PER_SECOND);
    let mut score = Score::default();
    if own.notes().is_some() {
        // Каждую секунду аккорд берут заново: стихающие ноты стоят столько же, сколько звучащие.
        let notes = (0..60).flat_map(|second| (0..VOICES).map(move |voice| (second, voice)));
        let notes = notes.map(|(second, voice)| {
            let number = NoteId {
                note: u64::from(voice),
                place: second as u64,
            };
            let pitch = Pitch(40.0 + f32::from(voice) * 4.0);
            Note::new(number, moment(second), moment(second + 1), pitch)
        });
        score = score.plus_notes(key, notes.collect());
    }
    if own.hits().is_some() {
        let strikes = (0..60).map(|second| Strike {
            id: second as u64,
            at: moment(second),
            strength: 1.0,
        });
        score = score.with_strikes(key, strikes.collect());
    }
    let graph = Graph {
        nodes,
        links,
        exit: key,
    };
    (graph, score)
}

const NODES: [&str; 13] = [
    "pad", "bass", "bell", "drum", "impact", "wind", "filter", "reverb", "echo", "chorus",
    "saturate", "stereo", "duck",
];

impl Bench<'_> {
    /// Каждый узел отдельно: у инструментов восемь голосов.
    pub fn print_nodes(&self) {
        println!(
            "\n| Считает | Узел | Видеокарта занята | p50, мс | p95 | p99 | Худшее | Из них ждал карту | Дольше куска | Опоздало блоков | \
             Подхватил процессор | Не посчитал никто | Шейдеры на отправку, мс | Звук через, мс | Точный через, с | Неточных блоков |"
        );
        println!("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        for (engine, load) in runs() {
            for name in NODES {
                let (graph, score) = at_work(name);
                let prepared = self.workshop(engine).prepare(&graph).unwrap();
                let shows = [TrackGraph::new(prepared, score).unwrap()];
                self.print_row(engine, load, name, (&shows, 0));
            }
        }
    }

    /// Набросок ролика, одна дорожка и четыре таких же рядом.
    pub fn print_song(&self) {
        self.print_memory_of_the_sketch();
        println!(
            "\n| Считает | Дорожек с наброском | Видеокарта занята | p50, мс | p95 | p99 | Худшее | Из них ждал карту | Дольше куска | \
             Опоздало блоков | Подхватил процессор | Не посчитал никто | Шейдеры на отправку, мс | Звук через, мс | Точный через, с | Неточных блоков |"
        );
        println!("|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        for (engine, load) in runs() {
            for count in [1usize, 4] {
                let workshop = self.workshop(engine);
                let shows: Vec<TrackGraph> = (0..count)
                    .map(|_| {
                        let sketch = sketch::sketch();
                        let prepared = workshop.prepare(&sketch.graph).unwrap();
                        TrackGraph::new(prepared, sketch.score).unwrap()
                    })
                    .collect();
                self.print_row(engine, load, &count.to_string(), (&shows, THICKEST_SECOND));
            }
        }
    }

    /// Состояние — это кольца и память узлов. У каждого хода оно своё, столько же занял бы и снимок.
    fn print_memory_of_the_sketch(&self) {
        let sketch = sketch::sketch();
        let workshop = self.workshop(Engine::Card);
        let prepared = workshop.prepare(&sketch.graph).unwrap();
        let show = TrackGraph::new(prepared, sketch.score).unwrap();
        let route = show.route(montage(&[]).audio).unwrap();
        let places = route
            .iter()
            .flat_map(|pass| [&pass.hears, &pass.tells, &pass.keeps]);
        let own = places
            .flatten()
            .filter(|place| place.store == Store::VideoMemory);
        let bytes = own.map(|place| place.bytes.end).max().unwrap_or(0);
        println!(
            "\nСостояние наброска в видеопамяти: {:.1} МиБ",
            bytes as f64 / f64::from(1 << 20)
        );
    }

    fn print_row(
        &self,
        engine: Engine,
        load: super::Load,
        about: &str,
        (shows, from_second): (&[TrackGraph], u32),
    ) {
        let told = self.measure(load, shows, from_second);
        println!(
            "| {} | {about} | {} | {} | {} |",
            engine.told(),
            load.told(),
            self.waits(&told),
            blocks(engine, &told),
        );
    }
}
