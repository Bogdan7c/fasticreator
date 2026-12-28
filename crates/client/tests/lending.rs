//! Байты аренды у чужой программы: приходят целиком через любой канал, а отобранное не дочитывается.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{Client, protocol::*};
use common::*;
use kernel::{DiskFiles, LentBytes, Offer, Resources, Rights, Supply, Wanted};
use serde_json::json;
use std::sync::Arc;

/// Кадр в три точки шириной и звук: больше одного куска и не кратно ему.
struct Studio {
    pixels: Arc<[u8]>,
    samples: Vec<f32>,
}

const WIDTH: u32 = 333;
const HEIGHT: u32 = 101;

impl Studio {
    fn new() -> Self {
        let count = WIDTH * HEIGHT * 4;
        let pixels: Vec<u8> = (0..count).map(|number| (number % 249) as u8).collect();
        Self {
            pixels: pixels.into(),
            samples: (0..20_001).map(|number| number as f32 / 7.0).collect(),
        }
    }
}

impl Resources for Studio {
    fn supply(&self, wanted: &Wanted<'_>) -> Result<Supply, Refusal> {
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
            let shape = ResourceShape::Sound {
                first_frame: 480,
                frames: self.samples.len() as u32,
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
        Ok(Supply {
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
        })
    }
}

fn studio() -> Bench {
    let mut bench = Bench::with(Setting {
        resources: Arc::new(Studio::new()),
        ..Setting::default()
    });
    let rights = [Right::ReadProject, Right::ReadFrames];
    bench.connector("helper", allow(&rights));
    bench
}

fn check_both(client: &Client) {
    let own = Studio::new();
    let picture = client.picture(json!({}), place()).unwrap();
    assert_eq!((picture.width, picture.height), (WIDTH, HEIGHT));
    assert_eq!(picture.pixels, *own.pixels);
    assert_eq!(picture.lease.inputs, "5f3a");
    let sound = client.sound(json!({}), place()).unwrap();
    assert_eq!(sound.samples, own.samples);
    assert_eq!(
        (sound.first_frame, sound.rate, sound.channels),
        (480, 48_000, 1)
    );
}

#[test]
fn a_frame_and_a_sound_come_whole_through_every_channel() {
    let bench = studio();
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    check_both(&helper);
    check_both(&come_by_streams(&bench, "helper").unwrap());
    check_both(&come_inside(&bench, "helper").unwrap());
    // Прочитанное возвращено: место у клиента свободно.
    assert_eq!(helper.situation().unwrap().leases, []);
}

/// Право отобрали посреди чтения: половины картинки не бывает.
#[test]
fn what_was_taken_away_is_not_read_to_the_end() {
    let bench = studio();
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let leased = helper.lease("project.frame", json!({}), place()).unwrap();
    assert!(leased.bytes().is_ok());
    bench.host.set_rights(
        &ConnectorId::new("helper").unwrap(),
        Rights::read(&DiskFiles, allow(&[Right::ReadProject])),
    );
    let refused = leased.bytes().unwrap_err();
    assert_eq!(refused.reason(), Some("lease.over"));
}
