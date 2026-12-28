//! Байты аренды: их читают кусками, только хозяин, только в срок и только пока есть право.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Client, Desk, MAIN, film, mark, settings};
use common::*;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    num::NonZeroU64,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Отдаёт одни и те же байты путём, который попросили, и помнит, о какой версии просили.
struct Shelf {
    whole: Arc<[u8]>,
    asked: Mutex<Vec<(Revision, Vec<Delivery>)>>,
}

impl Shelf {
    fn of(length: usize) -> Arc<Self> {
        let whole: Vec<u8> = (0..length).map(|number| (number % 251) as u8).collect();
        Arc::new(Self {
            whole: whole.into(),
            asked: Mutex::default(),
        })
    }
}

impl Resources for Shelf {
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let own = (wanted.frozen.revision, wanted.deliveries.to_vec());
        self.asked.lock().unwrap().push(own);
        let is_shared = wanted.input["shared"] == true;
        let bytes = self.whole.len() as u64;
        Ok(Prepared::new(bytes, move |_| {
            let picture = picture(bytes, Duration::from_secs(5));
            Ok(Supply {
                offer: Offer {
                    delivery: if is_shared {
                        Delivery::Shared
                    } else {
                        Delivery::Raw
                    },
                    ..picture
                },
                resource: if is_shared {
                    Arc::new("память видеокарты")
                } else {
                    Arc::new(LentBytes(Arc::clone(&self.whole)))
                },
            })
        }))
    }
}

const PIECE: u64 = 1000;

fn desk(shelf: &Arc<Shelf>) -> Desk {
    let mut settings = settings();
    settings.session.largest_piece_bytes = NonZeroU64::new(PIECE).unwrap();
    let shelf = Arc::clone(shelf);
    Desk::on(film(), settings, |own| Ports {
        resources: shelf,
        ..own
    })
}

fn take(client: &Client, input: Value) -> ResourceId {
    let answer = client.ask(Request::Acquire {
        resource: "bytes".to_owned(),
        input,
        place: Place::root(MAIN),
    });
    match answer {
        ServerMessage::Lease { lease, .. } => lease.id,
        other => panic!("ждали аренды: {other:?}"),
    }
}

fn fetch(client: &Client, resource: ResourceId, offset: u64) -> Result<(u64, Vec<u8>), Refusal> {
    match client.ask(Request::Fetch { resource, offset }) {
        ServerMessage::Piece {
            resource: own,
            offset: from,
            total,
            bytes,
            ..
        } => {
            assert_eq!((own, from), (resource, offset));
            Ok((total, bytes.to_vec()))
        }
        ServerMessage::Refused { refusal, .. } => Err(refusal),
        other => panic!("ждали куска: {other:?}"),
    }
}

#[test]
fn a_resource_is_read_whole_in_pieces_no_larger_than_allowed() {
    let shelf = Shelf::of(2500);
    let desk = desk(&shelf);
    let ann = desk.editor("ann");
    let resource = take(&ann, json!({}));
    let mut whole = Vec::new();
    let mut lengths = Vec::new();
    loop {
        let (total, bytes) = fetch(&ann, resource, whole.len() as u64).unwrap();
        lengths.push(bytes.len());
        whole.extend(bytes);
        if whole.len() as u64 == total {
            break;
        }
    }
    assert_eq!(whole, *shelf.whole);
    assert_eq!(lengths, [1000, 1000, 500]);
    // Любой кусок можно спросить ещё раз и с любого места.
    let (_, again) = fetch(&ann, resource, 2499).unwrap();
    assert_eq!(again, shelf.whole[2499..]);
    let beyond = (
        RefusalCode::OutOfRange,
        reasons::LEASE_ENDED_BEFORE.to_owned(),
    );
    assert_eq!(code(fetch(&ann, resource, 2500)), beyond);
}

/// Ресурс, который уходит одним куском, не копируют. Кусок большого — своя память: пока его не дочитали, ресурс уже свободен.
#[test]
fn an_unread_piece_does_not_hold_the_whole_resource() {
    let small = Shelf::of(1000);
    let own_desk = desk(&small);
    let ann = own_desk.editor("ann");
    let resource = take(&ann, json!({}));
    let piece = own_desk.session.fetch(ann.link, resource, 0).unwrap();
    assert!(piece.bytes.is_from(&small.whole));

    let large = Shelf::of(2500);
    let desk = desk(&large);
    let ann = desk.editor("ann");
    let resource = take(&ann, json!({}));
    let holders = Arc::strong_count(&large.whole);
    let piece = desk.session.fetch(ann.link, resource, 1000).unwrap();
    assert_eq!((piece.offset, piece.total), (1000, 2500));
    ann.ask(Request::Release { resource });
    assert_eq!(Arc::strong_count(&large.whole), holders - 1, "ресурс занят");
    assert_eq!(*piece.bytes, large.whole[1000..2000]);
}

#[test]
fn an_empty_resource_gives_an_empty_piece() {
    let desk = desk(&Shelf::of(0));
    let ann = desk.editor("ann");
    let resource = take(&ann, json!({}));
    assert_eq!(fetch(&ann, resource, 0), Ok((0, Vec::new())));
}

/// Чужая, возвращённая, просроченная и отобранная аренда отвечает причиной, а не пустотой.
#[test]
fn a_lease_that_is_over_says_so() {
    let desk = desk(&Shelf::of(10));
    let ann = desk.editor("ann");
    let bob = desk.editor("bob");
    let over = || (RefusalCode::NotFound, reasons::LEASE_OVER.to_owned());
    let resource = take(&ann, json!({}));
    assert_eq!(code(fetch(&bob, resource, 0)), over(), "чужая");
    ann.ask(Request::Release { resource });
    assert_eq!(code(fetch(&ann, resource, 0)), over(), "возвращённая");
    let resource = take(&ann, json!({}));
    assert!(fetch(&ann, resource, 0).is_ok());
    desk.clock.pass(6);
    assert_eq!(code(fetch(&ann, resource, 0)), over(), "просроченная");
    let resource = take(&ann, json!({}));
    let rest = vec![allow(Right::ReadProject)];
    desk.host.set_rights(&connector("ann"), rights(rest));
    assert_eq!(code(fetch(&ann, resource, 0)), over(), "отобранная");
}

/// Недочитанное чужой программой никого не держит: пока её аренда жива, остальные правят и читают своё.
#[test]
fn a_client_that_does_not_read_on_holds_nobody() {
    let shelf = Shelf::of(2500);
    let desk = desk(&shelf);
    let slow = desk.editor("slow");
    let quick = desk.editor("quick");
    let half_read = take(&slow, json!({}));
    let piece = desk.session.fetch(slow.link, half_read, 0).unwrap();
    quick.send("edit", vec![mark(0.5)]).unwrap();
    let own = take(&quick, json!({}));
    assert!(fetch(&quick, own, 0).is_ok());
    desk.clock.pass(6);
    desk.host.tick();
    // Срок вышел, пока кусок был в дороге: досылают то, что уже взято.
    assert_eq!(*piece.bytes, shelf.whole[..1000]);
    assert!(fetch(&slow, half_read, 1000).is_err());
}

#[test]
fn a_resource_lent_as_memory_has_no_bytes_to_read() {
    let desk = desk(&Shelf::of(10));
    let ann = desk.editor("ann");
    let resource = take(&ann, json!({ "shared": true }));
    let refusal = code(fetch(&ann, resource, 0));
    let expected = reasons::LEASE_HAS_NO_BYTES.to_owned();
    assert_eq!(refusal, (RefusalCode::Unavailable, expected));
}

/// Ресурс считают по подтверждённому на миг просьбы, а программа знает, каким путём его можно отдать.
#[test]
fn a_resource_is_counted_from_one_version() {
    let shelf = Shelf::of(10);
    let desk = desk(&shelf);
    let ann = desk.editor("ann");
    let before = desk.revision();
    take(&ann, json!({}));
    ann.send("edit", vec![mark(0.5)]).unwrap();
    take(&ann, json!({}));
    let asked = shelf.asked.lock().unwrap();
    let seen: Vec<_> = asked.iter().map(|(revision, _)| *revision).collect();
    assert_eq!(seen, [before, Revision(before.0 + 1)]);
    assert_eq!(asked[0].1, [Delivery::Shared, Delivery::Raw]);
}
