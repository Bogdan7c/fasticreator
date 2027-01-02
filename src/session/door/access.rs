//! Права коннектора словами, которыми выбирает человек: ступень, срок, папки, вывод. Хранятся при этом сами выдачи: то, что
//! ступенью не описать, остаётся как есть и зовётся «своё».
use super::{DoorAction, RightChoice, connectors::Connector};
use protocol::{Decision, Grant, Right, Scope};

/// Права, которых не называет ни ступень, ни переключатели: их выдают по одному в полном списке.
const BEYOND_THE_STEPS: [Right; 5] = [
    Right::ReadSources,
    Right::ReadDeep,
    Right::Engineering,
    Right::Microphone,
    Right::RunPrograms,
];

/// Сколько чужой программе позволено.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Пропуск есть, а прав нет.
    NoAccess,
    /// Видит проект.
    Watch,
    /// Правит свой вариант сама, а чужое, слияние и запись — с согласия владельца.
    Suggest,
    /// Правит сама и сохраняет.
    Edit,
}

impl Level {
    pub const ALL: [Self; 4] = [Self::NoAccess, Self::Watch, Self::Suggest, Self::Edit];

    pub const fn title(self) -> &'static str {
        match self {
            Self::NoAccess => "No access",
            Self::Watch => "Watch",
            Self::Suggest => "Suggest",
            Self::Edit => "Edit",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::NoAccess => "Can connect, but sees nothing.",
            Self::Watch => "Sees the project. Changes nothing.",
            Self::Suggest => {
                "Changes a variant of its own. Asks you before touching yours, merging or saving."
            }
            Self::Edit => {
                "Changes and saves the project, points at things and plays it in the window."
            }
        }
    }
}

/// Что программе можно делать с настройками редактора. Закрытых владельцем это не открывает.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsAccess {
    /// Ни одна ступень настроек не открывает: их разрешают отдельно.
    #[default]
    Closed,
    See,
    /// Кто меняет, тот и видит.
    Change,
}

impl SettingsAccess {
    pub fn sees(self) -> bool {
        self != Self::Closed
    }

    pub fn changes(self) -> bool {
        self == Self::Change
    }

    const fn rights(self) -> &'static [Right] {
        match self {
            Self::Closed => &[],
            Self::See => &[Right::ReadSettings],
            Self::Change => &[Right::ReadSettings, Right::ChangeSettings],
        }
    }
}

/// Разрешено ли то, что ступени не открывают: такое разрешают отдельно и каждое само по себе.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Allowed {
    #[default]
    No,
    Yes,
}

impl Allowed {
    pub fn is_yes(self) -> bool {
        self == Self::Yes
    }

    #[must_use]
    pub const fn reversed(self) -> Self {
        match self {
            Self::No => Self::Yes,
            Self::Yes => Self::No,
        }
    }
}

/// Выбор человека.
#[derive(Debug, Clone, PartialEq)]
pub struct Access {
    pub level: Level,
    /// Секунды от начала 1970 года, после которых прав нет.
    pub until: Option<u64>,
    /// Папки, где можно читать и писать файлы. Пусто — нигде.
    pub folders: Vec<String>,
    /// Можно ли выводить видео.
    pub export: Decision,
    pub settings: SettingsAccess,
    /// Менять личные полки: наборы, плавности, стили, шаблоны. Лежат они не в проекте, а у человека, и отмены у них нет, поэтому право
    /// править проект сюда не распространяется. Видно полки и так, вместе с содержимым проекта.
    pub shelves: Allowed,
    /// Приносить свои эффекты: их код собирает и исполняет видеокарта.
    pub own_effects: Allowed,
    /// Скачивать модели нейросетей: редактор выходит за ними в сеть и занимает место на диске.
    pub models: Allowed,
    /// Выданное по одному сверх ступени. Переживает перемену срока и переключателей, а выбор другой ступени его снимает.
    pub extra: Vec<Grant>,
}

impl Access {
    /// Ступень с обычными подробностями.
    pub fn usual(level: Level) -> Self {
        Self {
            level,
            until: None,
            folders: Vec::new(),
            export: match level {
                Level::NoAccess | Level::Watch => Decision::Deny,
                Level::Suggest | Level::Edit => Decision::Ask,
            },
            settings: SettingsAccess::Closed,
            shelves: Allowed::No,
            own_effects: Allowed::No,
            models: Allowed::No,
            extra: Vec::new(),
        }
    }

    /// Есть ли у права свой переключатель рядом со ступенью. Остальные приходят вместе со ступенью или с папками, и называет
    /// их выбор не по отдельности.
    pub fn has_own_switch(right: Right) -> bool {
        let switched = matches!(
            right,
            Right::Export
                | Right::ReadSettings
                | Right::ChangeSettings
                | Right::ChangeShelves
                | Right::CompileShaders
                | Right::Network
        );
        switched || BEYOND_THE_STEPS.contains(&right)
    }

    /// Сколько прав выдано сверх обычного для этой ступени, какой бы строкой карточки их ни дали: переключателем, папкой или по одному.
    pub fn beyond_the_step(&self) -> usize {
        let allowed = |access: &Self| -> Vec<Right> {
            let grants = access.grants().into_iter();
            let allowed = grants.filter(|grant| grant.decision == Decision::Allow);
            allowed.map(|grant| grant.right).collect()
        };
        let usual = allowed(&Self::usual(self.level));
        let own = allowed(self);
        let beyond = Right::ALL.iter();
        beyond
            .filter(|right| own.contains(right) && !usual.contains(right))
            .count()
    }

    /// Выдачи ядру. Не названное не разрешено.
    pub fn grants(&self) -> Vec<Grant> {
        use Decision::{Allow, Ask};
        const SEES: [(Right, Decision); 5] = [
            (Right::ReadProject, Allow),
            (Right::ReadContent, Allow),
            (Right::ReadFrames, Allow),
            (Right::ReadSound, Allow),
            (Right::ReadTelemetry, Allow),
        ];
        const SUGGESTS: [(Right, Decision); 4] = [
            (Right::EditOwnVariant, Allow),
            (Right::EditDirectly, Ask),
            (Right::Merge, Ask),
            (Right::SaveProject, Ask),
        ];
        const EDITS: [(Right, Decision); 5] = [
            (Right::EditOwnVariant, Allow),
            (Right::EditDirectly, Allow),
            (Right::Merge, Allow),
            (Right::SaveProject, Allow),
            (Right::ControlPlayback, Allow),
        ];
        let named: Vec<(Right, Decision)> = match self.level {
            Level::NoAccess => return Vec::new(),
            Level::Watch => SEES.to_vec(),
            Level::Suggest => [&SEES[..], &SUGGESTS].concat(),
            Level::Edit => [&SEES[..], &EDITS].concat(),
        };
        let mut grants: Vec<Grant> = named
            .into_iter()
            .map(|(right, decision)| self.grant(right, decision, &[]))
            .collect();
        if self.export != Decision::Deny {
            grants.push(self.grant(Right::Export, self.export, &[]));
        }
        // Пустой список папок значил бы «где угодно», поэтому без папок этих прав нет вовсе.
        if !self.folders.is_empty() {
            grants.push(self.grant(Right::ReadFiles, Allow, &self.folders));
            grants.push(self.grant(Right::WriteFiles, Allow, &self.folders));
        }
        let settings = self.settings.rights().iter();
        grants.extend(settings.map(|right| self.grant(*right, Allow, &[])));
        for (allowed, right) in [
            (self.shelves, Right::ChangeShelves),
            (self.own_effects, Right::CompileShaders),
            (self.models, Right::Network),
        ] {
            if allowed.is_yes() {
                grants.push(self.grant(right, Allow, &[]));
            }
        }
        grants.extend(self.extra.iter().map(|extra| {
            let mut extra = extra.clone();
            extra.scope.until = self.until;
            extra
        }));
        grants
    }

    /// Что записать после того, как человек тронул первый уровень карточки. `before` — что она показывала, `former` — свои выдачи
    /// коннектора. Прямое «нет» выводу видео снимает только переключатель самого вывода: «спрашивать», подставленное выбором
    /// ступени, его не трогает.
    pub fn grants_over(&self, before: Option<&Self>, former: &[Grant]) -> Vec<Grant> {
        let is_switched =
            before.is_some_and(|own| own.level == self.level && own.export != self.export);
        let is_denied = if is_switched {
            self.export == Decision::Deny
        } else {
            former
                .iter()
                .any(|grant| grant.right == Right::Export && grant.decision == Decision::Deny)
        };
        let mut grants = self.grants();
        // Держится и при «No access»: выбор ступени заменяет прежние строки, а это «нет» снимает только сам вывод.
        if is_denied {
            grants.retain(|grant| grant.right != Right::Export);
            // Срок коннектора на запрет не распространяется: истёкшее «нет» перестало бы быть запретом.
            grants.push(Grant {
                right: Right::Export,
                decision: Decision::Deny,
                scope: Scope::default(),
            });
        }
        grants
    }

    /// Что показывает карточка, когда человек выбрал ступень `level`. Ступень заменяет всё, что ниже неё: настройки, заготовки, свои эффекты, сети и выданное сверх — в её исходное. Срок и папки
    /// человек выбрал сам, их берут с программы, и более ранний срок строк не продлевают.
    pub fn stepped(before: Option<&Self>, level: Level, connector: &Connector) -> Self {
        let until = [before.and_then(|own| own.until), connector.until];
        Self {
            until: until.into_iter().flatten().min(),
            folders: connector.folders.clone(),
            ..Self::usual(level)
        }
    }

    /// Чего карточка просит, когда человек тронул её первый уровень: было `before` (`None` — права по-своему), стало `self`.
    /// Ступень заменяет все выдачи, а ручка под нею называет только свои права — остального она не пересобирает.
    pub fn page_edits(&self, before: Option<&Self>, connector: &Connector) -> Vec<DoorAction> {
        let stays = before.filter(|own| own.level == self.level);
        let Some(before) = stays else {
            return vec![DoorAction::ChooseStep {
                connector: connector.id.clone(),
                level: self.level,
            }];
        };
        let choices = self.turned(before);
        if choices.is_empty() {
            return Vec::new();
        }
        // Один щелчок — одна запись: права, названные им вместе, не расходятся.
        vec![DoorAction::SetRights {
            connector: connector.id.clone(),
            choices,
        }]
    }

    /// Что тронутые ручки говорят о своих правах.
    fn turned(&self, before: &Self) -> Vec<(Right, RightChoice)> {
        let choice = |allowed: bool| match allowed {
            true => RightChoice::Allow,
            false => RightChoice::Usual,
        };
        let mut turned = Vec::new();
        if self.export != before.export {
            let said = match self.export {
                Decision::Allow => RightChoice::Allow,
                Decision::Ask => RightChoice::Ask,
                Decision::Deny => RightChoice::Deny,
            };
            turned.push((Right::Export, said));
        }
        let (was, now) = (before.settings, self.settings);
        if was.sees() != now.sees() {
            turned.push((Right::ReadSettings, choice(now.sees())));
        }
        if was.changes() != now.changes() {
            turned.push((Right::ChangeSettings, choice(now.changes())));
        }
        for (was, now, right) in [
            (before.shelves, self.shelves, Right::ChangeShelves),
            (before.own_effects, self.own_effects, Right::CompileShaders),
            (before.models, self.models, Right::Network),
        ] {
            if was != now {
                turned.push((right, choice(now.is_yes())));
            }
        }
        turned
    }

    /// Те же выдачи и ещё эти права. Ступени такой нет, и окно назовёт её «своей».
    pub fn grants_with(&self, more: impl IntoIterator<Item = Right>) -> Vec<Grant> {
        let more = more.into_iter();
        let more = more.map(|right| self.grant(right, Decision::Allow, &[]));
        self.grants().into_iter().chain(more).collect()
    }

    fn grant(&self, right: Right, decision: Decision, folders: &[String]) -> Grant {
        Grant {
            right,
            decision,
            scope: Scope {
                folders: folders.to_vec(),
                until: self.until,
                ..Scope::default()
            },
        }
    }

    /// Узнаёт выбор человека по выдачам. `None` — права составлены по-своему.
    pub fn read(grants: &[Grant]) -> Option<Self> {
        let named = |right| grants.iter().find(|grant| grant.right == right);
        // Прямой запрет переключателя не включает.
        let given = |right| named(right).filter(|grant| grant.decision != Decision::Deny);
        let allowed = |right| match given(right) {
            Some(_) => Allowed::Yes,
            None => Allowed::No,
        };
        let folders = named(Right::WriteFiles).map(|grant| grant.scope.folders.clone());
        let is_beyond = |grant: &&Grant| {
            BEYOND_THE_STEPS.contains(&grant.right) && grant.decision != Decision::Deny
        };
        let extra: Vec<Grant> = grants.iter().filter(is_beyond).cloned().collect();
        let read = |level| Self {
            level,
            until: grants.first().and_then(|grant| grant.scope.until),
            folders: folders.clone().unwrap_or_default(),
            export: named(Right::Export).map_or(Decision::Deny, |grant| grant.decision),
            settings: match (given(Right::ReadSettings), given(Right::ChangeSettings)) {
                (_, Some(_)) => SettingsAccess::Change,
                (Some(_), None) => SettingsAccess::See,
                (None, None) => SettingsAccess::Closed,
            },
            shelves: allowed(Right::ChangeShelves),
            own_effects: allowed(Right::CompileShaders),
            models: allowed(Right::Network),
            extra: extra.clone(),
        };
        let wanted = compared(grants);
        let mut levels = Level::ALL.into_iter().map(read);
        levels.find(|access| compared(&access.grants()) == wanted)
    }
}

/// Выдачи в виде, в котором их сравнивают со ступенью: по порядку прав и без запретов на то, о чём больше ничего не
/// сказано, — без выдачи этого права и так нет. Запрет рядом с разрешением того же права остаётся: он что-то закрывает.
fn compared(grants: &[Grant]) -> Vec<Grant> {
    let says_nothing = |grant: &Grant| {
        let mut same = grants.iter().filter(|other| other.right == grant.right);
        same.all(|other| other.decision == Decision::Deny)
    };
    let mut compared: Vec<Grant> = grants
        .iter()
        .filter(|grant| !says_nothing(grant))
        .cloned()
        .collect();
    compared.sort_by_key(|grant| grant.right);
    compared
}
