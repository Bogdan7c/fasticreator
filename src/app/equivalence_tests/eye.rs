//! Наблюдатель: только читает. Всё, что он отдаёт, взято теми же просьбами, что доступны любому клиенту, и целиком:
//! все страницы списка, весь проект с ветками, ресурс вместе с его описанием.
use super::{speaker::Direct, stand::direct};
use kernel::Host;
use protocol::{Page, Place, Request, ResourceId, ServerMessage, Subscribe, Topic, VariantId};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Столько ждут новости, которую рассказывает чужой поток.
const NEWS_PATIENCE: Duration = Duration::from_secs(10);
/// Столько тишины значит, что всё разосланное дошло.
pub(super) const QUIET: Duration = Duration::from_millis(300);
/// Страница истории нарочно мала: прочитанная не до конца история сразу видна.
const HISTORY_PAGE: u32 = 2;

/// Посчитанный кадр или кусок звука: сами байты и то, чем их считать.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Media {
    /// Размер, формат точки и цвет; частота и число каналов.
    pub(super) shape: Value,
    /// Чего не хватило до готового вида.
    pub(super) lacking: Vec<String>,
    pub(super) bytes: Vec<u8>,
}

pub(super) struct Eye {
    pub(super) look: Direct,
    pub(super) host: Host,
    /// Чего кадру может не хватать. Обычно ничего: сравнивают окончательные кадры.
    pub(super) may_lack: &'static [&'static str],
}

impl Eye {
    pub(super) fn new(host: &Host) -> Self {
        Self {
            look: direct(host, "eye"),
            host: host.clone(),
            may_lack: &[],
        }
    }

    pub(super) fn listen(&mut self) {
        let subscribe = Subscribe {
            topics: vec![Topic::Document, Topic::Settings, Topic::Shelves],
            after: None,
        };
        self.look.ask(Request::Subscribe(subscribe)).unwrap();
    }

    /// События целиком, без одного номера по порядку. Ждёт названные: не пришли за срок — это разница с рукой, а не повод
    /// мигать. Потом ждёт тишины `quiet`: лишняя новость после нужной — тоже разница.
    pub(super) fn events(&mut self, awaited: &[&str], quiet: Duration) -> Vec<Value> {
        let (session, link) = self.look.parts();
        let until = Instant::now() + NEWS_PATIENCE;
        let mut last_news = Instant::now();
        let mut told = Vec::new();
        loop {
            let batch = session.read_events(link, usize::MAX).unwrap();
            assert!(
                batch.gap.is_none(),
                "часть событий пропала: {:?}",
                batch.gap
            );
            if !batch.events.is_empty() {
                last_news = Instant::now();
            }
            told.extend(batch.events.iter().map(|event| {
                let mut event = serde_json::to_value(&**event).unwrap();
                event.as_object_mut().unwrap().remove("number");
                event
            }));
            let has_all = awaited
                .iter()
                .all(|name| told.iter().any(|event| event["event"] == *name));
            let is_settled = has_all && last_news.elapsed() >= quiet;
            if is_settled || Instant::now() > until {
                return told;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Вся история ветки, от свежей записи к старой.
    pub(super) fn history(&mut self, variant: VariantId) -> Vec<Value> {
        self.all_pages(variant, "history.list", json!({}), HISTORY_PAGE)
    }

    pub(super) fn all_pages(
        &mut self,
        variant: VariantId,
        query: &str,
        input: Value,
        most: u32,
    ) -> Vec<Value> {
        let mut items = Vec::new();
        let mut after = None;
        loop {
            let page = Page { most, after };
            let (piece, next) = self.look.page_of(variant, query, input.clone(), Some(page));
            items.extend(piece.as_array().expect("список").iter().cloned());
            match next {
                Some(next) => after = Some(next),
                None => return items,
            }
        }
    }

    pub(super) fn resource(&mut self, resource: &str, input: Value, variant: VariantId) -> Media {
        let request = Request::Acquire {
            resource: resource.to_owned(),
            input,
            place: Place::root(variant),
        };
        let lease = match self.look.ask(request) {
            Ok(ServerMessage::Lease { lease, .. }) => lease,
            // Момента за концом монтажа нет. Это тоже увиденное: у кого монтаж другой длины, у того ответ другой.
            Err(reason) => {
                return Media {
                    shape: json!({ "refused": reason }),
                    lacking: Vec::new(),
                    bytes: Vec::new(),
                };
            }
            other => panic!("ждали {resource}: {other:?}"),
        };
        let lacking = lease.lacking.iter();
        let is_expected = lacking
            .map(String::as_str)
            .all(|own| self.may_lack.contains(&own));
        let is_whole = is_expected && lease.is_draft == !lease.lacking.is_empty();
        assert!(is_whole, "{lease:?}");
        let bytes = self.fetch(lease.id);
        let released = self.look.ask(Request::Release { resource: lease.id });
        released.unwrap();
        Media {
            shape: serde_json::to_value(&lease.shape).unwrap(),
            lacking: lease.lacking,
            bytes,
        }
    }

    fn fetch(&mut self, resource: ResourceId) -> Vec<u8> {
        let mut bytes = Vec::new();
        loop {
            let offset = bytes.len() as u64;
            let request = Request::Fetch { resource, offset };
            let (piece, total) = match self.look.ask(request) {
                Ok(ServerMessage::Piece {
                    bytes: piece,
                    total,
                    ..
                }) => (piece, total),
                other => panic!("ждали куска: {other:?}"),
            };
            bytes.extend_from_slice(&piece);
            if bytes.len() as u64 >= total {
                return bytes;
            }
        }
    }
}
