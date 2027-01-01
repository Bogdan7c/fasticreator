//! Чем службы работают. У окна и у программы без окна инструменты свои, а сами службы одни и те же.
use super::of_project::{OfProject, Turned};
use super::{
    attention::Attention,
    draft_book::{Disk, DraftBook},
    known_models::{KnownModels, ModelShelf},
    underway::Steps,
};
use crate::{
    engine::{
        ahead::{AheadRules, proxies::ProxyRules},
        automation::Hearing,
        ports::Workshop,
        provider::examine_until,
        shelves::FootageLooks,
    },
    media::{MediaPath, SourceReport},
    model::time::Time,
    session::services::{
        ahead::{Ahead, KnownAhead},
        media::{ChosenForMedia, Media, MediaMemory},
        objects::{ObjectChoices, ObjectMemory, Objects},
    },
};
use document::file_stamp::{ContentMark, FileStamp};
use kernel::{ProjectTurn, Waker};
use media_engine::error::EngineError;
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Читает, что лежит в файле, пока ответа ждут. Зовут в потоке работ: файл бывает и на медленном диске. Шаги спрашивают на каждом куске: так чтение и
/// бросают, и отличают от зависшего.
pub type Examine =
    Arc<dyn Fn(&MediaPath, Steps) -> Result<Examined, EngineError> + Send + Sync + 'static>;

/// Каким файл застали, когда за него взялись.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLook {
    path: PathBuf,
    /// `None` — такого файла нет.
    stamp: Option<FileStamp>,
}

impl FileLook {
    pub(super) fn at(path: PathBuf) -> Self {
        Self {
            stamp: FileStamp::at(&path),
            path,
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Каким открытый файл лежит здесь: даже если его имя тем временем занял другой.
    pub(super) fn of(path: PathBuf, file: &File) -> Self {
        let stamp = file.metadata().ok().as_ref().map(FileStamp::of);
        Self { path, stamp }
    }

    /// Где он лежит. На диск за этим не ходят: приметы сняли раньше.
    pub(super) fn disk(&self) -> Disk {
        let device = self.stamp.as_ref().and_then(FileStamp::device);
        device.map_or_else(|| Disk::of_path(&self.path), Disk::Device)
    }

    pub(super) const fn is_there(&self) -> bool {
        self.stamp.is_some()
    }

    /// Лежит ли там сам файл, а не ссылка на него. За ссылкой чужое место: файл оттуда уйдёт, а она останется вести в никуда. Смотрит на диск.
    pub(super) fn is_own_file(&self) -> bool {
        let found = std::fs::symlink_metadata(&self.path);
        self.is_there() && found.is_ok_and(|found| found.is_file())
    }

    /// Тот ли это ещё файл. Смотрит на диск, поэтому зовут из потока работ.
    pub fn is_same(&self) -> bool {
        FileStamp::at(&self.path) == self.stamp
    }
}

/// Прочитанное о файле и сам он, каким его читали.
#[derive(Clone, Debug)]
pub struct Examined {
    pub report: SourceReport,
    pub look: FileLook,
}

impl Examined {
    /// Приметы снимают до чтения: файл, который подменили посреди него, уже не тот. Ходит на диск.
    pub fn reading(
        path: &MediaPath,
        read: impl FnOnce() -> Result<SourceReport, EngineError>,
    ) -> Result<Self, EngineError> {
        let look = FileLook::at(path.as_str().into());
        let mark = ContentMark::at(path.as_str().as_ref());
        let report = read()?.with_mark(mark);
        Ok(Self { report, look })
    }
}

/// Чтение настоящих файлов. `still_duration` — сколько в монтаже длится неподвижная картинка.
pub fn examine_files(still_duration: Time) -> Examine {
    Arc::new(move |path, steps| {
        Examined::reading(path, || {
            examine_until(path, still_duration, move || steps.should_stop())
        })
    })
}

#[derive(Clone)]
pub struct Tools {
    /// Видеокарта, очередь нейросетей и полки готового. Как считать, спрашивают у настроек в миг просьбы.
    pub workshop: Arc<dyn Workshop>,
    /// Каталог моделей и то, что из него скачано.
    pub models: ModelShelf,
    pub examine: Examine,
    pub heard: Heard,
    /// Можно ли сейчас занимать видеокарту и видеоблок.
    pub attention: Attention,
    /// Черновики файлов, которые службы пишут.
    pub drafts: DraftBook,
    /// Велит службам взяться за дело заново.
    pub afresh: Afresh,
    /// Исполнители и память служб, которые готовят и проверяют заранее.
    pub ahead: Ahead,
    /// Файлы, звук и речь.
    pub media: Media,
    /// Кто ищет предметы на картинке и вырезает их.
    pub objects: Objects,
}

/// То, что службы помнят. Ни диска, ни видеокарты отсюда не достать, и это нарочно: спрашивают их об этом в общем на всех потоке, и один зависший остановил бы остальных.
///
/// Память новой службы — новое поле здесь. А её исполнителям, полкам и всему, что умеет зависнуть, место в [`Tools`].
#[derive(Clone)]
pub struct Memory {
    /// Какие модели бывают и какие уже здесь.
    pub models: KnownModels,
    pub heard: Heard,
    pub attention: Attention,
    /// Что известно тем, кто готовит и проверяет заранее.
    pub ahead: KnownAhead,
    /// Службы о файлах, звуке и речи.
    pub media: MediaMemory,
    /// Что найдено на картинке и как идут маски.
    pub objects: ObjectMemory,
    pub afresh: Afresh,
}

impl Tools {
    /// Та же самая память, что и у них.
    pub(super) fn memory(&self) -> Memory {
        Memory {
            models: self.models.known().clone(),
            heard: self.heard.clone(),
            attention: self.attention.clone(),
            media: self.media.memory.clone(),
            objects: self.objects.memory().clone(),
            afresh: self.afresh.clone(),
            ahead: self.ahead.known.clone(),
        }
    }
}

impl Memory {
    /// Всё, что дальше спросят или напишут, — об этом проекте: запомненное о прежнем забывают, и о нём отвечают как о только что открытом. Зовут чтение службы,
    /// работа и поток служб, каждый раньше своего дела. Назад счёт не идёт: опоздавший со своим прежним проектом не меняет ничего. Память, у которой ответ и так
    /// назван проектом ([`Heard`], маски, пути поиска, список ввоза), сюда не входит.
    pub(super) fn opens(&self, project: ProjectTurn) {
        self.ahead.opens(project);
        self.media.opens(project);
        self.objects.opens(project);
    }
}

/// Настройки, по которым службы работают. Файл настроек стоит выше служб: он о них знает, а они о нём нет. Поэтому набор здесь свой, а заполняет его хозяин
/// настроек, `WorkspaceSettings::of_works`. Понадобилось службе новое — новое поле здесь и строка там.
///
/// Это снимок. Его берут в миг просьбы, и работа до конца считает по нему, сколько бы ни простояла в очереди: сменили настройку — новая просьба уже по новой.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// Сколько рука должна быть спокойна, прежде чем готовить впрок.
    pub calm: Duration,
    /// Как улучшают кадры файлов.
    pub looks: FootageLooks,
    /// Каким файлам и как делать лёгкие копии.
    pub proxies: ProxyRules,
    /// Готовить ли кадры, пока о них не просили, и чем писать.
    pub ahead: AheadRules,
    /// Сколько ждать папку с физикой рядом с проектом, пока она занята другим окном.
    pub physics_folder_wait: Duration,
    /// Файлы, звук и речь.
    pub media: ChosenForMedia,
    /// Как искать и вырезать предметы.
    pub objects: ObjectChoices,
}

/// Читает их, какими они стали к этому мигу. У окна и у службы без окна они одни и те же. Самим службам его не дают: в `make` настройки читать поздно.
#[derive(Clone)]
pub struct Choices(Arc<dyn Fn() -> Chosen + Send + Sync>);

impl Choices {
    pub fn of(read: impl Fn() -> Chosen + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }

    pub fn now(&self) -> Chosen {
        (self.0)()
    }
}

/// Служба помнит, за что бралась сама и чем это кончилось. Здесь ей говорят забыть: кеш очистили, и готового больше нет, или человек просит попробовать снова.
#[derive(Clone, Default)]
pub struct Afresh(Arc<Mutex<Told>>);

#[derive(Default)]
struct Told {
    all: u64,
    each: HashMap<String, u64>,
    waker: Option<Waker>,
}

impl Afresh {
    fn told(&self) -> MutexGuard<'_, Told> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Всем службам: готовое пропало с диска.
    pub fn all(&self) {
        let mut told = self.told();
        told.all += 1;
        told.waker.iter().for_each(Waker::wake);
    }

    /// Одной, по имени её действия.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится очистке одного вида кеша")
    )]
    pub fn service(&self, action: &str) {
        let mut told = self.told();
        *told.each.entry(action.to_owned()).or_default() += 1;
        told.waker.iter().for_each(Waker::wake);
    }

    /// Спросить службы ещё раз, ничего не забывая: у них самих появились новости или дело стало другим.
    pub fn ask_again(&self) {
        self.told().waker.iter().for_each(Waker::wake);
    }

    /// Сколько раз это говорили такой службе.
    pub(super) fn told_to(&self, action: &str) -> u64 {
        let told = self.told();
        told.all + told.each.get(action).copied().unwrap_or(0)
    }

    pub(super) fn wakes(&self, waker: Waker) {
        self.told().waker = Some(waker);
    }
}

/// Что программа уже услышала в файлах открытого проекта: слушать их второй раз долго. Делятся этим окно, которое слушает ради формы волны, и
/// работы со звуком.
#[derive(Clone, Default)]
pub struct Heard(Arc<Mutex<(OfProject, Hearing)>>);

impl Heard {
    /// Известное об этом проекте. В другом номера файлов свои, и прежнее к ним не относится.
    pub fn in_project(&self, project: ProjectTurn) -> Hearing {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (about, hearing) = &*known;
        if about.is(project) {
            hearing.clone()
        } else {
            Hearing::default()
        }
    }

    pub fn learn(&self, project: ProjectTurn, hearing: &Hearing) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (about, learnt) = &mut *known;
        match about.turn_to(project) {
            // Работа о прежнем проекте кончилась уже при новом.
            Turned::Late => return,
            Turned::Newer => *learnt = Hearing::default(),
            Turned::First | Turned::Same => {}
        }
        learnt.join(hearing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Project,
        time::Time,
    };
    use crate::{session::works::of_project::two_turns, test_support::DirectEdits as _};

    /// Работа прежнего проекта, кончившаяся уже при новом, услышанного в новом не стирает.
    #[test]
    fn a_late_hearing_of_the_former_project_keeps_the_new_one() {
        let (former, newer) = two_turns();
        let mut film = Project::new(Default::default());
        let streams = MediaStreams::only(MediaKind::Audio);
        let spec = MediaSourceSpec::new("voice", streams, Time::from_ticks(9));
        let media = film.add_source(spec.with_path("/tmp/voice.wav")).unwrap();
        let content = film.media_source(media).unwrap().content_key();
        let mut hearing = Hearing::default();
        hearing.learn(content, &Default::default());
        let heard = Heard::default();
        heard.learn(newer, &hearing);
        heard.learn(former, &Hearing::default());
        assert!(heard.in_project(newer).knows(content));
        assert!(!heard.in_project(former).knows(content));
    }
}
