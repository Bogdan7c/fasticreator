//! Готовое, которое не пригодилось: пока правку, пробу или отмену готовили, вмешался сосед. Отвергнутый документ освобождают уже
//! вне замка. За этим следит сам [`Session::within`]: освобождение он считает той же долгой работой, что и обход.
use super::*;
use crate::reasons;
use protocol::{GestureId, GestureStep, Refusal, VariantId};
use std::sync::Mutex;

type Deed = Box<dyn FnOnce() + Send>;

/// Часы, которые перед назначенным входом под замок делают чужое дело.
#[derive(Default)]
struct Meddling(Mutex<Option<(u32, Deed)>>);

impl Clock for Meddling {
    fn now(&self) -> Now {
        let mut planned = self.0.lock().unwrap();
        let deed = match planned.take() {
            Some((1, deed)) => Some(deed),
            Some((entry, deed)) => {
                *planned = Some((entry - 1, deed));
                None
            }
            None => None,
        };
        drop(planned);
        if let Some(deed) = deed {
            deed();
        }
        Now {
            running: Duration::from_millis(1),
            unix_seconds: 1_800_000_000,
        }
    }
}

/// Стол, клиент с открытым жестом и одной правкой за спиной.
struct Scene {
    table: Table,
    clock: Arc<Meddling>,
    ann: Link,
    clips: Vec<String>,
    /// Последняя версия, которую клиент видел.
    seen: Revision,
}

const GESTURE: GestureId = GestureId(1);

impl Scene {
    fn new() -> Arc<Self> {
        let clock = Arc::new(Meddling::default());
        let ports = |own| Ports {
            clock: clock.clone(),
            ..own
        };
        let table = Table::on(FixtureId::MixedMedia, HistoryLimits::default(), ports);
        let ann = table.join("ann");
        let clips = table.clips();
        table.edit(ann, "before", vec![fade(&clips[0], 40.0)]);
        let scene = Self {
            seen: table.host.revision(),
            table,
            clock,
            ann,
            clips,
        };
        scene.gesture(GestureStep::Begin {
            gesture: GESTURE,
            expected: scene.seen,
            place: Place::root(VariantId::MAIN),
        });
        scene.show(1, 10.0);
        Arc::new(scene)
    }

    fn gesture(&self, step: GestureStep) -> ServerMessage {
        self.table.ask(self.ann, Request::Gesture(step))
    }

    fn show(&self, number: u64, opacity: f64) -> ServerMessage {
        self.gesture(GestureStep::Show {
            gesture: GESTURE,
            number,
            commands: vec![fade(&self.clips[1], opacity)],
        })
    }

    fn ask(&self, what: Asks) -> ServerMessage {
        match what {
            Asks::Edit => {
                let commands = vec![fade(&self.clips[2], 10.0)];
                let edit = edit("same", self.seen, commands);
                self.table.ask(self.ann, Request::Edit(edit))
            }
            Asks::Undo => {
                let undo = Request::Undo {
                    operation: operation("same"),
                    variant: VariantId::MAIN,
                    expected: self.seen,
                };
                self.table.ask(self.ann, undo)
            }
            Asks::Show => self.show(2, 20.0),
            Asks::Commit => self.gesture(GestureStep::Commit {
                gesture: GESTURE,
                number: 1,
                operation: operation("same"),
            }),
        }
    }

    fn meddle(&self, how: Meddler, what: Asks) {
        let table = &self.table;
        match how {
            Meddler::Twin => drop(self.ask(what)),
            Meddler::NewerShow => drop(self.show(3, 30.0)),
            Meddler::Cancel => {
                self.gesture(GestureStep::Cancel { gesture: GESTURE });
            }
            Meddler::Revoke => {
                let connector = ConnectorId::new("ann").unwrap();
                let nothing = Rights::read(&DiskFiles, Vec::new());
                let session = &table.session;
                session
                    .set_rights(table.window, &connector, nothing)
                    .unwrap();
            }
            Meddler::OtherProject => {
                table.host.open(opened(FixtureId::MixedMedia)).unwrap();
            }
            Meddler::Leave => table.session.disconnect(self.ann),
            Meddler::SameClips => {
                let clips = self.clips[..3].iter();
                let commands = clips.map(|clip| fade(clip, 77.0)).collect();
                table.edit(table.window, "foreign", commands);
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Asks {
    Edit,
    Undo,
    Show,
    Commit,
}

#[derive(Clone, Copy, Debug)]
enum Meddler {
    Twin,
    NewerShow,
    Cancel,
    Revoke,
    OtherProject,
    Leave,
    SameClips,
}

/// Каждая просьба, каждый сосед и каждый шаг, на котором он мог успеть.
#[test]
fn what_is_not_needed_is_freed_outside_the_lock() {
    use Meddler::{Cancel, Leave, NewerShow, OtherProject, Revoke, SameClips, Twin};
    let mut met = 0;
    for what in [Asks::Edit, Asks::Undo, Asks::Show, Asks::Commit] {
        for how in [
            Twin,
            NewerShow,
            Cancel,
            Revoke,
            OtherProject,
            Leave,
            SameClips,
        ] {
            for entry in 1..10 {
                let scene = Scene::new();
                let own = scene.clone();
                let deed: Deed = Box::new(move || own.meddle(how, what));
                *scene.clock.0.lock().unwrap() = Some((entry, deed));
                let answer = scene.ask(what);
                let is_over = scene.clock.0.lock().unwrap().take().is_some();
                let is_crash =
                    |refusal: &Refusal| refusal.reason.as_deref() == Some(reasons::CRASHED);
                if let ServerMessage::Refused { refusal, .. } = &answer {
                    // Сторож замка падает в том же потоке, и просьба отвечает «упало».
                    assert!(!is_crash(refusal), "{what:?}, {how:?}, вход {entry}");
                }
                assert!(!scene.table.host.is_damaged());
                if is_over {
                    break;
                }
                met += 1;
            }
        }
    }
    assert!(met > 60, "сосед успел всего {met} раз");
}
