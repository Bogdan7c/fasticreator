//! Байты аренды у чужой программы: приходят целиком через любой канал, а отобранное не дочитывается.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{Client, Error, protocol::*};
use common::{
    studio::{HEIGHT, Studio, WIDTH},
    *,
};
use kernel::{DiskFiles, Rights};
use serde_json::json;
use std::sync::Arc;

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
    let local = bench.open_local();
    check_both(&come_locally(&local, "helper").unwrap());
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

/// Обещано больше, чем пришло: звука покороче под видом целого не бывает.
#[test]
fn a_sound_shorter_than_promised_is_an_error() {
    let bench = studio();
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let sound = helper.sound(json!({ "promised": 30_000 }), place());
    assert!(matches!(sound, Err(Error::Mismatched)), "{sound:?}");
}
