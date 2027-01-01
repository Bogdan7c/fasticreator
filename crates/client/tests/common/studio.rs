//! Программа, у которой есть один кадр, один звук и экспорт, который ничего не пишет.
use super::*;
use kernel::{
    Acted, Actions, Asked, Host, JobOrder, LentBytes, Offer, Outcome, Prepared, Report, Resources,
    Supply, Wanted,
};
use serde_json::json;

/// Кадр и звук: больше одного куска и не кратно ему.
pub struct Studio {
    pub pixels: Arc<[u8]>,
    pub samples: Vec<f32>,
}

pub const WIDTH: u32 = 333;
pub const HEIGHT: u32 = 101;

impl Studio {
    pub fn new() -> Self {
        let count = WIDTH * HEIGHT * 4;
        let pixels: Vec<u8> = (0..count).map(|number| (number % 249) as u8).collect();
        Self {
            pixels: pixels.into(),
            samples: (0..20_001).map(|number| number as f32 / 7.0).collect(),
        }
    }
}

impl Resources for Studio {
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let supply = self.supply(wanted);
        Ok(Prepared::new(supply.offer.cost.bytes, move |_| Ok(supply)))
    }
}

impl Studio {
    /// `{"promised": N}` во входе — сколько отсчётов обещать, чего бы на самом деле ни было.
    fn supply(&self, wanted: &Wanted<'_>) -> Supply {
        let (shape, bytes) = if wanted.resource == "project.frame" {
            let shape = ResourceShape::Picture {
                width: WIDTH,
                height: HEIGHT,
                pixel: "rgba8".to_owned(),
                color: ColorMeaning {
                    stage: "display".to_owned(),
                    primaries: "bt709".to_owned(),
                    transfer: "srgb".to_owned(),
                },
            };
            (shape, Arc::clone(&self.pixels))
        } else {
            let promised = wanted.input["promised"].as_u64();
            let shape = ResourceShape::Sound {
                first_frame: 480,
                frames: promised.unwrap_or(self.samples.len() as u64) as u32,
                rate: 48_000,
                channels: 1,
            };
            let bytes: Vec<u8> = self
                .samples
                .iter()
                .flat_map(|own| own.to_le_bytes())
                .collect();
            (shape, bytes.into())
        };
        Supply {
            offer: Offer {
                variant: VariantId(1),
                revision: wanted.frozen.revision,
                shape,
                delivery: wanted.deliveries[0],
                cost: CopyCost {
                    on_card: 0,
                    to_processor: 1,
                    bytes: bytes.len() as u64,
                },
                is_draft: false,
                inputs: "5f3a".to_owned(),
                lacking: Vec::new(),
                keep_for: PATIENCE,
            },
            resource: Arc::new(LentBytes(bytes)),
        }
    }
}

pub const EXPORT: &str = "export.video";

/// Принимает экспорты в очередь. Ведёт их [`export_one`].
pub struct Exports;

impl Actions for Exports {
    fn list(&self) -> Vec<Capability> {
        vec![Capability {
            id: EXPORT.to_owned(),
            kind: CapabilityKind::Job,
            summary: "Выводит.".to_owned(),
            input: json!({ "type": "object" }),
            output: json!({ "type": "object" }),
            rights: vec![Right::Export],
            rights_by_input: Vec::new(),
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            can_cancel: true,
            refusals: Vec::new(),
        }]
    }

    fn perform(&self, _: &Asked, _: &str, input: &Value) -> Result<Acted, Refusal> {
        assert!(input["path"].is_string(), "файл не назван: {input}");
        let order = JobOrder::new(EXPORT, Priority::Interactive);
        Ok(Acted::Ordered(Box::new(order)))
    }
}

/// Дожидается заказа и доводит его до конца: половина, потом всё.
pub fn export_one(host: &Host) {
    let until = std::time::Instant::now() + PATIENCE;
    let run = loop {
        if let Some(run) = host.start_next_job(&[EXPORT]) {
            break run;
        }
        assert!(std::time::Instant::now() < until, "экспорт не заказали");
        std::thread::sleep(Duration::from_millis(5));
    };
    let report = Report {
        progress: Some(0.5),
        memory_bytes: 0,
    };
    host.report_job(&run, report);
    let done = Outcome::Done(Some(json!({ "revision": 0 })));
    let settled = host.finish_job(run, done, &InputVersions::new());
    assert_eq!(settled, kernel::Settled::Accepted);
}
