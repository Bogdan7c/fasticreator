//! Лёгкие копии тяжёлых файлов: каким файлам они нужны, чего ещё нет и что делать следующим.
//!
//! Копиями пользуется один проигрыватель. Экспорт и кнопка Original о них не знают, поэтому изменить готовый фильм копия не может.
use crate::{
    file_paces::{FileNote, FilePaces},
    format_trials::FormatTrials,
    frame_costs::Footage,
};
use media_engine::{
    films::{FilmCoder, FilmRate, FilmRecipe},
    proxies::{ProxyPart, ProxyScale, ProxyShelf, UsedFootage, file_mark},
    time::{MediaRange, MediaTime},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Сколько времени кадра занимает копия вместо файла: запас, чтобы не считать её даровой.
const PROXY_SHARE: f64 = 0.05;

/// Каким файлам делать копии, если человек не решил о файле сам.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyFiles {
    /// Тем, что компьютер разбирает с трудом.
    Heavy,
    Everything,
    /// Только названным.
    Named,
}

/// Чем и как писать копию.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyWriting {
    /// `None` — форматом видеокарты, который не подвёл.
    pub coder: Option<FilmCoder>,
    pub rate: FilmRate,
    pub key_every: u32,
    pub options: String,
}

impl ProxyWriting {
    /// Рецепт следующей копии. `trials` — с какими форматами видеокарта справилась.
    pub fn recipe(&self, trials: &FormatTrials) -> FilmRecipe {
        let coder = self.coder.clone();
        FilmRecipe {
            coder: coder.unwrap_or_else(|| FilmCoder::Card(trials.best())),
            rate: self.rate,
            key_every: self.key_every,
            // Ключи пишут для кодера процессора: формат видеокарты настроен сам.
            options: match self.coder {
                Some(FilmCoder::Processor(_)) => self.options.clone(),
                _ => String::new(),
            },
        }
    }
}

/// Как человек просил делать копии.
#[derive(Debug, Clone, PartialEq)]
pub struct ProxyRules {
    pub in_use: bool,
    pub files: ProxyFiles,
    /// Какую долю времени кадра можно отдать файлам, которые видны вместе.
    pub footage_share: f64,
    pub scale: ProxyScale,
    pub writing: ProxyWriting,
    /// Файлы, которым копия нужна всегда.
    pub always: Vec<PathBuf>,
    /// Файлы, которым копия не нужна никогда.
    pub never: Vec<PathBuf>,
}

/// Что сделать.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProxyJob {
    /// Узнать, с каким трудом разбирается файл, если читать его с этого места.
    Weigh {
        source: PathBuf,
        from: MediaTime,
    },
    Make {
        part: ProxyPart,
        recipe: FilmRecipe,
    },
}

impl ProxyJob {
    /// Замер ли это: рядом с другой работой он солгал бы.
    pub const fn is_measuring(&self) -> bool {
        matches!(self, Self::Weigh { .. })
    }
}

/// Что известно об одном монтаже при одних настройках.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProxyPlan {
    /// Чего ещё нет и где в монтаже это видно.
    missing: Vec<(ProxyPart, MediaRange)>,
    /// Файлы, о которых ещё ничего не известно, и место, с которого их мерить.
    unknown: Vec<(PathBuf, MediaTime, MediaRange)>,
    ready: usize,
    /// Чем писать недостающее. `None` — недостающего нет.
    recipe: Option<FilmRecipe>,
}

impl ProxyPlan {
    /// Всё, что осталось сделать, по срочности: ближнее к плейхеду нужнее, а впереди него — нужнее, чем позади.
    pub fn in_order(&self, playhead: MediaTime) -> Vec<ProxyJob> {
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
        let mut unknown: Vec<_> = self.unknown.iter().collect();
        unknown.sort_by_key(|(.., shown)| distance(shown));
        let weigh = unknown
            .into_iter()
            .map(|(source, from, _)| ProxyJob::Weigh {
                source: source.clone(),
                from: *from,
            });
        let mut missing: Vec<_> = self.missing.iter().collect();
        missing.sort_by_key(|(part, shown)| (distance(shown), part.number));
        let make = missing.into_iter().filter_map(|(part, _)| {
            Some(ProxyJob::Make {
                part: part.clone(),
                recipe: self.recipe.clone()?,
            })
        });
        weigh.chain(make).collect()
    }

    /// Нужно ли ещё начатое.
    pub fn still_wants(&self, job: &ProxyJob) -> bool {
        match job {
            ProxyJob::Weigh { source, .. } => self.unknown.iter().any(|(file, ..)| file == source),
            ProxyJob::Make { part, .. } => self.missing.iter().any(|(one, _)| one == part),
        }
    }

    /// По чему сейчас идёт монтаж. `None` — то так, то этак: судить о скорости рано.
    pub const fn footage(&self) -> Option<Footage> {
        match (self.ready, !self.has_work()) {
            (0, _) => Some(Footage::Originals),
            (_, true) => Some(Footage::Proxies),
            (_, false) => None,
        }
    }

    /// Осталось ли хоть что-нибудь сделать.
    pub const fn has_work(&self) -> bool {
        !self.missing.is_empty() || !self.unknown.is_empty()
    }

    /// Каким файлам ещё не решили, нужна ли копия.
    pub const fn unmeasured(&self) -> usize {
        self.unknown.len()
    }

    /// Сколько кусков копий уже лежит на полке.
    pub const fn ready(&self) -> usize {
        self.ready
    }

    /// Сколько их ещё не написано.
    pub const fn missing(&self) -> usize {
        self.missing.len()
    }

    /// Сколько кусков готово и сколько их нужно. `None` — делать нечего.
    pub const fn progress(&self) -> Option<(usize, usize)> {
        let missing = self.missing.len();
        if missing == 0 {
            return None;
        }
        Some((self.ready, self.ready + missing))
    }
}

/// Что не вышло. Второй раз так же не пробуют: итог был бы прежним.
#[derive(Default)]
pub(super) struct Troubles {
    failed: HashSet<(ProxyPart, FilmRecipe)>,
    /// Файлы, которые не удалось и померить.
    unreadable: HashSet<PathBuf>,
}

impl Troubles {
    pub fn lost(&mut self, part: ProxyPart, recipe: FilmRecipe) {
        self.failed.insert((part, recipe));
    }

    pub fn not_weighed(&mut self, source: PathBuf) {
        self.unreadable.insert(source);
    }

    /// Файл под этим именем теперь другой: прежние неудачи не о нём.
    pub fn forget_file(&mut self, source: &Path) {
        self.failed.retain(|(part, _)| part.source != source);
        self.unreadable.remove(source);
    }
}

/// Составляет план. Ходит на диск: есть ли файл, мерили ли его, лежит ли кусок.
pub(super) fn plan(
    footage: &[UsedFootage],
    rules: &ProxyRules,
    (shelf, recipe): (&ProxyShelf, FilmRecipe),
    paces: &mut FilePaces,
    troubles: &Troubles,
) -> ProxyPlan {
    let mut plan = ProxyPlan::default();
    if !rules.in_use {
        return plan;
    }
    let heavy = match rules.files {
        ProxyFiles::Heavy => heavy_files(footage, rules.footage_share, paces),
        ProxyFiles::Everything | ProxyFiles::Named => HashSet::new(),
    };
    // Один файл бывает нарезан на сотни клипов: решают о нём один раз.
    let mut needs = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut asked = HashSet::new();
    for used in footage {
        let need = *needs.entry(used.source.as_path()).or_insert_with(|| {
            if troubles.unreadable.contains(&used.source) {
                return Need::Nothing;
            }
            need_of(&used.source, rules, &heavy, paces)
        });
        match need {
            Need::Nothing => {}
            Need::Weigh => {
                if asked.insert(&used.source) {
                    let place = (used.source.clone(), used.range.start, used.shown);
                    plan.unknown.push(place);
                }
            }
            Need::Proxy => {
                for part in ProxyPart::covering(&used.source, shelf.look(), used.range) {
                    if !seen.insert(part.clone()) {
                        continue;
                    }
                    let attempt = (part, recipe.clone());
                    if shelf.has(&attempt.0) {
                        plan.ready += 1;
                    } else if !troubles.failed.contains(&attempt) {
                        plan.missing.push((attempt.0, used.shown));
                    }
                }
            }
        }
    }
    plan.recipe = (!plan.missing.is_empty()).then_some(recipe);
    plan
}

#[derive(Clone, Copy)]
enum Need {
    Nothing,
    /// О файле ещё ничего не известно.
    Weigh,
    Proxy,
}

fn need_of(
    source: &Path,
    rules: &ProxyRules,
    heavy: &HashSet<PathBuf>,
    paces: &mut FilePaces,
) -> Need {
    let is_in = |list: &[PathBuf]| list.iter().any(|one| one == source);
    let is_asked = is_in(&rules.always);
    if is_in(&rules.never) || rules.files == ProxyFiles::Named && !is_asked {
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
            if is_asked || rules.files == ProxyFiles::Everything || heavy.contains(source) {
                Need::Proxy
            } else {
                Need::Nothing
            }
        }
    }
}

/// Файлы, без копий которых монтаж не уложится в свою долю времени `limit`. Считают вместе то, что видно в один миг: один поток 8K проходит легко, а два рядом
/// уже нет.
fn heavy_files(footage: &[UsedFootage], limit: f64, paces: &mut FilePaces) -> HashSet<PathBuf> {
    // Записи о файлах читают по разу, сколько бы клипов из них ни нарезали.
    let mut shares = HashMap::new();
    let mut share_of = |source: &Path| {
        let known = shares.entry(source.to_owned()).or_insert_with(|| {
            let FileNote::Takes(pace) = paces.of(source)? else {
                return None;
            };
            let frame = pace.frame.as_secs_f64().max(f64::MIN_POSITIVE);
            Some(pace.takes.as_secs_f64() / frame)
        });
        *known
    };
    let mut in_order: Vec<_> = footage
        .iter()
        .filter_map(|used| Some((used, share_of(&used.source)? * used.speed)))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use media_engine::{proxies::FilePace, time::TICKS_PER_SECOND};
    use std::time::Duration;

    const CARD: &str = "test card";

    fn seconds(at: i64) -> MediaTime {
        MediaTime::from_ticks(at * TICKS_PER_SECOND)
    }

    fn used(source: &Path, start: i64, end: i64) -> UsedFootage {
        let range = MediaRange::new(seconds(start), seconds(end));
        UsedFootage {
            source: source.to_owned(),
            range,
            speed: 1.0,
            shown: range,
        }
    }

    struct Files {
        home: TempDir,
        paces: FilePaces,
    }

    impl Files {
        fn new(name: &str) -> Self {
            let home = TempDir::new(name);
            let paces = FilePaces::within(home.path().join("paces"), CARD);
            Self { home, paces }
        }

        /// Файл, кадр которого виден 40 мс, а разбирается столько. `None` — его ещё не мерили.
        fn add(&mut self, name: &str, takes: Option<u64>) -> PathBuf {
            let file = self.home.path().join(name);
            std::fs::write(&file, name).unwrap();
            if let Some(takes) = takes {
                let pace = FilePace {
                    takes: Duration::from_millis(takes),
                    frame: Duration::from_millis(40),
                };
                self.paces.remember(&file, FileNote::Takes(pace)).unwrap();
            }
            file
        }

        fn plan(&mut self, footage: &[UsedFootage], rules: &ProxyRules) -> ProxyPlan {
            let trials = FormatTrials::within(self.home.path().join("trials"), CARD);
            let recipe = rules.writing.recipe(&trials);
            let shelf = ProxyShelf::open(self.home.path().join("proxies"), rules.scale);
            let troubles = Troubles::default();
            plan(footage, rules, (&shelf, recipe), &mut self.paces, &troubles)
        }
    }

    fn rules() -> ProxyRules {
        ProxyRules {
            in_use: true,
            files: ProxyFiles::Heavy,
            footage_share: 0.5,
            scale: ProxyScale::LongSide(1280),
            writing: ProxyWriting {
                coder: None,
                rate: FilmRecipe::default().rate,
                key_every: 1,
                options: "for=processor".to_owned(),
            },
            always: Vec::new(),
            never: Vec::new(),
        }
    }

    /// Один файл на двух дорожках сразу: порознь он лёгкий, вместе — нет.
    #[test]
    fn files_seen_together_are_counted_together() {
        let mut files = Files::new("proxies-together");
        let large = files.add("8k", Some(12));
        let small = files.add("6k", Some(10));
        let tiny = files.add("hd", Some(1));
        let mut heavy = |footage: &[UsedFootage]| {
            let heavy = heavy_files(footage, 0.5, &mut files.paces);
            let mut heavy: Vec<_> = heavy.into_iter().collect();
            heavy.sort();
            heavy
        };
        let in_a_row = [used(&large, 0, 5), used(&small, 5, 9), used(&tiny, 0, 9)];
        assert!(heavy(&in_a_row).is_empty(), "порознь успевают");
        let together = [used(&large, 0, 5), used(&small, 4, 9), used(&tiny, 0, 9)];
        assert_eq!(
            heavy(&together),
            std::slice::from_ref(&large),
            "хватает копии самого тяжёлого"
        );
        let quick = UsedFootage {
            speed: 4.0,
            ..used(&small, 0, 2)
        };
        assert_eq!(
            heavy(&[quick]),
            [small],
            "вчетверо быстрее — вчетверо труднее"
        );
    }

    /// Сначала мерят, потом пишут; впереди плейхеда — раньше, чем позади, а ближнее — раньше дальнего.
    #[test]
    fn what_is_near_the_playhead_goes_first() {
        let mut files = Files::new("proxies-order");
        let behind = files.add("behind", Some(30));
        let here = files.add("here", Some(30));
        let far = files.add("far", Some(30));
        let new = files.add("new", None);
        let footage = [
            used(&behind, 0, 9),
            used(&far, 50, 59),
            used(&new, 60, 69),
            used(&here, 20, 29),
        ];
        let jobs = files.plan(&footage, &rules()).in_order(seconds(25));
        let sources = jobs.iter().map(|job| match job {
            ProxyJob::Weigh { source, .. } => source,
            ProxyJob::Make { part, .. } => &part.source,
        });
        let mut sources: Vec<_> = sources.collect();
        sources.dedup();
        assert_eq!(sources, [&new, &here, &far, &behind]);
        assert!(matches!(jobs[0], ProxyJob::Weigh { .. }));
    }

    /// «Никогда» сильнее всего, «всегда» — сильнее замера, а потерянного файла не касаются.
    #[test]
    fn the_person_decides_about_a_file() {
        let mut files = Files::new("proxies-wishes");
        let light = files.add("light", Some(1));
        let gone = files.home.path().join("gone");
        let footage = [used(&light, 0, 5), used(&gone, 5, 9)];
        assert_eq!(files.plan(&footage, &rules()), ProxyPlan::default());
        let named = ProxyRules {
            files: ProxyFiles::Named,
            always: vec![light.clone(), gone],
            ..rules()
        };
        let jobs = files.plan(&footage, &named).in_order(MediaTime::ZERO);
        assert!(!jobs.is_empty());
        let is_of_light =
            |job: &ProxyJob| matches!(job, ProxyJob::Make { part, .. } if part.source == light);
        assert!(jobs.iter().all(is_of_light), "{jobs:?}");
        let never = ProxyRules {
            never: vec![light.clone()],
            ..named
        };
        assert_eq!(files.plan(&footage, &never), ProxyPlan::default());
    }

    /// Ключи пишут для кодера процессора: формату видеокарты они чужие.
    #[test]
    fn options_belong_to_the_encoder_of_the_processor() {
        let home = TempDir::new("proxies-writing");
        let trials = FormatTrials::within(home.path().to_owned(), CARD);
        let mut writing = rules().writing;
        assert_eq!(writing.recipe(&trials), FilmRecipe::default());
        writing.coder = Some(FilmCoder::Processor("libx264".into()));
        assert_eq!(writing.recipe(&trials).options, "for=processor");
    }
}
