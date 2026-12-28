//! Копия документа у клиента: снимок, а дальше только события. Что именно изменилось, говорит событие, а новое значение клиент
//! дочитывает у той же версии.
use super::desk::{Client, MAIN};
use kernel::Batch;
use protocol::*;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Mirror {
    pub project: ProjectId,
    pub revision: Revision,
    pub up_to: EventNumber,
    /// Клипы и маркеры целиком, как их читает клиент.
    pub objects: BTreeMap<ObjectId, Value>,
}

/// Документ ушёл так далеко, что версии, о которой событие, уже нет.
#[derive(Debug)]
pub struct Lost;

impl Mirror {
    /// Читает весь документ одной версии, сколько бы его ни правили тем временем.
    pub fn read(client: &Client) -> Self {
        loop {
            if let Ok(mirror) = Self::try_read(client) {
                return mirror;
            }
        }
    }

    fn try_read(client: &Client) -> Result<Self, Lost> {
        let now = client.situation();
        let mut objects = BTreeMap::new();
        for (query, name) in [("clip.list", "clip"), ("marker.list", "marker")] {
            let mut page = Some(first_page());
            loop {
                let answer = client.ask(Request::Read(Read {
                    query: query.to_owned(),
                    input: json!({}),
                    place: Place::root(MAIN),
                    state: DocumentState::Confirmed,
                    at: Some(now.revision),
                    page: page.take(),
                }));
                let answer = page_of(answer)?;
                assert_eq!(answer.revision, now.revision);
                for item in answer.items.as_array().unwrap() {
                    let object: ObjectId = item[name].as_str().unwrap().parse().unwrap();
                    let read = whole(client, &object, now.revision)?;
                    objects.insert(object, read);
                }
                if answer.next.is_none() {
                    break;
                }
                page = Some(Page {
                    after: answer.next,
                    ..first_page()
                });
            }
        }
        Ok(Self {
            project: now.project,
            revision: now.revision,
            up_to: now.event,
            objects,
        })
    }

    /// Применяет события по порядку. `Err` — пришёл разрыв или прошлое забыто: нужен новый снимок.
    pub fn follow(&mut self, client: &Client, batch: &Batch) -> Result<(), Lost> {
        if batch.gap.is_some() {
            return Err(Lost);
        }
        for event in &batch.events {
            assert!(event.number > self.up_to, "события идут по порядку");
            self.up_to = event.number;
            let (EventBody::Edited {
                revision, touched, ..
            }
            | EventBody::Undone {
                revision, touched, ..
            }) = &event.body
            else {
                continue;
            };
            assert_eq!(revision.0, self.revision.0 + 1, "версия пропущена молча");
            self.revision = *revision;
            for touched in touched {
                if !matches!(touched.object, ObjectId::Clip(_) | ObjectId::Marker(_)) {
                    continue;
                }
                if touched.change == Change::Removed {
                    self.objects
                        .remove(&touched.object)
                        .expect("убрали то, чего не было");
                    continue;
                }
                let new = whole(client, &touched.object, *revision)?;
                let former = self.objects.insert(touched.object.clone(), new);
                assert_eq!(
                    former.is_none(),
                    touched.change == Change::Created,
                    "{touched:?}"
                );
            }
        }
        Ok(())
    }
}

fn whole(client: &Client, object: &ObjectId, at: Revision) -> Result<Value, Lost> {
    let read = Request::Read(Read {
        query: "object.get".to_owned(),
        input: json!({ "object": object }),
        place: Place::root(MAIN),
        state: DocumentState::Confirmed,
        at: Some(at),
        page: None,
    });
    Ok(page_of(client.ask(read))?.items)
}

/// Страницы нарочно короче списка.
fn first_page() -> Page {
    Page {
        most: 3,
        after: None,
    }
}

fn page_of(answer: ServerMessage) -> Result<PageOf, Lost> {
    match answer {
        ServerMessage::Page { page, .. } => Ok(page),
        ServerMessage::Refused { refusal, .. } => {
            let reason = refusal.reason.as_deref().unwrap_or_default();
            let is_past = [
                kernel::reasons::REVISION_FORGOTTEN,
                kernel::reasons::PROJECT_REPLACED,
            ];
            assert!(is_past.contains(&reason), "{refusal:?}");
            Err(Lost)
        }
        other => panic!("ждали чтения: {other:?}"),
    }
}
