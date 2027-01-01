//! Файлы, которые называет просьба. Право сверяют по настоящему пути, и он же уходит дальше: в документ и исполнителю
//! действия. По присланному потом открыли бы файл, на который ссылку успели перевести.
use super::{
    Session,
    lock::shielded,
    package::{Case, Halt},
    state::{Ground, Inside, Site},
};
use crate::{
    clients::Link,
    jobs::JobRun,
    reasons,
    rights::{Deed, Need, Permit, RealPath},
    time::Now,
};
use operations::{Access, access_of, settle_files};
use protocol::{ClientId, Command, EditMode, OperationId, Refusal, RefusalCode, Right};
use std::path::Path;

/// Файл, на который клиент получил право.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllowedFile {
    pub right: Right,
    /// Как его назвал клиент.
    pub sent: String,
    /// Куда этот путь ведёт. Открывают только его.
    pub real: RealPath,
}

/// Права, которых требует просьба, когда пути уже раскрыты.
#[derive(Clone, Debug, Default)]
pub(super) struct Demands {
    pub needs: Vec<Need>,
    pub files: Vec<AllowedFile>,
    /// Файлы, до которых не дойти. Право на то место сверяют раньше, чем о беде скажут: иначе по виду отказа клиент узнал бы,
    /// что лежит там, куда ему нельзя.
    unreadable: Vec<(Need, Refusal)>,
}

/// Чего требуют команды.
pub(super) fn access_of_all(commands: &[Command]) -> Vec<Access> {
    let access = commands.iter();
    let access = access.flat_map(|command| access_of(&command.op, &command.input));
    let mut all: Vec<Access> = access.collect();
    all.sort();
    all.dedup();
    all
}

/// Просьбу не пустили.
pub(super) enum Barred {
    /// Нет права. Об этом ядро рассказало само.
    Told(Refusal),
    Untold(Refusal),
}

impl From<Refusal> for Barred {
    fn from(refusal: Refusal) -> Self {
        Self::Untold(refusal)
    }
}

impl From<Barred> for Refusal {
    fn from(barred: Barred) -> Self {
        match barred {
            Barred::Told(refusal) | Barred::Untold(refusal) => refusal,
        }
    }
}

impl<F> From<Barred> for Halt<F> {
    fn from(barred: Barred) -> Self {
        match barred {
            Barred::Told(refusal) => Self::Told(refusal),
            Barred::Untold(refusal) => refusal.into(),
        }
    }
}

impl Demands {
    /// Только эти права, без файлов.
    pub fn of(needs: Vec<Need>) -> Self {
        Self {
            needs,
            ..Self::default()
        }
    }

    /// Не нужно ничего, кроме того, что у клиента уже есть.
    pub fn is_empty(&self) -> bool {
        self.needs.is_empty() && self.unreadable.is_empty()
    }

    /// Ставит в команды настоящие пути вместо присланных.
    pub fn settle(&self, commands: &mut [Command]) {
        for command in commands {
            settle_files(&command.op, &mut command.input, &mut |sent| {
                let mut files = self.files.iter();
                let file = files.find(|file| file.sent == sent)?;
                file.real.as_path().to_str().map(str::to_owned)
            });
        }
    }

    /// Свой код собирает команды сам, и подставить в них путь некому. Поэтому настоящим он обязан быть сразу.
    pub fn check_real(&self) -> Result<(), Refusal> {
        let mut files = self.files.iter();
        let linked = files.find(|file| Path::new(&file.sent) != file.real.as_path());
        linked.map_or(Ok(()), |file| {
            Err(Refusal::new(RefusalCode::NotAllowedHere)
                .because(reasons::PATH_IS_LINK)
                .with("real", file.real.as_path().display().to_string()))
        })
    }
}

impl Inside {
    /// Отказывает тому, у кого нет права ни на одно место. Зовут раньше похода на диск, в документ и к программе.
    pub fn check_rights_at_all(
        &mut self,
        (link, ground): (Link, impl Into<Ground>),
        operation: Option<&OperationId>,
        rights: impl IntoIterator<Item = Right>,
        now: Now,
    ) -> Result<(), Barred> {
        let ground = ground.into();
        let needs = rights.into_iter().map(|right| ground.need(right));
        match self.hub.lacks(link, needs, now)? {
            Some((need, _)) => self.deny(link, &need, operation, now),
            None => Ok(()),
        }
    }

    /// Даёт всё, чего просьба требует, или ничего. Примерка прав не тратит.
    pub fn permit(
        &mut self,
        link: Link,
        demands: &Demands,
        asked: Purpose<'_>,
        mode: EditMode,
        now: Now,
    ) -> Result<Vec<Permit>, Barred> {
        if let Some((need, refusal)) = demands.unreadable.first() {
            // Нельзя — отказ в праве, велено спрашивать — вопрос владельцу. О беде говорят, только когда туда можно.
            let need = asked.name(need);
            let seen = self.hub.foresee_all(link, &[need], now);
            seen.map_err(Barred::Told)?;
            return Err(Barred::Untold(refusal.clone()));
        }
        let needs = demands.needs.iter();
        let needs: Vec<Need> = needs.map(|need| asked.name(need)).collect();
        let permits = match mode {
            EditMode::Apply => self.hub.authorize_all(link, &needs, now),
            EditMode::DryRun => self.hub.foresee_all(link, &needs, now).map(|()| Vec::new()),
        };
        permits.map_err(Barred::Told)
    }

    /// Отказ в праве составляет, публикует и записывает само ядро: здесь его только просят об этом.
    fn deny(
        &mut self,
        link: Link,
        need: &Need,
        operation: Option<&OperationId>,
        now: Now,
    ) -> Result<(), Barred> {
        let need = match operation {
            Some(operation) => need.clone().for_operation(operation.clone()),
            None => need.clone(),
        };
        let denied = self.hub.authorize(link, &need, now);
        denied.map(drop).map_err(Barred::Told)
    }
}

/// Как назвать то, ради чего спрашивают права: именем операции, если оно есть, и самим делом.
#[derive(Clone, Copy)]
pub(super) struct Purpose<'a> {
    pub operation: Option<&'a OperationId>,
    pub deed: &'a Deed,
}

impl<'a> Purpose<'a> {
    pub fn of(case: &'a Case) -> Self {
        Self {
            operation: Some(&case.operation),
            deed: &case.deed,
        }
    }

    fn name(self, need: &Need) -> Need {
        let need = need.clone().for_deed(self.deed);
        match self.operation {
            Some(operation) => need.for_operation(operation.clone()),
            None => need,
        }
    }
}

impl Session {
    /// Открыто ли это клиенту прямо сейчас. Владельца не спрашивают, прав не тратят, а до чего не дойти, то закрыто. Ветку здесь не
    /// называют, поэтому права, выданного на одну, мало.
    pub(super) fn lets(&self, client: ClientId, access: Access) -> bool {
        let Ok(demands) = self.demands_of(Ground::Whole, [access]) else {
            return false;
        };
        demands.unreadable.is_empty()
            && self.within(|inside, now| {
                let mut needs = demands.needs.iter();
                needs.all(|need| inside.hub.lets(client, need, now))
            })
    }

    /// Раскрывает пути: это поход на диск, поэтому делают его вне замка и только после
    /// [`check_rights_at_all`](Inside::check_rights_at_all).
    pub(super) fn demands_of(
        &self,
        ground: impl Into<Ground>,
        access: impl IntoIterator<Item = Access>,
    ) -> Result<Demands, Refusal> {
        let ground = ground.into();
        let mut demands = Demands::default();
        for Access { right, path } in access {
            // Файлы лежат на диске, а не в ветке.
            let need = match right {
                Right::ReadFiles | Right::WriteFiles => Need::new(right),
                _ if path.is_some() => Need::new(ground.need(right).right),
                _ => ground.need(right),
            };
            let right = need.right;
            let Some(sent) = path else {
                demands.needs.push(need);
                continue;
            };
            let files = &self.0.ports.files;
            let found = shielded(|| RealPath::find(files.as_ref(), sent.as_ref()))?;
            match found {
                Ok(real) => {
                    demands.needs.push(need.at(real.clone()));
                    demands.files.push(AllowedFile { right, sent, real });
                }
                Err(problem) => {
                    let place = problem.place().ok_or_else(|| problem.refusal())?;
                    let unreadable = (need.at(place), problem.refusal());
                    demands.unreadable.push(unreadable);
                }
            }
        }
        demands.needs.dedup();
        Ok(demands)
    }

    /// Файл, до которого дошла работа: куда ведёт путь и пускают ли туда заказчика. Работа держится теперь и на этом праве.
    pub(super) fn enter_file(
        &self,
        run: &JobRun,
        right: Right,
        path: &str,
    ) -> Result<RealPath, Refusal> {
        let access = Access {
            right,
            path: Some(path.to_owned()),
        };
        let demands = self.demands_of(Ground::Whole, [access])?;
        let deed = Deed::new(run.kind(), &path);
        let asked = Purpose {
            operation: None,
            deed: &deed,
        };
        self.within(|inside, now| {
            let expected = inside.hub.expected(run, now);
            let expected = expected.ok_or_else(|| Refusal::new(RefusalCode::Cancelled))?;
            // Работу самой программы никто ни в чём не ограничивал.
            if let Some(customer) = expected.customer {
                let link = inside.hub.link_of(customer.client)?;
                let permits = inside.permit(link, &demands, asked, EditMode::Apply, now)?;
                inside.hub.add_permits(run, permits);
            }
            Ok::<_, Barred>(())
        })?;
        let file = demands.files.into_iter().next();
        let file = file.ok_or_else(|| Refusal::new(RefusalCode::Failed))?;
        Ok(file.real)
    }

    /// Права правки: на неё саму и на всё, чего требуют команды.
    pub(super) fn demands_of_edit(
        &self,
        site: Site,
        access: Vec<Access>,
    ) -> Result<Demands, Refusal> {
        let mut demands = self.demands_of(site, access)?;
        // Путь, который не записать текстом, в документ не положить.
        for file in &demands.files {
            if file.real.as_path().to_str().is_none() {
                let refusal =
                    Refusal::new(RefusalCode::Forbidden).because(reasons::PATH_UNREADABLE);
                let need = Need::new(file.right).at(file.real.clone());
                demands.unreadable.push((need, refusal));
            }
        }
        demands.needs.retain(|need| *need != site.editing());
        demands.needs.insert(0, site.editing());
        Ok(demands)
    }
}
