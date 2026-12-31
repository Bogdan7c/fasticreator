//! Одна строка прав: что в ней сказано, где она действует и подходит ли она к просьбе.
use super::{Because, Files, FolderProblem, Names, Need, RealPath, Spending, need::names_a_place};
use protocol::{Decision, Grant, Right, VariantId};
use std::path::Path;

/// Откуда взялась строка: сказана о самой программе или пришла из роли.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Own,
    Role,
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    /// Как записал владелец. Где она действует на деле, говорят `folders`.
    pub grant: Grant,
    pub folders: Folders,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Folders {
    /// Местом не ограничена: право не о файлах, запрет без папок или полный набор владельца.
    Anywhere,
    Inside(Places),
    /// Разрешение или вопрос о файлах, у которых нет ни одной папки: не действует вовсе.
    Nowhere,
}

/// Прочитанные папки. Непрочитанная не пропадает молча: что ею прикрыто, неизвестно.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Places {
    /// Настоящий путь и то, как папку назвали: называют её обратно теми же словами.
    pub known: Vec<(RealPath, String)>,
    pub some_unreadable: bool,
}

/// Подходит ли строка к просьбе.
pub(super) enum Fit {
    Yes,
    /// Места в просьбе нет. Разрешению этого мало, запрету и вопросу достаточно.
    Unnamed,
    /// Папку строки не прочесть. Такое всегда «нельзя», и никакое разрешение его не поднимает.
    Unreadable,
    No(Because),
}

impl Places {
    fn read(
        files: &dyn Files,
        right: Right,
        folders: &[String],
        problems: &mut Vec<FolderProblem>,
    ) -> Self {
        let mut places = Self::default();
        for folder in folders {
            match RealPath::find(files, Path::new(folder)) {
                Ok(path) => places.known.push((path, folder.clone())),
                Err(problem) => {
                    places.some_unreadable = true;
                    let problem = FolderProblem {
                        right,
                        folder: folder.clone(),
                        problem,
                    };
                    // Несколько строк одного права о той же папке — одна беда.
                    if !problems.contains(&problem) {
                        problems.push(problem);
                    }
                }
            }
        }
        places
    }

    /// Общее у двух списков: из вложенных одна в другую остаётся внутренняя.
    fn within(&self, outer: &Self) -> Self {
        let mut known: Vec<(RealPath, String)> = Vec::new();
        for own in &self.known {
            for bound in &outer.known {
                let inner = if own.0.is_inside(&bound.0) {
                    own
                } else if bound.0.is_inside(&own.0) {
                    bound
                } else {
                    continue;
                };
                if !known.contains(inner) {
                    known.push(inner.clone());
                }
            }
        }
        Self {
            known,
            some_unreadable: self.some_unreadable || outer.some_unreadable,
        }
    }
}

impl Folders {
    /// Где строка действует на деле. `program` — папки программы: `None` — их не называли вовсе (права выдали напрямую),
    /// пустой список — папок у неё нет, и открывать файлы негде. Запрет программой не сужается.
    pub fn of(
        files: &dyn Files,
        grant: &Grant,
        program: Option<&[String]>,
        problems: &mut Vec<FolderProblem>,
    ) -> Self {
        let right = grant.right;
        let mut read = |folders: &[String]| Places::read(files, right, folders, problems);
        let of_grant = (!grant.scope.folders.is_empty()).then(|| read(&grant.scope.folders));
        if !names_a_place(right) || grant.decision == Decision::Deny {
            return of_grant.map_or(Self::Anywhere, Self::Inside);
        }
        match (of_grant, program) {
            (None, None) => Self::Nowhere,
            (_, Some([])) => Self::Nowhere,
            (None, Some(program)) => Self::Inside(read(program)),
            (Some(own), None) => Self::Inside(own),
            (Some(own), Some(program)) => Self::Inside(own.within(&read(program))),
        }
    }

    fn fit(&self, path: Option<&RealPath>) -> Fit {
        let places = match self {
            Self::Anywhere => return Fit::Yes,
            Self::Nowhere => return Fit::No(Because::NeedsFolder),
            Self::Inside(places) => places,
        };
        match path {
            None => Fit::Unnamed,
            Some(path) if places.known.iter().any(|own| path.is_inside(&own.0)) => Fit::Yes,
            Some(_) if places.some_unreadable => Fit::Unreadable,
            Some(_) => Fit::No(Because::OutsideFolders),
        }
    }

    /// Есть ли место, где действуют и эти, и те.
    pub fn overlap(&self, other: &Self) -> bool {
        let (ours, theirs) = match (self, other) {
            (Self::Nowhere, _) | (_, Self::Nowhere) => return false,
            (Self::Inside(ours), Self::Inside(theirs)) => (ours, theirs),
            _ => return true,
        };
        // Непрочитанная папка могла быть любой.
        let is_unclear = ours.some_unreadable || theirs.some_unreadable;
        let is_nested = |our: &(RealPath, String)| {
            let mut theirs = theirs.known.iter();
            theirs.any(|their| our.0.is_inside(&their.0) || their.0.is_inside(&our.0))
        };
        is_unclear || ours.known.iter().any(is_nested)
    }
}

impl Places {
    /// Лежит ли всё прочитанное из `inner` внутри этих папок.
    pub fn holds(&self, inner: &Self) -> bool {
        let mut inner = inner.known.iter();
        inner.all(|own| self.known.iter().any(|above| own.0.is_inside(&above.0)))
    }
}

impl Entry {
    pub fn is_expired(&self, unix_seconds: u64) -> bool {
        self.grant
            .scope
            .until
            .is_some_and(|until| unix_seconds >= until)
    }

    pub fn fit(&self, need: &Need, here: &Names, unix_seconds: u64, spent: &Spending) -> Fit {
        if self.is_expired(unix_seconds) {
            return Fit::No(Because::Expired);
        }
        let variant = self.fit_variant(need.variant, here);
        let folder = self.folders.fit(need.path.as_ref());
        match (variant, folder) {
            (Fit::No(why), _) | (_, Fit::No(why)) => Fit::No(why),
            // Раньше счёта: неизвестно, о том ли месте эта строка, и исчерпанный предел не должен открывать путь к нижним.
            (_, Fit::Unreadable) => Fit::Unreadable,
            // Запрет не заканчивается оттого, что кончились байты.
            _ if self.grant.decision != Decision::Deny && self.is_over_bytes(need.bytes, spent) => {
                Fit::No(Because::BytesSpent)
            }
            (Fit::Yes, Fit::Yes) => Fit::Yes,
            _ => Fit::Unnamed,
        }
    }

    fn fit_variant(&self, variant: Option<VariantId>, here: &Names) -> Fit {
        let named = &self.grant.scope.variants;
        match variant {
            _ if named.is_empty() => Fit::Yes,
            None if here.are_meant_somewhere_by(&self.grant) => Fit::Unnamed,
            None => Fit::No(Because::OtherProject),
            Some(variant) if here.are_meant_by(&self.grant, variant) => Fit::Yes,
            Some(variant) if named.contains(&variant) => Fit::No(Because::OtherProject),
            Some(_) => Fit::No(Because::OtherVariant),
        }
    }

    fn is_over_bytes(&self, bytes: u64, spent: &Spending) -> bool {
        self.bytes_left(spent).is_some_and(|left| bytes > left)
    }

    /// Сколько ещё можно отдать по этой строке. `None` — без предела.
    pub fn bytes_left(&self, spent: &Spending) -> Option<u64> {
        let most = self.grant.scope.most_bytes?;
        Some(most.saturating_sub(spent.by(self)))
    }

    /// Разрешение или вопрос, по которым отдавать больше нечего.
    pub fn is_used_up(&self, spent: &Spending) -> bool {
        self.grant.decision != Decision::Deny && self.bytes_left(spent) == Some(0)
    }

    /// Вопрос или запрет, часть папок которого не прочесть: мимо прочитанных он закрывает всё.
    pub fn closes_the_rest(&self) -> bool {
        let is_partly_unreadable =
            matches!(&self.folders, Folders::Inside(places) if places.some_unreadable);
        is_partly_unreadable && self.grant.decision != Decision::Allow
    }
}
