//! Запись возвращали для одного проекта, а открыли уже другой: в чужой она не попадает, а свой предложит её снова.
use super::*;
use crate::{
    app::asked_works::AskedFor,
    project_file::{AtomicProjectWriter, save_document},
    session::{services::media::unfinished::ShownVoice, works::Ticket},
};
use media_engine::recording::{leave_unfinished, sign_of};
use protocol::{Refusal, RefusalCode};
use std::path::Path;

/// Два проекта, у каждого своя папка. В папке первого — брошенная запись, и окно о ней уже спросило.
struct Pair {
    booth: Booth,
    first: PathBuf,
    second: PathBuf,
    /// Брошенная запись.
    cut_off: PathBuf,
    _home: TempDir,
}

impl Pair {
    fn new(name: &str) -> Self {
        let home = TempDir::new(name);
        let [first, second] = ["first", "second"].map(|own| {
            let path = home.file(own).join("film.fcreator");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let empty = crate::model::project::Project::new(Default::default());
            save_document(&empty, &path, &AtomicProjectWriter::new()).unwrap();
            path
        });
        let cut_off = leave_unfinished(&first.with_file_name("Voice recordings"), 3);
        let mut pair = Self {
            booth: Booth::new(),
            first,
            second,
            cut_off,
            _home: home,
        };
        // Без вопроса о правках: в окне стенда уже стоит свой монтаж, и он не записан.
        let empty = crate::model::project::Project::new(Default::default());
        let origin = crate::editor::DocumentOrigin::New;
        pair.booth.window.app().replace_document(empty, origin);
        pair.opens(&pair.first.clone());
        pair.is_offered();
        pair
    }

    fn opens(&mut self, path: &Path) {
        let app = self.booth.window.app();
        app.save
            .request_open_file(path.to_owned(), &mut app.controller, &mut app.save_events);
        self.booth.window.wait_until("другого проекта", |window| {
            window.app().save.location() == Some(path)
        });
    }

    fn is_offered(&mut self) {
        self.booth.window.wait_until("вопроса", |window| {
            window.app().unfinished_voices.is_asked()
        });
        // Свежий вопрос первые кадры ещё встаёт на своё место.
        self.booth.window.settle();
    }

    fn restored(&self) -> PathBuf {
        self.cut_off.with_file_name("Voice 1.wav")
    }

    fn voices_in_library(&mut self) -> usize {
        let document = self.booth.window.app().document();
        let sources = document.media_sources().iter();
        sources
            .filter(|own| own.name().starts_with("Voice"))
            .count()
    }

    /// Запись снова незаконченная, в нынешнем проекте её нет, а прежний её предложит.
    fn stays_with_the_first(&mut self) {
        let cut_off = self.cut_off.clone();
        self.booth.window.wait_until("отложенной записи", |window| {
            window.app().asked_works.is_empty() && cut_off.exists()
        });
        assert!(!self.restored().exists());
        assert_eq!(self.voices_in_library(), 0, "запись легла в чужой проект");
        assert_eq!(self.booth.notice(), notices::VOICE_STAYS_WITH_ITS_PROJECT);
        assert!(!self.booth.window.app().unfinished_voices.is_asked());
        self.opens(&self.first.clone());
        self.is_offered();
        self.booth.window.click("Restore");
        self.booth.window.wait_until("ввоза", |window| {
            let mut sources = window.app().document().media_sources().iter();
            sources.any(|own| own.name().starts_with("Voice 1"))
        });
        assert!(self.restored().exists());
    }
}

/// Другой проект открыли раньше, чем за запись взялись, или когда её уже вернули, а ввезти не успели.
#[test]
fn a_restored_recording_stays_with_the_project_it_was_for() {
    for is_restored in [false, true] {
        let mut pair = Pair::new("former-project");
        pair.booth.window.app().controller.holds_works(true);
        pair.booth.window.click("Restore");
        if is_restored {
            pair.booth.window.app().controller.holds_works(false);
            let restored = pair.restored();
            let window = &mut pair.booth.window;
            window.wait_while_minimized("возвращения", |_| restored.exists());
            // Ввоз бывает и быстрее, чем руки проверки: здесь он не состоялся.
            for asked in &mut window.app().asked_works {
                if let AskedFor::RestoredVoice(voice) = &mut asked.what {
                    voice.import = Ticket::refused(Refusal::new(RefusalCode::Conflict));
                }
            }
        }
        if is_restored {
            // Настоящий ввоз мог успеть изменить проект, и о правках спросили бы: здесь его сменяют без вопроса.
            let empty = crate::model::project::Project::new(Default::default());
            let origin = crate::editor::DocumentOrigin::New;
            pair.booth.window.app().replace_document(empty, origin);
        } else {
            pair.opens(&pair.second.clone());
        }
        pair.booth.window.app().controller.holds_works(false);
        pair.stays_with_the_first();
    }
}

/// Запись легла в свой проект, и только потом открыли другой. Имени у неё не отнимают: прежний проект знает её под этим.
#[test]
fn a_recording_its_project_has_taken_keeps_its_name() {
    let mut pair = Pair::new("former-taken");
    pair.booth.window.click("Restore");
    let window = &mut pair.booth.window;
    window.wait_while_minimized("ввоза", |app| {
        let asked = app.asked_works.iter();
        let imports = asked.filter_map(|asked| match &asked.what {
            AskedFor::RestoredVoice(voice) => Some(app.controller.has_done(&voice.import)),
            AskedFor::LandingVoice(_) => Some(app.controller.has_done(&asked.work)),
            _ => None,
        });
        let mut imports = imports.peekable();
        // Кадр мог застать её конец ещё во время щелчка.
        imports.peek().is_none() || imports.all(|is_done| is_done)
    });
    // Кадры щелчка могли уже сказать о возвращении, и последним тогда говорит ввоз.
    let mut asked = window.app().asked_works.iter();
    let is_untold = asked.any(|asked| matches!(asked.what, AskedFor::RestoredVoice(_)));
    let empty = crate::model::project::Project::new(Default::default());
    let origin = crate::editor::DocumentOrigin::New;
    window.app().replace_document(empty, origin);
    window.wait_until("конца просьб", |window| {
        window.app().asked_works.is_empty()
    });
    assert!(pair.restored().exists() && !pair.cut_off.exists());
    assert_eq!(pair.voices_in_library(), 0);
    let notice = pair.booth.notice();
    assert!(!is_untold || notice.contains("library"), "{notice}");
    assert_ne!(notice, notices::VOICE_STAYS_WITH_ITS_PROJECT);
}

/// Запись вернули, окно об этом сказало, и в библиотеку она ещё летит. В этот миг открыли другой проект: прежний её не получил, и она ждёт его, как любая незаконченная.
#[test]
fn a_recording_on_its_way_to_the_library_is_set_aside_too() {
    let mut pair = Pair::new("former-landing");
    pair.booth.window.click("Restore");
    pair.booth.window.wait_until("возвращения", |window| {
        window.app().asked_works.is_empty()
    });
    let restored = pair.restored();
    assert!(restored.exists());
    // Ввоз быстрее, чем руки проверки: здесь он не состоялся.
    let app = pair.booth.window.app();
    let import = Ticket::refused(Refusal::new(RefusalCode::Conflict));
    let voice = ShownVoice {
        sign: sign_of(&restored),
        file: restored.to_str().unwrap().to_owned(),
    };
    app.await_work(import, AskedFor::LandingVoice(voice));
    let empty = crate::model::project::Project::new(Default::default());
    let origin = crate::editor::DocumentOrigin::New;
    app.replace_document(empty, origin);
    pair.stays_with_the_first();
}
