//! Ключи запуска. Разбор ничего не печатает и не решает, чем кончить программу: ответ — ключи или слова о том, что в них не так.
use media_engine::timeline::PixelSize;
use std::{fmt::Display, path::PathBuf, str::FromStr, time::Duration};

pub const HELP: &str = "\
Доказательства звука: сколько стоит кусок, велик ли запас, опаздывают ли блоки, расходятся ли часы, сколько раз звук переложили.
Печатает готовую таблицу для документа и кладёт рядом JSON.

cargo run --release -p engine --example sound_proof -- [ключи]

  --scenes <имена>      через запятую: silence, usual, heavy, together, starving; all — все (так и по умолчанию)
  --project <файл>      играть ещё и этот проект
  --from <секунда>      с какого места играть сцены (0)
  --seconds <число>     сколько играть каждую (10); дрейф на коротком прогоне не доказать
  --size <ШxВ>          размер видео и кадра (1920x1080)
  --tracks <число>      дорожек с графами в тяжёлой сцене (8)
  --block <отсчётов>    длина блока графа
  --ahead <блоков>      сколько блоков графа считать вперёд
  --limit <секунд>      общий предел времени (900): дольше программа не живёт
  --json <файл>         куда положить JSON (target/sound-proof.json)
  --tables <имена>      прежние таблицы цены графов: voices, tracks, nodes, song, route; all — все
  --real-card           играть на настоящей звуковой карте, не громче −40 дБ. Без ключа карта подставная, в колонках тихо
  --with-export         рядом настоящий помощник пишет видео. Только на машине, где видеоблок не занят
  --help                эта справка";

/// На какой карте играть.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speakers {
    /// Подставная: просит звук в темпе настоящей и помнит, что ей дали.
    Stand,
    System,
}

/// Пишет ли рядом видео отдельный помощник.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportBeside {
    No,
    Yes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneName {
    Silence,
    Usual,
    Heavy,
    Together,
    Starving,
    Project,
}

impl SceneName {
    /// Те, что инструмент собирает сам.
    const BUILT_IN: [Self; 5] = [
        Self::Silence,
        Self::Usual,
        Self::Heavy,
        Self::Together,
        Self::Starving,
    ];

    const fn key(self) -> &'static str {
        match self {
            Self::Silence => "silence",
            Self::Usual => "usual",
            Self::Heavy => "heavy",
            Self::Together => "together",
            Self::Starving => "starving",
            Self::Project => "project",
        }
    }

    pub const fn told(self) -> &'static str {
        match self {
            Self::Silence => "тишина",
            Self::Usual => "обычный монтаж",
            Self::Heavy => "тяжёлый граф",
            Self::Together => "граф, кадры, физика и нейросеть",
            Self::Starving => "запас почти пуст",
            Self::Project => "проект",
        }
    }
}

/// Прежние таблицы: цена графов сама по себе, без проигрывателя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    Voices,
    Tracks,
    Nodes,
    Song,
    Route,
}

impl Table {
    const ALL: [Self; 5] = [
        Self::Voices,
        Self::Tracks,
        Self::Nodes,
        Self::Song,
        Self::Route,
    ];

    const fn key(self) -> &'static str {
        match self {
            Self::Voices => "voices",
            Self::Tracks => "tracks",
            Self::Nodes => "nodes",
            Self::Song => "song",
            Self::Route => "route",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    pub scenes: Vec<SceneName>,
    pub project: Option<PathBuf>,
    pub from: Duration,
    pub length: Duration,
    pub size: PixelSize,
    pub tracks: usize,
    pub block: Option<u32>,
    pub ahead: Option<u32>,
    pub limit: Duration,
    pub json: PathBuf,
    pub tables: Vec<Table>,
    pub speakers: Speakers,
    pub export: ExportBeside,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            scenes: SceneName::BUILT_IN.to_vec(),
            project: None,
            from: Duration::ZERO,
            length: Duration::from_secs(10),
            size: PixelSize {
                width: 1920,
                height: 1080,
            },
            tracks: 8,
            block: None,
            ahead: None,
            limit: Duration::from_secs(900),
            json: "target/sound-proof.json".into(),
            tables: Vec::new(),
            speakers: Speakers::Stand,
            export: ExportBeside::No,
        }
    }
}

/// Что просили.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Help,
    Prove(Keys),
}

/// Короче сцену мерить нечем: запас только наполняется.
const SHORTEST: f64 = 1.0;

impl Keys {
    pub fn parse(arguments: &[String]) -> Result<Wish, String> {
        let mut keys = Self::default();
        let mut are_scenes_named = false;
        let mut rest = arguments.iter();
        while let Some(key) = rest.next() {
            let mut value = || {
                rest.next()
                    .ok_or_else(|| format!("после {key} нужно значение"))
            };
            match key.as_str() {
                "--help" => return Ok(Wish::Help),
                "--real-card" => keys.speakers = Speakers::System,
                "--with-export" => keys.export = ExportBeside::Yes,
                "--scenes" => {
                    keys.scenes = named(value()?, &SceneName::BUILT_IN, SceneName::key)?;
                    are_scenes_named = true;
                }
                "--tables" => keys.tables = named(value()?, &Table::ALL, Table::key)?,
                "--project" => keys.project = Some(value()?.into()),
                "--json" => keys.json = value()?.into(),
                "--from" => keys.from = time(key, value()?, 0.0)?,
                "--seconds" => keys.length = time(key, value()?, SHORTEST)?,
                "--limit" => keys.limit = time(key, value()?, SHORTEST)?,
                "--size" => keys.size = size(value()?)?,
                "--tracks" => keys.tracks = number(key, value()?, 1)?,
                "--block" => keys.block = Some(number(key, value()?, 1)?),
                "--ahead" => keys.ahead = Some(number(key, value()?, 1)?),
                _ => return Err(format!("незнакомый ключ {key}")),
            }
        }
        // Назвали только проект или таблицы — остальное не просили.
        if !are_scenes_named && (keys.project.is_some() || !keys.tables.is_empty()) {
            keys.scenes.clear();
        }
        if keys.project.is_some() {
            keys.scenes.push(SceneName::Project);
        }
        Ok(Wish::Prove(keys))
    }
}

fn number<N: FromStr + PartialOrd + Display>(key: &str, text: &str, least: N) -> Result<N, String> {
    let number = text.parse().ok().filter(|number| *number >= least);
    number.ok_or_else(|| format!("{key}: нужно число не меньше {least}, а не «{text}»"))
}

fn time(key: &str, text: &str, least: f64) -> Result<Duration, String> {
    let seconds = number(key, text, least)?;
    Duration::try_from_secs_f64(seconds).map_err(|error| format!("{key}: {error}"))
}

/// Стороны чётные: цвет хранится по одному на два пикселя.
fn size(text: &str) -> Result<PixelSize, String> {
    let sides = text.split_once('x').and_then(|(width, height)| {
        let side = |text: &str| text.parse().ok().filter(|side| *side > 0 && side % 2 == 0);
        Some(PixelSize {
            width: side(width)?,
            height: side(height)?,
        })
    });
    sides.ok_or_else(|| format!("--size: нужны чётные стороны вида 1920x1080, а не «{text}»"))
}

fn named<Name: Copy>(
    text: &str,
    all: &[Name],
    key: impl Fn(Name) -> &'static str,
) -> Result<Vec<Name>, String> {
    if text == "all" {
        return Ok(all.to_vec());
    }
    let known = |word: &str| {
        let found = all.iter().find(|name| key(**name) == word);
        found.copied().ok_or_else(|| {
            let known: Vec<_> = all.iter().map(|name| key(*name)).collect();
            format!("незнакомое имя «{word}»; есть {}", known.join(", "))
        })
    };
    text.split(',').map(known).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Wish, String> {
        let words: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
        Keys::parse(&words)
    }

    fn keys(line: &str) -> Keys {
        match parse(line) {
            Ok(Wish::Prove(keys)) => keys,
            other => panic!("{line}: {other:?}"),
        }
    }

    /// Сама собой настоящая карта не зазвучит, а видео рядом никто не запишет.
    #[test]
    fn nothing_real_is_touched_unless_asked() {
        let usual = keys("");
        assert_eq!(usual, Keys::default());
        assert_eq!(
            (usual.speakers, usual.export),
            (Speakers::Stand, ExportBeside::No)
        );
        let asked = keys("--real-card --with-export");
        assert_eq!(
            (asked.speakers, asked.export),
            (Speakers::System, ExportBeside::Yes)
        );
    }

    #[test]
    fn lengths_sizes_and_names_are_read() {
        let own =
            keys("--scenes silence,heavy --seconds 2.5 --size 3840x2160 --tracks 32 --ahead 5");
        assert_eq!(own.scenes, [SceneName::Silence, SceneName::Heavy]);
        assert_eq!(own.length, Duration::from_millis(2_500));
        assert_eq!((own.size.width, own.size.height), (3_840, 2_160));
        assert_eq!((own.tracks, own.block, own.ahead), (32, None, Some(5)));
        assert_eq!(keys("--project a.fcproj").scenes, [SceneName::Project]);
        assert_eq!(keys("--tables voices").scenes, []);
        assert_eq!(parse("--seconds 1 --help"), Ok(Wish::Help));
    }

    #[test]
    fn a_wrong_key_is_named() {
        for (line, word) in [
            ("--sizes 1x1", "--sizes"),
            ("--size 1921x1080", "1921x1080"),
            ("--seconds", "--seconds"),
            ("--seconds 0", "«0»"),
            ("--seconds NaN", "«NaN»"),
            ("--scenes loud", "«loud»"),
            ("--tracks 0", "«0»"),
        ] {
            let refused = parse(line).unwrap_err();
            assert!(refused.contains(word), "{line}: {refused}");
        }
    }
}
