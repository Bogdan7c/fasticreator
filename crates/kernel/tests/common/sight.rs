//! Подставные кадры и телеметрия, по которым видно, что ядро отдало согласованный снимок: в обоих лежит то, что прочитано из
//! документа той самой версии, которую ядро при этом назвало.
use super::desk::{Client, capability};
use kernel::*;
use protocol::*;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

pub const TELEMETRY: &str = "test.telemetry";
const FRAME: &str = "project.frame";

/// Что видно в одном снимке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glimpse {
    pub revision: Revision,
    /// Сколько кусков на дорожке, которую режут.
    pub pieces: u32,
    /// Прозрачность клипа, который красят.
    pub opacity: f32,
}

/// Порты программы, у которой есть кадры и числа о себе. Смотрит она на два клипа.
pub struct Sight {
    pub cut: String,
    pub painted: String,
}

impl Sight {
    fn look(&self, frozen: &Frozen) -> Glimpse {
        let named = |name: &str, clip: &document::model::project::Clip| {
            format!("clip:{}", clip.id().value()) == name
        };
        let tracks = frozen.document.tracks();
        let cut = tracks
            .iter()
            .find(|track| track.clips().iter().any(|clip| named(&self.cut, clip)))
            .expect("дорожка с разрезаемым клипом");
        let painted = tracks
            .iter()
            .flat_map(|track| track.clips())
            .find(|clip| named(&self.painted, clip))
            .expect("красящийся клип");
        Glimpse {
            revision: frozen.revision,
            pieces: cut.clips().len() as u32,
            opacity: painted.style().opacity,
        }
    }
}

impl Resources for Sight {
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let glimpse = self.look(&wanted.frozen);
        let mut bytes = glimpse.pieces.to_le_bytes().to_vec();
        bytes.extend(glimpse.opacity.to_le_bytes());
        let length = bytes.len() as u64;
        let offer = Offer {
            variant: wanted.frozen.variant,
            revision: wanted.frozen.revision,
            shape: ResourceShape::Buffer {
                bytes: length,
                stride: 4,
                meaning: "test".to_owned(),
            },
            delivery: Delivery::Raw,
            cost: CopyCost {
                on_card: 0,
                to_processor: 1,
                bytes: length,
            },
            is_draft: false,
            inputs: String::new(),
            lacking: Vec::new(),
            keep_for: Duration::from_secs(5),
        };
        let resource = Arc::new(LentBytes(bytes.into()));
        Ok(Prepared::new(length, move |_| {
            Ok(Supply { offer, resource })
        }))
    }
}

impl Readings for Sight {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::ReadTelemetry];
        vec![capability(TELEMETRY, CapabilityKind::Query, rights)]
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let glimpse = self.look(&asked.frozen);
        let items = json!([{
            "revision": glimpse.revision.0,
            "pieces": glimpse.pieces,
            "opacity": glimpse.opacity,
        }]);
        Ok(Reading { items, next: None })
    }
}

/// Берёт кадр ветки, читает и возвращает. Версию называет аренда.
pub fn frame_of(client: &Client, variant: VariantId) -> Glimpse {
    let answer = client.ask(Request::Acquire {
        resource: FRAME.to_owned(),
        input: json!({}),
        place: Place::root(variant),
    });
    let lease = match answer {
        ServerMessage::Lease { lease, .. } => lease,
        other => panic!("ждали кадра: {other:?}"),
    };
    let resource = lease.id;
    let bytes = match client.ask(Request::Fetch {
        resource,
        offset: 0,
    }) {
        ServerMessage::Piece { bytes, .. } => bytes.to_vec(),
        other => panic!("ждали куска: {other:?}"),
    };
    client.ask(Request::Release { resource });
    let word = |from: usize| -> [u8; 4] { bytes[from..from + 4].try_into().unwrap() };
    Glimpse {
        revision: lease.revision,
        pieces: u32::from_le_bytes(word(0)),
        opacity: f32::from_le_bytes(word(4)),
    }
}

/// Числа главной о себе.
pub fn telemetry(client: &Client) -> Glimpse {
    let page = client.read(TELEMETRY, json!({})).unwrap();
    let row: &Value = &page.items[0];
    let number = |name: &str| row[name].as_u64().unwrap();
    assert_eq!(
        Revision(number("revision")),
        page.revision,
        "версия ответа и снимка одна"
    );
    Glimpse {
        revision: page.revision,
        pieces: number("pieces") as u32,
        opacity: row["opacity"].as_f64().unwrap() as f32,
    }
}
