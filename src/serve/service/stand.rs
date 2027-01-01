//! Служба без окна в этом же процессе: стенду сравнения путей (`app::equivalence_tests`) нужно ядро службы, чтобы посмотреть
//! на то, что она сделала. Настоящий отдельный процесс стенд проверяет тоже, но заглянуть внутрь него нечем.
use super::{Hands, Service};
use crate::{
    black_box::BlackBox,
    engine::{cache_care::CacheCare, speech::fake::FakeSpeech},
    export::fake::FakeRunner,
    serve::following::lock,
    session::{
        ClientSettings,
        door::{Access, DoorAction, DoorAnswer, DoorSettings, Level, Profile},
        project::{ProjectHome, SafePlaces},
        services::media::fake::FakeVoices,
        works::{
            DraftBook,
            fake::{self, examine_by_name},
        },
    },
    shelves::ShelvesHome,
    test_support::TempDir,
    workspace::SettingsHome,
};
use kernel::Host;
use protocol::{Decision, Grant, Right};
use std::path::Path;
use std::sync::Arc;

/// Права программы в проверках: обычная правка монтажа, файлы всего диска и названное сверх этого.
pub(crate) fn grants_of_the_stand(more: &[Right]) -> Vec<Grant> {
    let usual = Access::usual(Level::Edit);
    let access = Access {
        // Права на файлы без папки нет ни у кого, а лежат они у каждой проверки в своей временной.
        folders: vec!["/".to_owned()],
        // На обычной ступени о видео спрашивают владельца, а решает первая выдача этого права: добавленная следом ничего бы не дала.
        export: if more.contains(&Right::Export) {
            Decision::Allow
        } else {
            usual.export
        },
        ..usual
    };
    access.grants_with(more.iter().copied())
}

pub(crate) struct Headless {
    /// Адрес локального канала и коннектор с правом править: с ними входит клиент.
    pub(crate) address: String,
    pub(crate) connector: String,
    pub(crate) secret: String,
    service: Service,
    /// Дверь и копии проекта живут здесь, пока жива служба.
    _folder: TempDir,
}

impl Headless {
    /// `shelves` — папка личных полок этой службы, `more` — права клиента сверх правки монтажа.
    pub(crate) fn open(project: &Path, shelves: &Path, more: &[Right]) -> Self {
        let folder = TempDir::new("stand-service");
        let settings = SettingsHome::in_memory();
        let black_box = BlackBox::absent(settings.now().black_box.recorder(None));
        let homes = (settings, ShelvesHome::in_folder(shelves));
        let cache = CacheCare::of(folder.file("cache"));
        let hands = Hands {
            runner: Box::new(FakeRunner::default()),
            models: Arc::new(fake::library_for_masks()),
            examine: examine_by_name(),
            drafts: DraftBook::at(folder.file("drafts")),
            makers: fake::makers(),
            cleaner: FakeVoices::default().cleaner(),
            ear: Arc::new(FakeSpeech::default()),
            bin: crate::session::services::media::fake::bin(),
            objects: fake::prompt_objects(),
            cache,
        };
        let project = Some(project.to_owned());
        let service = Service::open_with(ProjectHome::default(), hands, project, homes, black_box);
        let mut service = service.unwrap();
        // Копии работы не ложатся в личную папку человека.
        service
            .home
            .keep_copies_in(SafePlaces::within(folder.path()));
        let door = DoorSettings {
            local: true,
            folder: Some(folder.file("run")),
            ..DoorSettings::default()
        };
        let mut addresses = service
            .open_door(&door, &ClientSettings::default())
            .unwrap();
        let name = "Helper".to_owned();
        let profile = Profile::LocalProgram;
        let added = lock(&service.desk).carry_out(DoorAction::Add { name, profile });
        let Ok(DoorAnswer::Secret { connector, secret }) = added else {
            panic!("коннектор не заведён: {added:?}");
        };
        let grants = grants_of_the_stand(more);
        let name = connector.as_str().to_owned();
        let set = DoorAction::SetGrants { connector, grants };
        lock(&service.desk).carry_out(set).unwrap();
        Self {
            address: addresses.remove(0),
            connector: name,
            secret: secret.reveal().to_owned(),
            service,
            _folder: folder,
        }
    }

    pub(crate) fn host(&self) -> &Host {
        &self.service.host
    }
}
