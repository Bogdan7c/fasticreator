//! Права коннектора словами, которыми выбирает человек: ступень, срок, папки, вывод. Хранятся при этом сами выдачи: то, что
//! ступенью не описать, остаётся как есть и зовётся «своё».
use protocol::{Decision, Grant, Right, Scope};

/// Сколько чужой программе позволено.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Пропуск есть, а прав нет.
    NoAccess,
    /// Видит проект.
    Watch,
    /// Правит с согласия владельца. Своих вариантов у проекта ещё нет, поэтому согласия спрашивают на каждую правку.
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
            Self::Suggest => "Asks you before every change.",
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
        }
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
        grants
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
        let allowed = |right| match named(right) {
            Some(_) => Allowed::Yes,
            None => Allowed::No,
        };
        let folders = named(Right::WriteFiles).map(|grant| grant.scope.folders.clone());
        let read = |level| Self {
            level,
            until: grants.first().and_then(|grant| grant.scope.until),
            folders: folders.clone().unwrap_or_default(),
            export: named(Right::Export).map_or(Decision::Deny, |grant| grant.decision),
            settings: match (named(Right::ReadSettings), named(Right::ChangeSettings)) {
                (_, Some(_)) => SettingsAccess::Change,
                (Some(_), None) => SettingsAccess::See,
                (None, None) => SettingsAccess::Closed,
            },
            shelves: allowed(Right::ChangeShelves),
            own_effects: allowed(Right::CompileShaders),
            models: allowed(Right::Network),
        };
        let mut levels = Level::ALL.into_iter().map(read);
        levels.find(|access| access.grants() == grants)
    }
}
