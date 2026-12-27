//! Список тестов, которые на машине CI не проверяются, и почему. Его читает только профиль `ci-linux`:
//! на настоящей машине любое падение — ошибка.

use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet};

pub const LIST: &str = "tests/architecture/ci-unverified.txt";
/// Окончание строки, которая говорит обо всех тестах пакета или модуля.
const EVERYTHING: &str = "::*";

/// Почему тесту позволено не пройти в CI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Нужен видеоблок: VAAPI и общая с ним видеопамять. Обязан падать.
    VideoBlock,
    /// Результат расходится на программной видеокарте (эталонные картинки, точность). Обязан падать.
    SoftwareCard,
    /// Нужно звуковое устройство, а у машины CI его нет. Обязан падать.
    SoundDevice,
    /// Без видеоблока исход случаен: ни проход, ни падение ничего не доказывают.
    Chance,
    /// Не успевает, когда машина занята. Не прощается: перезапускается один, после всех, и обязан пройти.
    Load,
}

impl Kind {
    const NAMES: [(&str, Self); 5] = [
        ("видеоблок", Self::VideoBlock),
        ("программная-карта", Self::SoftwareCard),
        ("звук", Self::SoundDevice),
        ("случайность", Self::Chance),
        ("нагрузка", Self::Load),
    ];

    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(_, kind)| *kind == self)
            .map_or("", |(name, _)| name)
    }

    /// Падение такого теста не роняет прогон.
    pub fn is_forgiven(self) -> bool {
        self != Self::Load
    }

    /// Прошедший тест значит, что строка списка устарела.
    fn must_fail(self) -> bool {
        matches!(
            self,
            Self::VideoBlock | Self::SoftwareCard | Self::SoundDevice
        )
    }
}

/// Записи списка по полному имени `пакет::тест`.
#[derive(Debug, Default)]
pub struct Unverified(BTreeMap<String, Kind>);

impl Unverified {
    pub fn parse(text: &str) -> Result<Self> {
        let mut entries = BTreeMap::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split(" | ").map(str::trim).collect();
            let [test, kind, reason] = fields.as_slice() else {
                bail!("{LIST}: нужно `тест | вид | причина`: {line}");
            };
            let Some((_, kind)) = Kind::NAMES.iter().find(|(name, _)| name == kind) else {
                let known: Vec<&str> = Kind::NAMES.iter().map(|(name, _)| *name).collect();
                bail!(
                    "{LIST}: неизвестный вид, бывают {}: {line}",
                    known.join(", ")
                );
            };
            if reason.is_empty() {
                bail!("{LIST}: пустая причина: {line}");
            }
            // Простить всё сразу нельзя, можно только перезапустить тесты по одному.
            if test.ends_with(EVERYTHING) && *kind != Kind::Load {
                bail!("{LIST}: пакет или модуль целиком бывает только с видом «нагрузка»: {line}");
            }
            if entries.insert((*test).to_owned(), *kind).is_some() {
                bail!("{LIST}: тест записан дважды: {line}");
            }
        }
        Ok(Self(entries))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Своя строка теста важнее строки его модуля, а та — строки пакета.
    pub fn kind(&self, test: &str) -> Option<Kind> {
        let around = test
            .rmatch_indices("::")
            .filter_map(|(end, _)| self.0.get(&format!("{}{EVERYTHING}", &test[..end])));
        self.0.get(test).into_iter().chain(around).next().copied()
    }

    /// Тесты, чей исход ничего не доказывает: они не проверены, даже когда прошли.
    pub fn unproven(&self) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(|(_, kind)| **kind == Kind::Chance)
            .map(|(test, _)| test.as_str())
    }

    /// Строки, которые перестали быть правдой: обязанный падать тест не упал или теста больше нет.
    pub fn stale(&self, failed: &BTreeSet<String>, known: &BTreeSet<String>) -> Vec<String> {
        self.0
            .iter()
            .filter_map(|(test, kind)| {
                let is_known = match test.strip_suffix('*') {
                    Some(package) => known.iter().any(|name| name.starts_with(package)),
                    None => known.contains(test),
                };
                if !is_known {
                    Some(format!("{LIST}: теста {test} нет — удалите строку"))
                } else if kind.must_fail() && !failed.contains(test) {
                    Some(format!("{LIST}: тест {test} прошёл — удалите строку"))
                } else {
                    None
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_line_without_a_known_kind_or_reason_is_refused() {
        for line in [
            "a::b | почему",
            "a::b | видео | почему",
            "a::b | видеоблок | ",
            "a::b | нагрузка | раз\na::b | видеоблок | два",
        ] {
            assert!(Unverified::parse(line).is_err(), "{line}");
        }
        let list = Unverified::parse("# список\n\na::b | нагрузка | долго").unwrap();
        assert_eq!(list.kind("a::b"), Some(Kind::Load));
    }

    #[test]
    fn a_whole_package_may_be_tried_again_but_never_forgiven() {
        let list = "slow::* | нагрузка | долго\nslow::c::d | видеоблок | нет карты";
        let list = Unverified::parse(list).unwrap();
        assert_eq!(list.kind("slow::a"), Some(Kind::Load));
        assert_eq!(
            list.kind("slow::c::d"),
            Some(Kind::VideoBlock),
            "своя строка важнее"
        );
        assert_eq!(list.kind("slower::a"), None);
        assert!(Unverified::parse("slow::* | видеоблок | нет карты").is_err());
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let failed = names(&["slow::c::d"]);
        assert!(
            list.stale(&failed, &names(&["slow::a", "slow::c::d"]))
                .is_empty()
        );
        assert_eq!(list.stale(&failed, &names(&["slower::a"])).len(), 2);
    }

    #[test]
    fn a_module_is_named_without_its_neighbours() {
        let list = Unverified::parse("pack::sound::* | нагрузка | сроки").unwrap();
        assert_eq!(list.kind("pack::sound::deep::a"), Some(Kind::Load));
        assert_eq!(list.kind("pack::sound"), None, "тест с именем модуля");
        assert_eq!(list.kind("pack::sounds::a"), None);
        assert_eq!(list.kind("pack::a"), None);
        assert!(Unverified::parse("pack::sound::* | случайность | сроки").is_err());
    }
}
