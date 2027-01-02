//! Порты сессии: всё, что она просит у программы. Зовут их только вне замка.
use super::{files::AllowedFile, host::ProjectTurn, reads::Frozen};
use crate::{
    jobs::{JobOrder, JobSeries},
    leases::Offer,
    rights::{Files, RealPath, Warrant},
    time::Clock,
};
use document::model::{identity::IdentitySource, project::Place};
use operations::{Access, Content};
use protocol::{
    Capability, ClientId, Delivery, InputVersions, JobId, OperationId, Page, Refusal, RefusalCode,
    Right, Value, VariantId,
};
use std::{
    any::Any,
    sync::{Arc, atomic::AtomicBool},
};

/// Всё, что сессии даёт программа.
#[derive(Clone)]
pub struct Ports {
    pub clock: Arc<dyn Clock>,
    pub files: Arc<dyn Files>,
    pub identities: Arc<dyn IdentitySource>,
    pub actions: Arc<dyn Actions>,
    pub resources: Arc<dyn Resources>,
    pub readings: Arc<dyn Readings>,
}

/// Чужое ядру: что в нём, знает тот порт, который его снял.
pub type Remembered = Arc<dyn Any + Send + Sync>;

/// Кто просит, под каким ключом и до каких файлов его пустили.
#[derive(Clone, Debug)]
pub struct Asked {
    pub client: ClientId,
    pub operation: OperationId,
    /// При каком проекте действие разрешили. Делают его уже без замка, и к тому мигу мог открыться другой.
    pub project: ProjectTurn,
    /// Ветка, в которой проверены права: названная входом или та, которую показывает клиент. О другой действие знать не должно.
    /// У действия над всем проектом ([`ActsOn::Whole`]) это главная.
    pub variant: VariantId,
    /// Документ в миг просьбы: для него работу и заказали. Пока просьбу составляли, он мог уйти вперёд, но это уже перемена входа, а не новое
    /// начало. У просьбы об одной ветке здесь она одна, у просьбы обо всём проекте — все ветки, главная первой. Пусто, если просят не о работе
    /// или не о проекте.
    pub frozen: Vec<Frozen>,
    /// То, что порт запомнил о миге просьбы сам: [`Actions::remembered`].
    pub remembered: Option<Remembered>,
    pub files: Vec<AllowedFile>,
    /// Права, которые ядро выдало на это дело: на них держится и работа, если дело долгое.
    pub rights: Vec<Right>,
    /// Разрешение, на котором идёт это действие, заведённое при приёме просьбы. Его берёт тот, чьё дело переживёт ответ, и
    /// сверяет [`Host::lapse_of`](super::Host::lapse_of): отзыв гасит его насовсем. `None` — прав действие не требовало.
    pub warrant: Option<Warrant>,
    /// Сколько работ ядро возьмёт из одной просьбы: [`Self::admits_jobs`].
    pub jobs_at_most: usize,
}

impl Asked {
    /// Возьмут ли из этой просьбы столько работ. Спрашивают раньше, чем их составлять: отказ на сотне тысяч готовых заказов стоил бы их всех.
    pub fn admits_jobs(&self, jobs: usize) -> Result<(), Refusal> {
        JobSeries::check_length(jobs, self.jobs_at_most)
    }

    /// Выдало ли ядро это право на само дело. Спрашивать о нём в стороне нельзя: такой ответ ни отобранным правом, ни сроком
    /// дело не остановит.
    pub fn holds(&self, right: Right) -> bool {
        self.rights.contains(&right)
    }

    /// Куда на самом деле ведёт путь, который назвал клиент. Открывать и писать надо сюда: ссылку за это время могли
    /// перевести на другой файл. `None` — о таком файле действие в [`Actions::access`] не предупредило, и права на него нет.
    pub fn real(&self, sent: &str) -> Option<&RealPath> {
        let mut files = self.files.iter();
        Some(&files.find(|file| file.sent == sent)?.real)
    }
}

/// Чем закончилось действие.
#[derive(Clone, Debug, PartialEq)]
pub enum Acted {
    Done(Value),
    /// Дело долгое. Сессия заведёт работу и ответит её номером.
    Ordered(Box<JobOrder>),
    /// Дело из нескольких долгих. Заведут все или ни одной, а ответят номерами: `jobs`, в том же порядке.
    OrderedAll(Box<JobSeries>),
}

impl Acted {
    /// То же, но заменить они вправе только то, что было при первой просьбе: [`JobOrder::check_untouched`]. `first` — по работам, в том же порядке.
    pub(super) fn only_over(self, first: &[InputVersions]) -> Result<Self, Refusal> {
        let nothing = InputVersions::new();
        let own = |at: usize| first.get(at).unwrap_or(&nothing);
        match &self {
            Self::Done(_) => {}
            Self::Ordered(order) => order.check_untouched(own(0))?,
            Self::OrderedAll(series) => {
                for (at, job) in series.jobs.iter().enumerate() {
                    job.order.check_untouched(own(at))?;
                }
            }
        }
        Ok(self)
    }

    /// То же, но ни одной из этих работ не начинать раньше, чем кончатся `jobs`.
    pub(super) fn starting_after(mut self, jobs: &[JobId]) -> Self {
        match &mut self {
            Self::Done(_) => {}
            Self::Ordered(order) => order.after.extend(jobs),
            Self::OrderedAll(series) => {
                let orders = series.jobs.iter_mut();
                orders.for_each(|own| own.order.after.extend(jobs));
            }
        }
        self
    }
}

/// Действия вне документа: сохранить, открыть, вывести, показать, поменять настройку.
///
/// Зовут вне замка, поэтому действие вправе само обратиться к сессии: открыть проект, начать запись.
pub trait Actions: Send + Sync {
    /// Что программа умеет вообще. Список спрашивают один раз: он не меняется, а годится ли действие сейчас, говорит
    /// [`Self::ready`].
    fn list(&self) -> Vec<Capability>;

    /// Можно ли сделать это сейчас. Спрашивают и ради списка доступного, и перед самим действием, поэтому ответ у них один.
    /// Отказ с кодом, после которого повторяют, повтору не мешает.
    fn ready(&self, action: &str) -> Result<(), Refusal> {
        let _ = action;
        Ok(())
    }

    /// О какой ветке эта просьба, если вход её называет. Спрашивают только о том, что действует на одну
    /// ([`ActsOn::OneVariant`]). `None` — о той, которую клиент показывает. В ней ядро и проверит
    /// права, и её же отдаст действию: [`Asked::variant`]. Вход, который не разобрать, назовёт дальше [`Self::access`].
    fn variant_of(&self, action: &str, input: &Value) -> Option<VariantId> {
        let (_, _) = (action, input);
        None
    }

    /// Ветка этой просьбе ни к чему, хотя само действие бывает и об одной ([`ActsOn::OneVariant`]): вещь с личной полки у всех веток одна. Права
    /// тогда спрашивают без ограничения по веткам, иначе выданного на одну хватило бы на всё.
    fn is_beside_variants(&self, action: &str, input: &Value) -> bool {
        let (_, _) = (action, input);
        false
    }

    /// Держится ли эта просьба за открытый проект. Настройки программы — нет: смена проекта им не мешает, и `seen` у таких просьб не
    /// спрашивают. Поздний повтор такого действия обязан быть безвреден. Решает и вход: положить на полку можно и своё, и взятое из
    /// монтажа.
    fn is_about_project(&self, action: &str, input: &Value) -> bool {
        let (_, _) = (action, input);
        true
    }

    /// Что ещё, кроме документа, надо запомнить о миге просьбы: заказ составляют позже, и настройки к тому времени могли стать другими. Зовут сразу после снимка документа, в том
    /// числе из кадра окна, поэтому ничего небыстрого здесь быть не может. Вернётся оно в [`Asked::remembered`].
    fn remembered(&self, action: &str) -> Option<Remembered> {
        let _ = action;
        None
    }

    /// Файлы и права, которых требует именно этот вход, сверх названных в описании действия.
    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        let (_, _) = (action, input);
        Ok(Vec::new())
    }

    /// То же для названного клиента: право бывает нужно оттого, чьё это дело. Всё, без чего дело не вправе идти, называют здесь, и
    /// ядро держит на этом работу до конца.
    fn access_for(
        &self,
        client: ClientId,
        action: &str,
        input: &Value,
    ) -> Result<Vec<Access>, Refusal> {
        let _ = client;
        self.access(action, input)
    }

    /// Назовёт ли файлы сама работа, когда до них дойдёт: [`Host::enter_file`](super::Host::enter_file). Тогда при заказе диска не касаются, а
    /// право на файлы вообще сверяют и без пути.
    fn names_files_later(&self, action: &str) -> bool {
        let _ = action;
        false
    }

    /// Почему здесь нет действия, которое у редактора вообще бывает. В списке его нет, но «окна у этой программы нет» и «такого
    /// имени не бывает» — разные ответы. `None` — имя незнакомо.
    fn why_absent(&self, action: &str) -> Option<Refusal> {
        let _ = action;
        None
    }

    /// Права уже проверены. Под одним ключом действие зовут один раз. Файлы открывают по настоящим путям: [`Asked::real`].
    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal>;
}

/// Кадр, звук или буфер, который отдают на время.
pub struct Supply {
    pub offer: Offer,
    /// Сам ресурс. Когда аренда кончится, сессия его отпустит: память освобождает `Drop`. Отданное как `raw` или `encoded` —
    /// это [`LentBytes`]: иначе прочитать его нечем.
    pub resource: Arc<dyn Any + Send + Sync>,
}

/// Байты, которые клиент читает по кускам просьбой `fetch`. Куски смотрят в эту же память.
pub struct LentBytes(pub Arc<[u8]>);

/// Просьба, которую программа разобрала: цена уже известна, а делать ещё не начали. Место под результат ядро занимает раньше,
/// чем зовёт [`Self::make`], поэтому лишняя просьба не стоит ничего.
pub struct Prepared<'a> {
    pub(super) bytes: u64,
    pub(super) make: Make<'a>,
}

type Make<'a> = Box<dyn FnOnce(&Arc<AtomicBool>) -> Result<Supply, Refusal> + 'a>;

impl<'a> Prepared<'a> {
    /// `bytes` — сколько ресурс займёт самое большее; выйдет больше — его не отдадут. `make` делает его. Поднятый флаг говорит,
    /// что результата больше не ждут: клиент ушёл, лишился права или открыли другой проект. Смотреть на него стоит перед каждым
    /// дорогим шагом.
    pub fn new(
        bytes: u64,
        make: impl FnOnce(&Arc<AtomicBool>) -> Result<Supply, Refusal> + 'a,
    ) -> Self {
        Self {
            bytes,
            make: Box::new(make),
        }
    }
}

/// Какой ресурс просят и по какой версии документа его считать.
pub struct Wanted<'a> {
    pub client: ClientId,
    pub resource: &'a str,
    pub input: &'a Value,
    /// Монтаж, вид и формат, о которых речь.
    pub place: Place,
    /// Пути, которыми этому клиенту можно отдать. Готовить то, что до него не дойдёт, незачем.
    pub deliveries: &'a [Delivery],
    /// Подтверждённое на миг просьбы: правки, вышедшие позже, ресурса не касаются.
    pub frozen: Frozen,
}

/// Кадры, звук и буферы.
pub trait Resources: Send + Sync {
    /// Что программа отдаёт вообще. Как и у действий, список не меняется.
    fn list(&self) -> Vec<Capability> {
        Vec::new()
    }

    /// Можно ли попросить такое сейчас.
    fn ready(&self, resource: &str) -> Result<(), Refusal> {
        let _ = resource;
        Ok(())
    }

    /// Право, без которого такой ресурс не отдают.
    fn right(&self, resource: &str) -> Right {
        let _ = resource;
        Right::ReadFrames
    }

    /// Разбирает просьбу и называет её цену. Ничего дорогого здесь не делают: места под результат ещё нет.
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal>;
}

/// Чтение, на которое отвечает программа.
pub struct ReadingAsked<'a> {
    /// Кто просит. Часть ответа бывает закрыта от одних и открыта другим: о ней спрашивают у [`Host::lets`](super::Host::lets).
    pub client: ClientId,
    pub query: &'a str,
    /// Открыты ли этому клиенту тексты и названия. Скрытое ответ называет скрытым, а не отдаёт.
    pub content: Content,
    pub input: &'a Value,
    pub page: Option<&'a Page>,
    /// Документ на тот миг, когда проверили права. Ответ, которому он нужен, берут отсюда: версия в ответе — его.
    pub frozen: Frozen,
}

/// Страница такого чтения.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub items: Value,
    /// Откуда продолжать. `None` — это всё.
    pub next: Option<String>,
}

/// Чтения о том, чего в документе нет: журнал, происшествия, память, кеш. Просят их той же просьбой, что и чтения документа, но
/// места в монтаже и чужого состояния у них нет: адресуют их корню и подтверждённому.
pub trait Readings: Send + Sync {
    /// Список не меняется, как и у действий.
    fn list(&self) -> Vec<Capability>;

    fn ready(&self, query: &str) -> Result<(), Refusal> {
        let _ = query;
        Ok(())
    }

    /// Почему здесь нет чтения, которое у редактора вообще бывает: то же, что у действий.
    fn why_absent(&self, query: &str) -> Option<Refusal> {
        let _ = query;
        None
    }

    /// Права уже проверены.
    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal>;
}

/// Программа ничего этого не умеет. Клиент получает честный отказ, а не молчание.
#[derive(Clone, Copy, Debug, Default)]
pub struct NothingHere;

impl Actions for NothingHere {
    fn list(&self) -> Vec<Capability> {
        Vec::new()
    }

    fn perform(&self, _: &Asked, action: &str, _: &Value) -> Result<Acted, Refusal> {
        Err(not_available(crate::reasons::ACTION_NOT_AVAILABLE).with("action", action))
    }
}

impl Resources for NothingHere {
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let refusal = not_available(crate::reasons::RESOURCE_NOT_AVAILABLE);
        Err(refusal.with("resource", wanted.resource))
    }
}

impl Readings for NothingHere {
    fn list(&self) -> Vec<Capability> {
        Vec::new()
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        Err(Refusal::new(RefusalCode::UnknownOperation).with("got", asked.query))
    }
}

pub(super) fn not_available(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::Unavailable).because(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        jobs::{AS_NEW, Inputs, REPLACED, SPARED},
        reasons,
    };
    use protocol::Priority;
    use serde_json::json;

    fn order(versions: &[(&str, u64)]) -> JobOrder {
        let mut order = JobOrder::new("films.find", Priority::Interactive);
        let own = versions.iter();
        order.versions = own
            .map(|(name, print)| ((*name).to_owned(), *print))
            .collect();
        order
    }

    fn path(print: u64) -> JobOrder {
        order(&[(&format!("{REPLACED}path"), print), ("media:7", print)])
    }

    /// Повтор берут, пока он заменит то же, что и первая просьба. Остальные входы на то и повтор, чтобы быть другими. Чего он уже не заменяет, тому и не повредит, а появилось новое — оно сделано
    /// позже просьбы.
    #[test]
    fn a_repeat_replaces_only_what_the_first_would() {
        let first = vec![path(1).versions];
        let ordered = |order: JobOrder| Acted::Ordered(Box::new(order)).only_over(&first);
        assert!(ordered(order(&[("replaced/path", 1), ("media:7", 2)])).is_ok());
        assert!(ordered(order(&[("media:7", 2)])).is_ok());
        let fresh = [("replaced/path", 1), ("replaced/track:9", AS_NEW)];
        assert!(ordered(order(&fresh)).is_ok(), "нового никто не касался");
        for changed in [
            path(2),
            order(&[("replaced/path", 1), ("replaced/name", 5)]),
        ] {
            let refusal = ordered(changed).err().unwrap();
            assert_eq!(refusal.code, RefusalCode::Conflict);
            let reason = refusal.reason.as_deref();
            assert_eq!(reason, Some(reasons::JOB_TARGET_CHANGED));
            assert_ne!(refusal.details["changed"], json!([]));
        }
    }

    /// Первая оставила бы дорожку, какой она есть, а повтор уже ставит её громкость. Прежнюю он вправе заменить, а поставленную после просьбы — нет, даже если она как у новой дорожки. Сама перемена в
    /// том, чего работа не тронет, ей не мешает.
    #[test]
    fn what_the_first_would_leave_is_remembered_too() {
        let first = [order(&[(&format!("{SPARED}track:4"), 7)]).versions];
        let repeat = |print| {
            let repeat = order(&[("replaced/track:4", print)]);
            Acted::Ordered(Box::new(repeat)).only_over(&first)
        };
        assert!(repeat(7).is_ok());
        for since in [8, AS_NEW] {
            let refusal = repeat(since).err().unwrap();
            assert_eq!(refusal.details["changed"], json!(["track:4"]));
        }
        let ordered = order(&[("spared/track:4", 7), ("sound", 1)]);
        let now = |versions: &[(&str, u64)]| {
            let versions = &order(versions).versions;
            let project = None;
            Inputs::Now { versions, project }.are_still(&ordered)
        };
        assert!(now(&[("spared/track:4", 8), ("sound", 1)]));
        assert!(!now(&[("spared/track:4", 7), ("sound", 2)]));
        assert!(!now(&[("replaced/track:4", 7), ("sound", 1)]));
    }

    /// У заказа из нескольких работ спрос с каждой свой, и одной изменённой хватает, чтобы не взять его весь: берут все или ни одной.
    #[test]
    fn every_work_of_a_series_answers_for_its_own() {
        let first = vec![path(1).versions, path(2).versions];
        let series = |own: [u64; 2]| {
            let series = JobSeries::of(own.map(path));
            Acted::OrderedAll(Box::new(series)).only_over(&first)
        };
        assert!(series([1, 2]).is_ok());
        assert!(series([1, 3]).is_err());
        assert!(series([2, 1]).is_err(), "каждой — её место");
    }
}
