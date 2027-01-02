//! На чём проверяют службы, которым до проекта дела нет: всё, что им нужно, лежит в одной временной папке, а пробует и пишет подставной исполнитель.
use super::{
    Ahead, Makers, Making,
    effects::CheckInput,
    physics::{
        place::NoHome,
        recorder::fake::{Folders, Settled, falling_film},
    },
    postponed::{Lack, Request, Waiting},
};
use crate::{
    cache_making::{CacheTask, fake::FakeMaker},
    effect_trial::Sought,
    engine::{
        ahead::{KnownFrames, KnownProxies},
        format_trials::FormatTrials,
        ports::{ForFile, Kit, Workshop},
        recipe_check::{self, Answer},
        shelves::Shelves,
        solids::{KeptShelf, PaperPhysics},
    },
    model::project::Project,
    session::works::{
        asker::Asker,
        fake::{self, NoCard},
        proof::{Stage, Trial, midst::Files},
        tools::Tools,
    },
    test_support::{TempDir, sample_effect, sample_files},
};
use effect_catalog::Effect;
use media_engine::films::{FilmFormat, FilmTrial};
use protocol::{Refusal, VariantId};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, PoisonError},
    time::Duration,
};

/// Почему этим службам файлы человека ни к чему.
const ABOUT_THE_CARD: Files = Files::None("пробует видеокарту и кодер, а не файлы человека");

/// Мастерская без видеокарты, но с её записями: карту помощник открывает сам.
struct Notes(PathBuf);

impl Workshop for Notes {
    fn kit(&self) -> Result<Kit, Refusal> {
        NoCard::default().kit()
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        Ok(Shelves::within(self.0.join("shelves")))
    }

    fn for_file(&self) -> Result<ForFile, Refusal> {
        Ok(ForFile {
            shelves: self.shelves()?,
            prepared: Default::default(),
            trials: FormatTrials::within(self.0.join("trials"), "test card"),
        })
    }
}

/// Помощник, который справляется с любым делом. Пробу лёгкой копии настоящий оставляет на диске, и этот тоже.
fn making() -> Making {
    let usual = fake::making(&FakeMaker::obedient());
    Arc::new(move |task, helper, minder, say| {
        if let CacheTask::Check { recipe } = task {
            keeps_the_trial(recipe);
        }
        usual(task, helper, minder, say)
    })
}

fn keeps_the_trial(recipe: &media_engine::films::FilmRecipe) {
    /// Файл у проб один на процесс, а проверки идут рядом.
    static ALONE: LazyLock<Mutex<()>> = LazyLock::new(Mutex::default);
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let trial = FilmTrial {
        frame_bytes: 170_000,
        write: Duration::from_millis(4),
        read: Duration::from_millis(2),
    };
    recipe_check::keep(recipe, Answer::Works(trial)).unwrap();
}

/// Стенд, где службам этой папки работает `makers`.
fn stage(input: protocol::Value, change: impl FnOnce(&mut Stage)) -> Trial {
    let folder = TempDir::new("ahead-trial");
    let trial = Stage::beside(input, |stage| {
        let makers = Makers {
            making: making(),
            ..fake::makers()
        };
        let known = (KnownProxies::absent(), KnownFrames::absent());
        let tools = &mut stage.tools;
        let gates = tools.media.cache.gates();
        tools.ahead = Ahead::new(makers, known, Arc::new(NoHome), gates, &tools.attention);
        tools.workshop = Arc::new(Notes(folder.path().to_owned()));
        change(stage);
    });
    trial.within(folder)
}

pub(super) fn measure() -> Trial {
    stage(json!({ "formats": ["hevc"] }), |_| ())
        .reading(ABOUT_THE_CARD)
        // Этим форматом не записалось: виноват может быть и он сам.
        .brought_by(|tools, _| tools.ahead.known.films.suspect(FilmFormat::Hevc))
}

pub(super) fn proxy_try() -> Trial {
    stage(json!({}), |_| ()).reading(ABOUT_THE_CARD)
}

/// Эффект, которого программа не знает, уже понадобился.
pub(super) fn effect_check() -> Trial {
    let settings = sample_effect();
    let settings = settings.settings().expect("образец взят из каталога");
    let effect = settings.effect();
    stage(json!(CheckInput::of(effect)), |stage| {
        let known = &stage.tools.ahead.known.effects;
        known.seek(Sought::Montage, vec![Arc::clone(effect)]);
    })
    .reading(ABOUT_THE_CARD)
    // В библиотеке появился ещё один: без пробы у него не будет плитки.
    .brought_by(|tools, _| {
        let mut files = sample_files();
        files.description.push_str("\n# другой\n");
        let other = Effect::from_files(files).expect("переписан только комментарий");
        let known = &tools.ahead.known.effects;
        known.seek(Sought::Library, vec![Arc::new(other)]);
    })
}

/// Просьба о кадрах отрезка ждёт места.
pub(super) fn postponed_forget() -> Trial {
    stage(json!({ "request": 1 }), |stage| {
        waits_for_room(&stage.tools, &stage.film)
    })
    .reading(Files::None(
        "снимает просьбу, которую помнит сама программа",
    ))
}

/// Просьба о трёх секундах ждёт места в кеше. В подставном оно есть, поэтому подготовка возьмётся за неё сама, при первом же взгляде.
pub(super) fn waits_for_room(tools: &Tools, _: &Project) {
    let input = json!({ "range": { "start": "0s", "end": "3s" } });
    let request = Request {
        variant: VariantId::MAIN,
        input: serde_json::from_value(input).unwrap(),
        begun: None,
    };
    let asker = Waiting::New(Asker::Owner);
    let postponed = &tools.ahead.known.postponed;
    let number = postponed.waits(asker, request, Lack::Room(0), None);
    assert_eq!(number, Some(1));
}

/// Проект сохранили под другим именем, а рядом с прежним лежит его физика.
pub(super) fn physics_move() -> Trial {
    let folders = Folders::new();
    let (former, now) = ("film.fcreator", "second.fcreator");
    let home = folders.folder.path().to_owned();
    let at = |name: &str| home.join(name);
    let mut kept = None;
    let falling = falling_film();
    let physics = PaperPhysics::of(&falling, &Default::default()).expect("в монтаже есть падение");
    let shelf = KeptShelf::beside(Some(folders.beside(former)));
    shelf.make_room().unwrap();
    physics.write(&physics.place_on(&shelf).unwrap()).unwrap();
    let trial = Stage::beside(json!({}), |stage| {
        let place = Arc::new(Settled {
            folder: Some(folders.beside(now)),
            film: stage.film.clone(),
        });
        let known = (KnownProxies::absent(), KnownFrames::absent());
        let tools = &mut stage.tools;
        let gates = tools.media.cache.gates();
        tools.ahead = Ahead::new(fake::makers(), known, place, gates, &tools.attention);
        tools.drafts = crate::session::works::DraftBook::at(at("drafts"));
        // Сама за переезд служба уже не возьмётся: её просят.
        let left = [at(former)];
        tools.ahead.known.physics.opens(Some(&at(now)), &left);
        kept = Some(folders);
    });
    let folders = kept.expect("стенд собран");
    let (former, now) = (at(former), at(now));
    trial
        .reading(Files::None("физику рядом с проектом пишет сама программа"))
        .within(folders.folder)
        // Проект только что сохранили под другим именем.
        .brought_by(move |tools, _| {
            let physics = &tools.ahead.known.physics;
            physics.opens(Some(&former), &[]);
            physics.has_moved(&former, &now);
        })
}
