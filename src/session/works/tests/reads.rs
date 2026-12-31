//! Входы служб: названо ли всё прочитанное.
use super::{endings::Place, *};
use crate::model::ear::SoundSpectrum;

/// У каждой настоящей службы, какая бы ни прибавилась.
#[test]
fn every_service_names_all_it_reads() {
    for service in all() {
        service.prove_its_inputs();
    }
}

/// Чем служба выдаёт прочитанное.
#[derive(Clone, Copy)]
enum Through {
    Told,
    File,
    Answers,
}

/// Служба, которая забыла назвать вход: читает имя дорожки, а о нём молчит. Видно оно в рассказе, в файле или в ответах для всех служб.
struct Forgetful {
    through: Through,
    place: Place,
}

struct ForgetfulErrand {
    name: String,
    file: crate::model::media::MediaContentKey,
    known: Knowledge,
}

/// Звук, который отличает от другого только имя.
#[derive(Debug)]
struct Named(#[expect(dead_code, reason = "читают его словами")] String);

impl SoundSpectrum for Named {
    fn steps_per_second(&self) -> u32 {
        1
    }

    fn power_between(&self, _: f32, _: f32) -> Vec<f32> {
        Vec::new()
    }
}

impl craft::Craft for Forgetful {
    type Input = serde_json::Map<String, Value>;
    type Errand = ForgetfulErrand;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "track.tell",
            summary: "Рассказывает о дорожке.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        _: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<ForgetfulErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let track = frozen.document.tracks().first();
        let errand = ForgetfulErrand {
            name: track.map(|own| own.name().to_owned()).unwrap_or_default(),
            // Файл у монтажа здесь один, и речь не о нём.
            file: spoken_film().0.media_sources()[0].content_key(),
            known: frozen.knowledge.clone(),
        };
        Ok(craft::Ordered::about(frozen, errand))
    }

    fn inputs(&self, _: &ForgetfulErrand, document: &Project, known: &Knowledge) -> craft::Inputs {
        let Some(track) = document.tracks().first() else {
            return craft::Inputs::none("дорожек нет");
        };
        Listening.inputs(&track.id(), document, known)
    }

    fn make(
        &self,
        errand: &ForgetfulErrand,
        underway: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        let nothing = serde_json::Map::new;
        Ok(match self.through {
            Through::Told => {
                let told = [("name".to_owned(), json!(errand.name))];
                craft::Made::told(serde_json::Map::from_iter(told))
            }
            Through::File => {
                let place = drafts::Place::Exactly(self.place.piece(1));
                let draft = underway.draft(place, "names")?;
                std::fs::write(draft.path(), &errand.name).unwrap();
                let file: Box<dyn drafts::Draft> = Box::new(draft.seal()?);
                craft::Made::told(nothing()).with_files([file])
            }
            Through::Answers => {
                let sound: Arc<dyn SoundSpectrum> = Arc::new(Named(errand.name.clone()));
                let heard = errand.known.heard().with(errand.file, Some(sound));
                craft::Made::learned(craft::Answers {
                    seen: errand.known.clone(),
                    known: errand.known.with_heard(heard),
                    told: nothing(),
                })
            }
        })
    }

    fn trial(&self) -> proof::Trial {
        let trial = proof::Stage::of(spoken_film().0, json!({}));
        let proof::Trial::On(mut stage) = trial else {
            unreachable!("это монтаж");
        };
        stage.tools.drafts = self.place.book();
        proof::Trial::On(stage)
    }
}

fn prove_forgetful(through: Through, name: &str) {
    let place = Place::new(name);
    proof::prove(&Forgetful { through, place });
}

/// Проверка обязана ловить, чем бы забытое ни выдало себя.
#[test]
#[should_panic(expected = "/project/tracks/0/name")]
fn a_forgotten_input_is_found() {
    prove_forgetful(Through::Told, "forgets-told");
}

#[test]
#[should_panic(expected = "/project/tracks/0/name")]
fn an_input_forgotten_in_a_file_is_found() {
    prove_forgetful(Through::File, "forgets-file");
}

#[test]
#[should_panic(expected = "/project/tracks/0/name")]
fn an_input_forgotten_in_the_answers_is_found() {
    prove_forgetful(Through::Answers, "forgets-answers");
}

/// Ключ дела держится на том, что названо входом. Ревизия в нём значила бы новый заказ после каждой правки, и неудачного тоже.
#[test]
fn a_key_does_not_change_for_nothing() {
    prove_stocking(false);
}

#[test]
#[should_panic(expected = "ключ меняется от того, что входом не названо")]
fn a_key_with_a_revision_is_found() {
    prove_stocking(true);
}

fn prove_stocking(is_fickle: bool) {
    let stock = Arc::<Stock>::default();
    stock.is_open.store(true, Ordering::SeqCst);
    stock.is_fickle.store(is_fickle, Ordering::SeqCst);
    let proof::Trial::On(stage) = proof::Stage::of(self_ordered::film_of(2), json!({})) else {
        unreachable!("это монтаж");
    };
    proof::prove_keys(&Stocking(stock), &stage);
}
