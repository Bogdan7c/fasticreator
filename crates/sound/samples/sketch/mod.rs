//! Набросок звука к короткому ролику: начало, нарастание, финал. Собран только из партитуры и встроенных узлов, без
//! единого готового звука, и показывает, как такую музыку записывают.
//!
//! Ре минор, 72 удара в минуту. Начало почти пустое: капли с долгим эхом, вздох низкого тона, порыв ветра и тишина
//! между ними. Нарастание идёт пять с половиной тактов по кругу Dm9 – B♭maj7 – Fadd9 – C/E – Gm9 – A7sus4: такт за
//! тактом вступают бочка, бас, тарелочки, колокольчики и том, а фильтр раскрывается. На доминанте всё обрывается.
//! Полтора удара сердца тишины — и главный удар в ре мажоре: свет после минора. Дальше только хвосты, три редких
//! колокольчика и последняя нота.
//!
//! Файл подключают целиком: проверки крейта `sound`, проверки видеокарты и замер цены играют одно и то же.
#![allow(
    dead_code,
    clippy::expect_used,
    reason = "каждый, кто подключает файл, берёт из него своё; имена здесь написаны рукой и проверены"
)]
mod parts;

use sound::*;

/// Готовая к игре музыка.
pub struct Sketch {
    pub graph: Graph,
    pub score: Score,
    /// Вместе с последним хвостом.
    pub seconds: f64,
}

/// Места, по которым ролик меряют, в секундах.
pub const INTRO: [f64; 2] = [0.0, 10.0];
pub const EARLY_BUILD: [f64; 2] = [10.0, 16.6];
pub const MIDDLE_BUILD: [f64; 2] = [16.6, 23.3];
pub const LATE_BUILD: [f64; 2] = [23.3, 28.3];
pub const PAUSE: [f64; 2] = [28.75, 29.95];
pub const BLOW: [f64; 2] = [30.0, 32.0];
pub const LAST_NOTE: f64 = 35.0;
pub const SECONDS: f64 = 42.0;

const BEATS_A_MINUTE: f64 = 72.0;
pub const BEATS_IN_BAR: i64 = 4;
/// С какого такта начинается нарастание, на какой доле всё смолкает и на какой приходит удар. Считают с нуля.
const BUILD: i64 = 3 * BEATS_IN_BAR;
const CUT: i64 = 8 * BEATS_IN_BAR + 2;
const HIT: i64 = 9 * BEATS_IN_BAR;

/// Узлы графа. Номер — место в этом списке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Part {
    Chords = 1,
    Drone,
    Bass,
    Drops,
    Bells,
    Kick,
    Knocks,
    Hats,
    Blow,
    Wind,
    /// Срез аккордов: он и раскрывается.
    Opening,
    /// Аккорды, низкий тон, ветер и бас вместе.
    Air,
    /// Воздух отступает перед бочкой и ударом.
    Breath,
    Chimes,
    Echo,
    Beats,
    Warmth,
    /// Посылы в общий зал.
    Sends,
    Hall,
    Front,
    Whole,
    /// Тишина перед ударом.
    Master,
    Glue,
}

impl Part {
    pub const fn key(self) -> NodeKey {
        NodeKey(self as u32)
    }

    pub const fn node(self) -> &'static str {
        match self {
            Self::Chords | Self::Drone => "pad",
            Self::Bass => "bass",
            Self::Drops | Self::Bells => "bell",
            Self::Kick | Self::Knocks | Self::Hats => "drum",
            Self::Blow => "impact",
            Self::Wind => "wind",
            Self::Opening => "filter",
            Self::Air | Self::Chimes | Self::Beats | Self::Sends | Self::Front | Self::Whole => {
                "mixer"
            }
            Self::Breath => "duck",
            Self::Echo => "echo",
            Self::Warmth | Self::Glue => "saturate",
            Self::Hall => "reverb",
            Self::Master => "gain",
        }
    }

    const ALL: [Self; 23] = [
        Self::Chords,
        Self::Drone,
        Self::Bass,
        Self::Drops,
        Self::Bells,
        Self::Kick,
        Self::Knocks,
        Self::Hats,
        Self::Blow,
        Self::Wind,
        Self::Opening,
        Self::Air,
        Self::Breath,
        Self::Chimes,
        Self::Echo,
        Self::Beats,
        Self::Warmth,
        Self::Sends,
        Self::Hall,
        Self::Front,
        Self::Whole,
        Self::Master,
        Self::Glue,
    ];
}

/// Провода: откуда, куда и в какой вход.
const WIRES: [(Part, Part, &str); 27] = [
    (Part::Chords, Part::Opening, "input"),
    (Part::Opening, Part::Air, "first"),
    (Part::Drone, Part::Air, "second"),
    (Part::Wind, Part::Air, "third"),
    (Part::Bass, Part::Air, "fourth"),
    (Part::Air, Part::Breath, "input"),
    (Part::Beats, Part::Breath, "key"),
    (Part::Drops, Part::Chimes, "first"),
    (Part::Bells, Part::Chimes, "second"),
    (Part::Chimes, Part::Echo, "input"),
    (Part::Kick, Part::Beats, "first"),
    (Part::Blow, Part::Beats, "second"),
    (Part::Beats, Part::Warmth, "input"),
    (Part::Breath, Part::Sends, "first"),
    (Part::Echo, Part::Sends, "second"),
    (Part::Knocks, Part::Sends, "third"),
    (Part::Blow, Part::Sends, "fourth"),
    (Part::Sends, Part::Hall, "input"),
    (Part::Breath, Part::Front, "first"),
    (Part::Echo, Part::Front, "second"),
    (Part::Knocks, Part::Front, "third"),
    (Part::Hats, Part::Front, "fourth"),
    (Part::Front, Part::Whole, "first"),
    (Part::Warmth, Part::Whole, "second"),
    (Part::Hall, Part::Whole, "third"),
    (Part::Whole, Part::Master, "input"),
    (Part::Master, Part::Glue, "input"),
];

pub fn sketch() -> Sketch {
    let id = |name: &str| Id::new(name).expect("имя узла написано по правилам");
    let nodes = Part::ALL.map(|part| {
        let node = built_in_node(id(part.node())).expect("узел есть в программе");
        (part.key(), node.clone())
    });
    let links = WIRES.map(|(from, to, port)| Link {
        from: Origin::Node(from.key()),
        to: to.key(),
        port: id(port),
        passage: Passage::Instant,
    });
    Sketch {
        graph: Graph {
            nodes: nodes.to_vec(),
            links: links.to_vec(),
            exit: Part::Glue.key(),
        },
        score: parts::written(),
        seconds: SECONDS,
    }
}

/// Карта темпа: один темп на весь набросок.
fn tempo() -> TempoMap {
    let tempo = Tempo::from_bpm(BEATS_A_MINUTE).expect("обычный темп");
    TempoMap::steady(tempo, Meter::COMMON)
}

/// Музыкальное место в шестнадцатых долях от начала.
fn sixteenth(count: i64) -> Beat {
    Beat::new(0, count, 4)
}
