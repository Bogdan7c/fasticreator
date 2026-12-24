//! Лёгкие копии тяжёлых файлов: каким файлам они нужны, чего ещё нет и что делать следующим.
//!
//! Копиями пользуется один проигрыватель. Экспорт и кнопка Original о них не знают, поэтому
//! изменить готовый фильм копия не может. Саму работу ведёт [`super::cache_desk`].
use super::EditorApp;
use crate::{
    engine::{
        file_paces::{FileNote, FilePaces},
        frame_costs::Footage,
        shelves::proxy_shelf,
    },
    model::{ids::MediaId, media::MediaSource},
    state::proxies::{ProxiesView, ProxyProgress},
    workspace::{ProxyChoice, ProxySettings, ProxyWish},
};
use media_engine::{
    films::{FilmCoder, FilmRecipe},
    playback::PictureSources,
    proxies::{ProxyPart, ProxyShelf, UsedFootage, file_mark},
    time::{MediaRange, MediaTime},
    timeline::Timeline,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Работа, которую стол просит сделать.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ProxyJob {
    /// Узнать, с каким трудом разбирается файл.
    Weigh {
        source: PathBuf,
        from: MediaTime,
    },
    Make {
        part: ProxyPart,
        recipe: FilmRecipe,
    },
}

/// Что известно об одном монтаже при одних настройках.
#[derive(Default)]
struct Plan {
    /// Чего ещё нет и где в монтаже это видно.
    missing: Vec<(ProxyPart, MediaRange)>,
    /// Файлы, о которых ещё ничего не известно, и место, с которого их мерить.
    unknown: Vec<(PathBuf, MediaTime, MediaRange)>,
    ready: usize,
}

/// Из чего сделан план: пока это прежнее, считать его заново незачем.
#[derive(PartialEq)]
struct Basis {
    settings: ProxySettings,
    recipe: FilmRecipe,
    shelf_edition: u64,
    /// Растёт с каждым замером и каждой неудачей.
    news: u64,
}

pub(super) struct ProxyDesk {
    shelf: ProxyShelf,
    paces: FilePaces,
    montage: Option<Arc<Timeline>>,
    footage: Vec<UsedFootage>,
    plan: Plan,
    basis: Option<Basis>,
    news: u64,
    /// Что не вышло и как писали. Второй раз так же не пишем: итог был бы прежним.
    failed: HashSet<(ProxyPart, FilmRecipe)>,
    /// Файлы, которые не удалось и померить.
    unreadable: HashSet<PathBuf>,
}

impl ProxyDesk {
    pub(super) fn new(shelf: ProxyShelf, paces: FilePaces) -> Self {
        Self {
            shelf,
            paces,
            montage: None,
            footage: Vec::new(),
            plan: Plan::default(),
            basis: None,
            news: 0,
            failed: HashSet::new(),
            unreadable: HashSet::new(),
        }
    }

    /// Стол этой программы.
    pub(super) fn of_card(card: &str) -> Self {
        let scale = ProxySettings::default().scale();
        Self::new(proxy_shelf(scale), FilePaces::of_card(card))
    }

    pub(super) fn forget_project(&mut self) {
        self.montage = None;
        self.footage.clear();
        self.plan = Plan::default();
        self.basis = None;
    }

    /// Кеш почистили: и копии, и неудачи забываются.
    pub(super) fn look_at_disk(&mut self) {
        self.shelf.look_again();
        self.paces.forget();
        self.failed.clear();
        self.unreadable.clear();
        self.news += 1;
    }

    /// Следит за монтажом и настройками. `None` — на экране сейчас не документ.
    pub(super) fn follow(
        &mut self,
        montage: Option<&Arc<Timeline>>,
        settings: &ProxySettings,
        recipe: FilmRecipe,
    ) {
        if self.shelf.scale() != settings.scale() {
            self.shelf = self.shelf.at_scale(settings.scale());
        }
        if let Some(montage) = montage {
            let known = self.montage.as_ref();
            if known.is_none_or(|known| !Arc::ptr_eq(known, montage)) {
                self.montage = Some(montage.clone());
                self.footage = montage.footage();
                self.basis = None;
            }
        }
        let is_same = self.basis.as_ref().is_some_and(|basis| {
            basis.settings == *settings
                && basis.recipe == recipe
                && basis.shelf_edition == self.shelf.edition()
                && basis.news == self.news
        });
        if is_same {
            return;
        }
        self.plan = self.make_plan(settings, &recipe);
        self.basis = Some(Basis {
            settings: settings.clone(),
            recipe,
            shelf_edition: self.shelf.edition(),
            news: self.news,
        });
    }

    fn make_plan(&mut self, settings: &ProxySettings, recipe: &FilmRecipe) -> Plan {
        let mut plan = Plan::default();
        if !settings.in_use {
            return plan;
        }
        let heavy = match settings.files {
            ProxyChoice::Smart => heavy_files(&self.footage, settings, &mut self.paces),
            ProxyChoice::Everything | ProxyChoice::ByHand => HashSet::new(),
        };
        // Один файл бывает нарезан на сотни клипов: решают о нём один раз.
        let mut needs = BTreeMap::new();
        let mut seen = HashSet::new();
        for used in &self.footage {
            let need = *needs.entry(used.source.as_path()).or_insert_with(|| {
                let is_unreadable = self.unreadable.contains(&used.source);
                if is_unreadable {
                    return Need::Nothing;
                }
                need_of(&used.source, settings, &heavy, &mut self.paces)
            });
            match need {
                Need::Nothing => {}
                Need::Weigh => {
                    if plan.unknown.iter().all(|(file, ..)| *file != used.source) {
                        let place = (used.source.clone(), used.range.start, used.shown);
                        plan.unknown.push(place);
                    }
                }
                Need::Proxy => {
                    for part in ProxyPart::covering(&used.source, self.shelf.scale(), used.range) {
                        if !seen.insert(part.clone()) {
                            continue;
                        }
                        let attempt = (part, recipe.clone());
                        if self.shelf.has(&attempt.0) {
                            plan.ready += 1;
                        } else if !self.failed.contains(&attempt) {
                            plan.missing.push((attempt.0, used.shown));
                        }
                    }
                }
            }
        }
        plan
    }

    /// Следующая работа: ближнее к плейхеду нужнее, а впереди него — нужнее, чем позади.
    pub(super) fn next(&self, playhead: MediaTime) -> Option<ProxyJob> {
        let distance = |shown: &MediaRange| {
            let is_behind = shown.end <= playhead;
            let away = if is_behind {
                playhead.saturating_sub(shown.end)
            } else {
                shown.start.saturating_sub(playhead).max(MediaTime::ZERO)
            };
            (is_behind, away)
        };
        // Замер короткий, и без него не видно, что вообще понадобится.
        let unknown = self.plan.unknown.iter();
        if let Some((source, from, _)) = unknown.min_by_key(|(.., shown)| distance(shown)) {
            return Some(ProxyJob::Weigh {
                source: source.clone(),
                from: *from,
            });
        }
        let missing = self.plan.missing.iter();
        let (part, _) = missing.min_by_key(|(part, shown)| (distance(shown), part.number))?;
        Some(ProxyJob::Make {
            part: part.clone(),
            recipe: self.basis.as_ref()?.recipe.clone(),
        })
    }

    pub(super) fn still_wants(&self, job: &ProxyJob) -> bool {
        match job {
            ProxyJob::Weigh { source, .. } => {
                self.plan.unknown.iter().any(|(file, ..)| file == source)
            }
            ProxyJob::Make { part, .. } => self.plan.missing.iter().any(|(one, _)| one == part),
        }
    }

    /// Помощник померил файл. Если ответа нет, второй раз не спрашиваем.
    pub(super) fn weighed(&mut self, source: &Path) {
        self.paces.refresh(source);
        if self.paces.of(source).is_none() {
            self.unreadable.insert(source.to_owned());
        }
        self.news += 1;
    }

    pub(super) fn arrived(&self, part: &ProxyPart) {
        self.shelf.arrived(part);
    }

    pub(super) fn lost(&mut self, part: ProxyPart, recipe: FilmRecipe) {
        self.failed.insert((part, recipe));
        self.news += 1;
    }

    /// По чему сейчас идёт монтаж. `None` — то так, то этак: судить о скорости рано.
    pub(super) fn footage(&self) -> Option<Footage> {
        let is_whole = self.plan.missing.is_empty() && self.plan.unknown.is_empty();
        match (self.plan.ready, is_whole) {
            (0, _) => Some(Footage::Originals),
            (_, true) => Some(Footage::Proxies),
            (_, false) => None,
        }
    }

    pub(super) const fn shelf(&self) -> &ProxyShelf {
        &self.shelf
    }

    /// Сколько кусков готово. `None` — делать нечего.
    fn progress(&self) -> Option<ProxyProgress> {
        let missing = self.plan.missing.len();
        (missing > 0).then_some(ProxyProgress {
            ready: self.plan.ready,
            whole: self.plan.ready + missing,
        })
    }
}

#[derive(Clone, Copy)]
enum Need {
    Nothing,
    /// О файле ещё ничего не известно.
    Weigh,
    Proxy,
}

/// Сколько времени кадра занимает копия вместо файла: запас, чтобы не считать её даровой.
const PROXY_SHARE: f64 = 0.05;

/// Файлы, без копий которых монтаж не уложится в свою долю времени. Считают вместе то, что видно в
/// один миг: один поток 8K проходит легко, а два рядом уже нет.
fn heavy_files(
    footage: &[UsedFootage],
    settings: &ProxySettings,
    paces: &mut FilePaces,
) -> HashSet<PathBuf> {
    let limit = settings.footage_share();
    let mut in_order: Vec<_> = footage
        .iter()
        .filter_map(|used| match paces.of(&used.source)? {
            FileNote::NeedsNoProxy => None,
            FileNote::Takes(pace) => {
                let frame = pace.frame.as_secs_f64().max(f64::MIN_POSITIVE);
                Some((used, pace.takes.as_secs_f64() / frame * used.speed))
            }
        })
        .collect();
    in_order.sort_by_key(|(used, _)| used.shown.start);
    let mut heavy = HashSet::new();
    let mut together: Vec<(&UsedFootage, f64)> = Vec::new();
    // Теснее всего бывает там, где начинается очередной клип.
    for (used, share) in in_order {
        together.retain(|(other, _)| other.shown.end > used.shown.start);
        together.push((used, share));
        let cost = |used: &UsedFootage, share: f64, heavy: &HashSet<PathBuf>| {
            if heavy.contains(&used.source) {
                share.min(PROXY_SHARE)
            } else {
                share
            }
        };
        loop {
            let whole: f64 = together
                .iter()
                .map(|(used, share)| cost(used, *share, &heavy))
                .sum();
            let heaviest = together
                .iter()
                .filter(|(used, share)| *share > PROXY_SHARE && !heavy.contains(&used.source))
                .max_by(|(_, one), (_, other)| one.total_cmp(other));
            match heaviest {
                Some((used, _)) if whole > limit => heavy.insert(used.source.clone()),
                _ => break,
            };
        }
    }
    heavy
}

fn need_of(
    source: &Path,
    settings: &ProxySettings,
    heavy: &HashSet<PathBuf>,
    paces: &mut FilePaces,
) -> Need {
    let wish = settings.wish_of(source);
    let is_left_alone = match wish {
        ProxyWish::Never => true,
        ProxyWish::Always => false,
        ProxyWish::Automatic => settings.files == ProxyChoice::ByHand,
    };
    if is_left_alone {
        return Need::Nothing;
    }
    if file_mark(source).is_none() {
        // Файла нет на месте.
        return Need::Nothing;
    }
    // Мерят и то, о чём попросили: картинке или видео с прозрачностью копия не поможет.
    match paces.of(source) {
        None => Need::Weigh,
        Some(FileNote::NeedsNoProxy) => Need::Nothing,
        Some(FileNote::Takes(_)) => {
            let is_wanted = wish == ProxyWish::Always
                || settings.files == ProxyChoice::Everything
                || heavy.contains(source);
            if is_wanted {
                Need::Proxy
            } else {
                Need::Nothing
            }
        }
    }
}

impl EditorApp {
    /// Раз в кадр: сверяет план с монтажом и настройками.
    pub(super) fn follow_proxies(&mut self) {
        let settings = &self.workspace.settings().proxies;
        let recipe = settings.recipe(self.cache_desk.trials());
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        self.proxies.follow(montage, settings, recipe);
        self.state.library.proxy_wishes = self.proxy_wishes();
        self.state.proxies = ProxiesView {
            progress: self.proxies.progress(),
            is_rough: self.playback.is_rough(),
        };
    }

    /// Откуда плеер берёт картинку.
    pub(super) fn picture_sources(&self) -> PictureSources {
        let settings = &self.workspace.settings().proxies;
        let uses_proxies = settings.in_use && !self.checks_originals();
        PictureSources {
            frames: self.ready_frames(),
            proxies: uses_proxies.then(|| self.proxies.shelf().without(&settings.never)),
            stills: settings.stills(),
        }
    }

    pub(super) fn proxy_lost(&mut self, part: ProxyPart, recipe: FilmRecipe, reason: &str) {
        eprintln!("Копия {} не готова: {reason}", part.source.display());
        // Свой кодер поправит только владелец, поэтому причину он должен увидеть.
        if let FilmCoder::Processor(name) = &recipe.coder {
            self.state
                .notify(format!("Proxies cannot be written with {name}: {reason}"));
        }
        self.proxies.lost(part, recipe);
    }

    /// Что владелец решил о файле источника.
    pub(super) fn set_proxy_wish(&mut self, media: MediaId, wish: ProxyWish) {
        let source = self.controller.document().media_source(media);
        let Some(file) = source.and_then(file_of) else {
            return;
        };
        let mut proxies = self.workspace.settings().proxies.clone();
        proxies.set_wish(&file, wish);
        self.workspace.set_proxies(proxies);
    }

    /// Решения владельца по источникам: их показывает меню библиотеки.
    fn proxy_wishes(&self) -> HashMap<MediaId, ProxyWish> {
        let settings = &self.workspace.settings().proxies;
        if settings.always.is_empty() && settings.never.is_empty() {
            return HashMap::new();
        }
        let sources = self.controller.document().media_sources().iter();
        let wishes = sources.filter_map(|source| {
            let wish = settings.wish_of(&file_of(source)?);
            (wish != ProxyWish::Automatic).then_some((source.id(), wish))
        });
        wishes.collect()
    }
}

fn file_of(source: &MediaSource) -> Option<PathBuf> {
    source.asset_path().map(PathBuf::from)
}

#[cfg(test)]
#[path = "proxy_desk_tests.rs"]
mod tests;
