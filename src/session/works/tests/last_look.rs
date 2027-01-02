//! Последний взгляд на диск: правку готовят не один раз, и между попытками файл успевают подменить.
use super::*;
use crate::session::works::service::Of;
use craft::{Craft, Described, Edit, Inputs, Made, Ordered};
use kernel::WhileInHand;

/// Что делают другие, пока правку готовят в первый раз.
type Meanwhile = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// Ставит метку, если в файле всё ещё то, что она прочла.
struct Marking {
    meanwhile: Meanwhile,
    is_other: Arc<AtomicBool>,
}

const MARK: &str = "file.mark";

impl Craft for Marking {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> Described {
        Described {
            id: MARK,
            summary: "Ставит метку по файлу.",
            rights: &[Right::EditDirectly],
            ..Listening.described()
        }
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<Ordered<()>, Refusal> {
        Ok(Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("метка ни от чего в документе не зависит")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<Made, Refusal> {
        let (meanwhile, is_other) = (Arc::clone(&self.meanwhile), Arc::clone(&self.is_other));
        Ok(Made::edit(Edit {
            place: crate::model::project::Place::MAIN,
            while_in_hand: WhileInHand::Waits,
            completes: None,
            told: Box::new(|_| Default::default()),
            last_look: Box::new(move || {
                let is_same = !is_other.load(Ordering::SeqCst);
                let changed = Refusal::new(RefusalCode::NotAllowedHere);
                let changed = changed.because(reasons::MEDIA_FILE_CHANGED);
                is_same.then_some(()).ok_or(changed)
            }),
            commands: Box::new(move |batch| {
                batch.take(EditorCommand::AddMarker { at: Time::ZERO })?;
                let meanwhile = meanwhile.lock().unwrap().take();
                meanwhile.into_iter().for_each(|act| act());
                Ok(())
            }),
        }))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::Beside
    }
}

/// Правка была уже готова, когда рядом поправили монтаж: её готовят заново, по нынешнему. А файл к этому времени подменили — прочитанное раньше в проект не ложится.
#[test]
fn a_file_swapped_between_two_tries_is_noticed() {
    for is_swapped in [false, true] {
        let (meanwhile, is_other) = (Meanwhile::default(), Arc::<AtomicBool>::default());
        let service = Of(Marking {
            meanwhile: Arc::clone(&meanwhile),
            is_other: Arc::clone(&is_other),
        });
        let bench = Bench::serving(Arc::new(service), |_| ());
        let (session, owner, track) = (bench.host.session(), bench.owner, bench.track);
        *meanwhile.lock().unwrap() = Some(Box::new(move || {
            let volume = TrackState::Volume(Volume::from_db(-3.0));
            let quieter = EditorCommand::SetTrackState {
                track,
                state: volume,
            };
            let place = crate::model::project::Place::MAIN;
            session.apply(owner, place, quieter).unwrap();
            is_other.store(is_swapped, Ordering::SeqCst);
        }));
        let job = bench.orders(bench.owner, MARK, json!({}));
        let end = bench.ended(job);
        assert!(meanwhile.lock().unwrap().is_none(), "ничего не случилось");
        let markers = bench.document().markers().len();
        if is_swapped {
            assert_eq!(markers, 0, "{end:?}");
            assert_eq!(why(&end), reasons::MEDIA_FILE_CHANGED);
        } else {
            assert!(matches!(end, JobState::Done { .. }), "{end:?}");
            assert_eq!(markers, 1);
        }
    }
}
