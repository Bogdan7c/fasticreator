//! Содержимое вкладок «Text», «Graphics», «Effects» и «Color».
//!
//! Здесь только перечень: что показать и под каким заголовком. Рисует его левая панель,
//! а применяет приложение.

use super::WorldPiece;
use crate::effect_library::{EffectLibrary, LutKey, OwnLut};
use crate::library::{AudioShelf, EffectShelf, LibraryTab, search::Facts};
use crate::model::chart::ChartKind;
use crate::model::effects::EffectCategory;
use crate::model::ids::CompoundId;
use crate::model::shape::ShapeKind;
use crate::model::simulation::ParticlePreset;
use crate::model::sound_nodes;
use crate::model::time::{TICKS_PER_SECOND, Time};
use crate::template_shelf::{ShelvedTemplate, TemplateKey};
use crate::title_styles::{StylePlace, TitleStyles};
use effect_catalog::{Effect, EffectTarget, Role, built_in};
use property::Id;
use std::{borrow::Cow, collections::BTreeSet, sync::Arc};

/// Длительность нового титра или субтитра.
pub const DEFAULT_TEXT_DURATION: Time = Time::from_ticks(3 * TICKS_PER_SECOND);
/// Длительность нового перехода. У коротких клипов она уменьшается до их длины.
pub const DEFAULT_TRANSITION_DURATION: Time = Time::from_ticks(TICKS_PER_SECOND);

/// Откуда плитки берут то, чего нет в самой программе.
#[derive(Clone, Copy)]
pub struct Shelves<'a> {
    pub styles: &'a TitleStyles,
    pub effects: &'a EffectLibrary,
    pub favorites: &'a BTreeSet<Id>,
    /// Графика из файлов, какая есть в проекте.
    pub drawings: &'a [ShelvedDrawing],
    /// Свои шаблоны, по алфавиту.
    pub templates: &'a [ShelvedTemplate],
    /// Что показать из эффектов.
    pub shelf: EffectShelf,
    /// Что показать на вкладке звука.
    pub audio: AudioShelf,
}

impl<'a> Shelves<'a> {
    pub(crate) fn template(self, key: TemplateKey) -> Option<&'a ShelvedTemplate> {
        self.templates.iter().find(|template| template.key == key)
    }
}

/// Графика из файла на полке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelvedDrawing {
    pub compound: CompoundId,
    pub name: String,
    /// Отпечаток файла: по нему находят картинку плитки.
    pub print: u64,
}

/// Одна плитка каталога.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CreativeEntry {
    Title,
    Subtitle,
    /// Титр в готовом или сохранённом стиле; имя стиля знает [`TitleStyles`].
    ///
    /// [`TitleStyles`]: crate::title_styles::TitleStyles
    TitleStyle(StylePlace),
    Shape(ShapeKind),
    /// Частицы из готового набора.
    Particles(Id),
    /// То, с чем сталкиваются и что толкает: сила, земля, стена.
    World(WorldPiece),
    /// Диаграмма по таблице проекта.
    Chart(ChartKind),
    /// Титр с бегущим числом.
    Counter,
    /// Инструмент: клип, который звучит сам.
    Instrument(Id),
    /// Графика из файла, которая лежит в проекте; имя знает [`Shelves::drawings`].
    Drawing(CompoundId),
    /// Свой шаблон; имя и содержимое знает [`Shelves::templates`].
    Template(TemplateKey),
    /// Сам эффект знает [`EffectLibrary`]; цель нужна, пока плитку несут над дорожками.
    Effect {
        id: Id,
        target: EffectTarget,
    },
    /// Таблица цвета: файл спрашивает приложение.
    LutFile,
    /// Таблица из папки пользователя.
    Lut(LutKey),
    /// Переход: такой же эффект каталога, но кладут его на склейку.
    Transition(Id),
}

impl CreativeEntry {
    pub fn effect(effect: &Effect) -> Self {
        match effect.role() {
            Role::Cut => Self::Transition(effect.id()),
            Role::Clip => Self::Effect {
                id: effect.id(),
                target: effect.target(),
            },
        }
    }

    /// Имя эффекта или перехода в каталоге.
    pub const fn effect_id(self) -> Option<Id> {
        match self {
            Self::Effect { id, .. } | Self::Transition(id) => Some(id),
            Self::Title
            | Self::Subtitle
            | Self::TitleStyle(_)
            | Self::Shape(_)
            | Self::Particles(_)
            | Self::World(_)
            | Self::Chart(_)
            | Self::Counter
            | Self::Instrument(_)
            | Self::Drawing(_)
            | Self::Template(_)
            | Self::LutFile
            | Self::Lut(_) => None,
        }
    }

    /// Что о плитке знает поиск.
    pub fn facts(self, shelves: Shelves<'_>) -> Facts<'_> {
        let named = Facts {
            name: self.label(shelves),
            ..Facts::default()
        };
        if let Self::Lut(key) = self {
            let lut = shelves.effects.luts().get(key);
            let words = lut.map(|lut| [Some(lut.name()), lut.pack()]);
            return Facts {
                keywords: words
                    .into_iter()
                    .flatten()
                    .flatten()
                    .chain(["LUT"])
                    .collect(),
                ..named
            };
        }
        if let Self::Particles(id) = self {
            let words = ParticlePreset::find(id).map_or("", ParticlePreset::words);
            return Facts {
                keywords: words.split(' ').chain(["particles"]).collect(),
                ..named
            };
        }
        if let Self::Instrument(id) = self {
            let about = sound_nodes::instrument(id.as_str()).map_or("", |node| node.about());
            return Facts {
                keywords: vec!["instrument", "synth", "music"],
                about,
                ..named
            };
        }
        if let Self::World(piece) = self {
            let kinds: &[&str] = match piece {
                WorldPiece::Matter(_) => &["matter", "liquid", "flow", "pour"],
                _ if piece.connects() => &["connect"],
                _ => &["force"],
            };
            return Facts {
                keywords: [&["physics"], kinds].concat(),
                ..named
            };
        }
        let Some(id) = self.effect_id() else {
            return named;
        };
        shelves.effects.effect(id).map_or(named.clone(), |effect| {
            let tags = effect.tags().iter().map(String::as_str);
            Facts {
                keywords: tags.chain([effect.category()]).collect(),
                about: effect.about(),
                ..named
            }
        })
    }

    /// Подпись плитки. Пустая — стиль или эффект уже удалили.
    pub fn label(self, shelves: Shelves<'_>) -> &str {
        match self {
            Self::Title => "Title",
            Self::Subtitle => "Subtitle",
            Self::TitleStyle(place) => shelves.styles.get(place).map_or("", |style| &style.name),
            Self::Shape(kind) => kind.label(),
            Self::Particles(id) => ParticlePreset::find(id).map_or("", ParticlePreset::name),
            Self::World(piece) => piece.label(),
            // Рядом лежит фигура «Line»: в поиске их было бы не различить.
            Self::Chart(ChartKind::Line) => "Line chart",
            Self::Chart(kind) => kind.label(),
            Self::Counter => "Counter",
            Self::Instrument(id) => {
                sound_nodes::instrument(id.as_str()).map_or("", |node| node.name())
            }
            Self::Drawing(id) => {
                let mut drawings = shelves.drawings.iter();
                let known = drawings.find(|drawing| drawing.compound == id);
                known.map_or("", |drawing| &drawing.name)
            }
            Self::Template(key) => shelves.template(key).map_or("", |it| &it.name),
            Self::Effect { id, .. } | Self::Transition(id) => {
                shelves.effects.effect(id).map_or("", |it| it.name())
            }
            Self::LutFile => "LUT file…",
            Self::Lut(key) => shelves.effects.luts().get(key).map_or("", OwnLut::label),
        }
    }
}

/// Чьи это плитки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupOwner {
    Program,
    /// Рисунки, которые ввёз человек.
    Drawings,
    /// Шаблоны, которые сохранил или принёс человек.
    Templates,
    /// Эффекты из папки пользователя.
    User,
    /// Таблицы цвета из папки пользователя: отдельные или один набор.
    Tables,
    /// Избранное: те же плитки ещё раз, для быстрого доступа.
    Favorites,
}

/// Плитки под общим заголовком.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreativeGroup {
    pub title: Cow<'static, str>,
    pub owner: GroupOwner,
    pub entries: Vec<CreativeEntry>,
}

/// Каталог вкладки. У вкладок с файлами проекта его нет: их рисуют карточки источников. У
/// субтитров вместо плиток кнопка и речь монтажа.
pub fn catalog(tab: LibraryTab, shelves: Shelves<'_>) -> Vec<CreativeGroup> {
    let group = |title: &'static str, entries| CreativeGroup {
        title: title.into(),
        owner: GroupOwner::Program,
        entries,
    };
    let own = |title: &'static str, category| CreativeGroup {
        title: title.into(),
        owner: GroupOwner::User,
        entries: own_effects(shelves.effects, category),
    };
    // Пустой раздел панель не показывает.
    let favorites = |categories: &[EffectCategory]| {
        let known = shelves.favorites.iter();
        let effects = known.filter_map(|id| shelves.effects.effect(*id));
        let shown = effects.filter(|effect| categories.contains(&EffectCategory::of(effect)));
        let entries = shown.map(|effect| CreativeEntry::effect(effect)).collect();
        CreativeGroup {
            title: "Favorites".into(),
            owner: GroupOwner::Favorites,
            entries,
        }
    };
    match tab {
        LibraryTab::Media | LibraryTab::Subtitles => Vec::new(),
        LibraryTab::Audio => match shelves.audio {
            AudioShelf::Files => Vec::new(),
            AudioShelf::Instruments => {
                let nodes = sound_nodes::offered_instruments();
                let instruments = nodes.map(|node| CreativeEntry::Instrument(node.id()));
                vec![group("Plays notes you draw", instruments.collect())]
            }
            AudioShelf::Effects => {
                let sound = EffectCategory::Sound;
                vec![favorites(&[sound]), group("Audio", effects_of(sound))]
            }
        },
        LibraryTab::Text => {
            let styled = shelves
                .styles
                .all()
                .map(|(place, _)| CreativeEntry::TitleStyle(place));
            let mut entries = vec![CreativeEntry::Title];
            entries.extend(styled);
            vec![group("Titles", entries)]
        }
        LibraryTab::Graphics => {
            let shapes = ShapeKind::ALL.map(CreativeEntry::Shape);
            let particles = ParticlePreset::all().iter();
            let particles = particles.map(|preset| CreativeEntry::Particles(preset.id()));
            let drawings = shelves.drawings.iter();
            let drawings = drawings.map(|drawing| CreativeEntry::Drawing(drawing.compound));
            let from_files = CreativeGroup {
                title: "From a file".into(),
                owner: GroupOwner::Drawings,
                entries: drawings.collect(),
            };
            // Столбцы — те же полосы стоймя: их выбирают в инспекторе, а здесь лишняя плитка мешала бы.
            let charts = [ChartKind::Bars, ChartKind::Line, ChartKind::Donut];
            let mut charts = charts.map(CreativeEntry::Chart).to_vec();
            charts.push(CreativeEntry::Counter);
            let templates = shelves.templates.iter();
            let templates = CreativeGroup {
                title: "My templates".into(),
                owner: GroupOwner::Templates,
                entries: templates
                    .map(|it| CreativeEntry::Template(it.key))
                    .collect(),
            };
            let mut groups = vec![
                from_files,
                group("Shapes", shapes.to_vec()),
                group("Charts", charts),
                group(
                    "Matter",
                    WorldPiece::MATTER.map(CreativeEntry::World).to_vec(),
                ),
                group(
                    "Forces",
                    WorldPiece::FORCES.map(CreativeEntry::World).to_vec(),
                ),
                group(
                    "Connect",
                    WorldPiece::CONNECT.map(CreativeEntry::World).to_vec(),
                ),
                group("Particles", particles.collect()),
            ];
            // Пока своих шаблонов нет, слова о них не отодвигают то, чем уже можно рисовать.
            if templates.entries.is_empty() {
                groups.push(templates);
            } else {
                groups.insert(0, templates);
            }
            groups
        }
        LibraryTab::Effects => {
            let (picture, cut, sound) = (
                EffectCategory::Effect,
                EffectCategory::Transition,
                EffectCategory::Sound,
            );
            let shelf = shelves.shelf;
            let parts = [picture, cut, sound].into_iter();
            let shown: Vec<_> = parts.filter(|part| shelf.holds(*part)).collect();
            let mut groups = vec![favorites(&shown)];
            for category in shown {
                groups.push(match category {
                    EffectCategory::Transition => group("Transitions", effects_of(category)),
                    EffectCategory::Sound => group("Audio", effects_of(category)),
                    _ => group("Video", effects_of(category)),
                });
                // Свой раздел на полке один: у него кнопка папки и список того, что не читается.
                match (shelf, category) {
                    (EffectShelf::All, EffectCategory::Effect) => {
                        let mut mine = own("My effects", picture);
                        mine.entries.extend(own_effects(shelves.effects, cut));
                        groups.push(mine);
                    }
                    (EffectShelf::Picture, _) => groups.push(own("My effects", category)),
                    (EffectShelf::Transitions, _) => groups.push(own("My transitions", category)),
                    _ => {}
                }
            }
            groups
        }
        LibraryTab::Color => {
            let mut entries = effects_of(EffectCategory::Color);
            entries.push(CreativeEntry::LutFile);
            let mut groups = vec![
                favorites(&[EffectCategory::Color]),
                group("Color", entries),
                own("My effects", EffectCategory::Color),
            ];
            groups.extend(own_tables(shelves.effects));
            groups
        }
    }
}

fn effects_of(category: EffectCategory) -> Vec<CreativeEntry> {
    // Узлы звука стоят первыми: зал и эхо кладут чаще, чем правят частоты.
    let nodes = sound_nodes::offered_effects();
    let built_in = built_in::effects().iter().chain(built_in::transitions());
    entries(nodes.chain(built_in), category)
}

fn own_effects(library: &EffectLibrary, category: EffectCategory) -> Vec<CreativeEntry> {
    let working = library.own().iter().filter_map(|own| own.effect());
    entries(working, category)
}

/// Отдельные таблицы и наборы, каждый под своим именем. Порядок знает сама библиотека.
fn own_tables(library: &EffectLibrary) -> Vec<CreativeGroup> {
    let packs = library.luts().all().chunk_by(|a, b| a.pack() == b.pack());
    let group = |tables: &[OwnLut]| CreativeGroup {
        title: match tables.first().and_then(OwnLut::pack) {
            Some(pack) => Cow::Owned(pack.to_owned()),
            None => Cow::Borrowed("My LUTs"),
        },
        owner: GroupOwner::Tables,
        entries: tables
            .iter()
            .map(|lut| CreativeEntry::Lut(lut.key()))
            .collect(),
    };
    packs.map(group).collect()
}

fn entries<'a>(
    effects: impl Iterator<Item = &'a Arc<Effect>>,
    category: EffectCategory,
) -> Vec<CreativeEntry> {
    effects
        .filter(|effect| EffectCategory::of(effect) == category)
        .map(|effect| CreativeEntry::effect(effect))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_effect_and_transition_is_reachable_from_the_library() {
        let (styles, effects, favorites) = Default::default();
        let shelves = Shelves {
            drawings: &[],
            templates: &[],
            styles: &styles,
            effects: &effects,
            favorites: &favorites,
            shelf: EffectShelf::default(),
            audio: AudioShelf::default(),
        };
        let shown: Vec<_> = LibraryTab::ALL
            .into_iter()
            .flat_map(|tab| catalog(tab, shelves))
            .flat_map(|group| group.entries)
            .collect();
        let nodes = sound_nodes::offered_effects();
        let built_in = built_in::effects().iter().chain(built_in::transitions());
        for effect in built_in.chain(nodes) {
            assert!(shown.contains(&CreativeEntry::effect(effect)), "{effect:?}");
        }
        let unique: std::collections::HashSet<_> = shown.iter().collect();
        assert_eq!(unique.len(), shown.len(), "плитка встречается один раз");
    }

    /// Полка меняет вкладку звука: инструменты и обработки — плитки, а файлы — карточки.
    #[test]
    fn the_audio_tab_offers_instruments_and_sound_effects() {
        let (styles, effects, favorites) = Default::default();
        let on = |audio| {
            let shelves = Shelves {
                drawings: &[],
                templates: &[],
                styles: &styles,
                effects: &effects,
                favorites: &favorites,
                shelf: EffectShelf::default(),
                audio,
            };
            let groups = catalog(LibraryTab::Audio, shelves).into_iter();
            let entries = groups.flat_map(|group| group.entries);
            let named = entries.map(|entry| entry.label(shelves).to_owned());
            named.collect::<Vec<_>>()
        };
        assert!(on(AudioShelf::Files).is_empty());
        assert_eq!(
            on(AudioShelf::Instruments),
            ["Pad", "Bell", "Bass", "Wind", "Drum", "Impact"]
        );
        assert_eq!(on(AudioShelf::Effects)[..2], ["Reverb", "Echo"]);
    }

    #[test]
    fn only_source_and_caption_tabs_have_no_catalogue() {
        let (styles, effects, favorites) = Default::default();
        let shelves = Shelves {
            drawings: &[],
            templates: &[],
            styles: &styles,
            effects: &effects,
            favorites: &favorites,
            shelf: EffectShelf::default(),
            audio: AudioShelf::default(),
        };
        for tab in LibraryTab::ALL {
            assert_eq!(
                catalog(tab, shelves).is_empty(),
                tab.shows_sources() || tab == LibraryTab::Subtitles,
                "{tab:?}"
            );
        }
    }
}
