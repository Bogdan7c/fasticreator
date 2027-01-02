//! Что с миром делают, пока работа стоит посередине, и что о своей работе служба говорит сама.
//!
//! Почти всё проверка знает без неё: какие у службы права, о проекте ли она, что из лежавшего в монтаже переписал её итог, читала ли она файлы. Сама служба называет только то, чего со стороны не
//! видно: чем рука человека решает то же самое, что и работа ([`Trial::by_hand`]), и какие файлы завёл её стенд ([`Files`]). Не сказала — проверка красная, а сказанное сверяют с тем, что она сделала на
//! самом деле. Как служба бережёт решённое рукой, здесь не спрашивают: годится всё, после чего оно цело.
use super::{Lab, Trial, Worked};
use crate::{
    editor::EditorCommand,
    model::{
        clip_style::StyleEdit,
        keyframe::StyleParameter,
        knowledge::Knowledge,
        project::{ClipPace, GapPolicy, LinkPolicy, Place, Project, Speed, TrackState},
        sound_mix::Volume,
    },
    session::works::{
        craft::{Craft, inputs_of},
        tools::Tools,
    },
    test_support::TempDir,
};
use document::{
    editor::Rehearsal,
    project_file::{Changed, How, changed, relocated},
};
use kernel::replaced_among;
use protocol::InputVersions;
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

/// Файлы человека, которые читает служба: их подменяют и убирают.
pub enum Files {
    /// Источники монтажа и то, что названо во входе просьбы: проверка кладёт себе их копии. Службе, которая открывает их сама или называет входом, говорить об этом незачем: проверка это видит.
    OfTheFilm,
    /// Вот эти. Завёл их сам стенд службы.
    These(Vec<PathBuf>),
    /// Файлов человека она не читает. Почему.
    None(&'static str),
}

/// Сказанное службой.
#[derive(Default)]
pub struct Midst {
    /// Правки рукой: каждая решает по-своему то, что перепишет итог, а все вместе — всё, что он перепишет.
    pub by_hand: Vec<(Place, EditorCommand)>,
    /// Что из переписанного рукой не решают вовсе: конец имени поля и почему.
    beyond_hand: Vec<(&'static str, &'static str)>,
    /// Почему итог только прибавляет.
    pub only_adds: Option<&'static str>,
    /// Почему работу вправе назвать отменённой, хотя часть её дела уже сделана.
    pub may_stop_halfway: Option<&'static str>,
    /// Не сказано — решает то, что служба сделала: открыла названный файл или назвала его входом, значит, это файлы монтажа.
    pub files: Option<Files>,
    /// Папки, где лежит всё, что служба вправе трогать: после брошенной работы в них не должно прибавиться ничего.
    pub watched: Vec<PathBuf>,
    /// Что должно случиться, чтобы служба взялась за дело без просьбы. Не сказано — хватает и самого монтажа, или сама она не берётся никогда: проверка это видит.
    pub brings: Option<Brings>,
    /// Вход, о котором ключ молчит: его имя и почему. Решает он одну только сдачу, а сделанное при прежнем годится и при новом.
    pub beyond_key: Option<(&'static str, &'static str)>,
    /// Папка, которую держит сам стенд.
    home: Option<TempDir>,
}

/// Готовит память служб и файлы открытого проекта к тому, чтобы нужная служба взялась за дело сама.
pub type Brings = Arc<dyn Fn(&Tools, &Project) + Send + Sync>;

impl Trial {
    /// Чем рука решает то же, что и работа. Случай у каждой правки свой.
    #[must_use]
    pub fn by_hand(self, edits: impl IntoIterator<Item = (Place, EditorCommand)>) -> Self {
        self.saying(|midst| midst.by_hand.extend(edits))
    }

    /// Вход, которого нет в ключе дела нарочно.
    #[must_use]
    pub fn beyond_key(self, input: &'static str, why: &'static str) -> Self {
        self.saying(|midst| midst.beyond_key = Some((input, why)))
    }

    /// Что приводит службу к делу без просьбы.
    #[must_use]
    pub fn brought_by(self, brings: impl Fn(&Tools, &Project) + Send + Sync + 'static) -> Self {
        self.saying(|midst| midst.brings = Some(Arc::new(brings)))
    }

    /// Поле, которое итог переписывает, а рукой его не решают: примета файла или счёт самой программы.
    #[must_use]
    pub fn beyond_hand(self, field: &'static str, why: &'static str) -> Self {
        self.saying(|midst| midst.beyond_hand.push((field, why)))
    }

    /// Итог только прибавляет.
    #[must_use]
    pub fn only_adds(self, why: &'static str) -> Self {
        self.saying(|midst| midst.only_adds = Some(why))
    }

    /// Брошенная на полпути работа оставляет часть сделанного, и это не потеря.
    #[must_use]
    pub fn may_stop_halfway(self, why: &'static str) -> Self {
        self.saying(|midst| midst.may_stop_halfway = Some(why))
    }

    #[must_use]
    pub fn reading(self, files: Files) -> Self {
        self.saying(|midst| midst.files = Some(files))
    }

    /// Всё происходит в этой папке. Живёт она, пока жив стенд.
    #[must_use]
    pub fn within(self, folder: TempDir) -> Self {
        let trial = self.watching(folder.path().to_owned());
        trial.saying(|midst| midst.home = Some(folder))
    }

    /// То же о папке, которую держит кто-то из исполнителей.
    #[must_use]
    pub fn watching(self, folder: PathBuf) -> Self {
        self.saying(|midst| midst.watched.push(folder))
    }

    fn saying(mut self, say: impl FnOnce(&mut Midst)) -> Self {
        match &mut self {
            Self::On(stage) | Self::Beside(stage) => say(&mut stage.midst),
            Self::StandIn => unreachable!("подставу не проверяют"),
        }
        self
    }
}

/// Правка входа, которая решением о заменяемом не бывает. Каждый раз другая.
pub type Nudge = Arc<dyn Fn(u32) -> (Place, EditorCommand) + Send + Sync>;

/// Что о службе выяснили на её монтаже.
#[derive(Default)]
pub struct Facts {
    /// Что из лежавшего в монтаже переписал итог.
    pub rewritten: Vec<String>,
    /// Весь её обычный итог: что меняет в монтаже первая работа просьбы, когда ей никто не мешает.
    pub usual: Option<Vec<Changed>>,
    /// Читает ли она файлы библиотеки или названные заказчиком.
    pub reads_files: bool,
    /// Чем меняют её вход, не трогая того, что перепишет итог. Пусто — такого у неё нет.
    pub nudge: Option<Nudge>,
}

/// Одно ли это место: само поле, то, что в нём, или то, в чём оно.
pub fn is_same_place(one: &str, other: &str) -> bool {
    let is_in = |inner: &str, outer: &str| {
        let rest = inner.strip_prefix(outer);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    is_in(one, other) || is_in(other, one)
}

/// Делает заказанное на своём монтаже один раз и рассказывает, что вышло. Падает, если итог переписывает то, чего рука в проверке не правит, или если сказанное службой о себе — неправда.
pub fn facts_of<Own: Craft>(service: &Own) -> Facts {
    let own = service.described();
    let stage = match service.trial() {
        Trial::On(stage) | Trial::Beside(stage) => stage,
        Trial::StandIn => panic!("{}: настоящая служба назвалась подставой", own.id),
    };
    let lab = Lab::of(&stage);
    let known = Knowledge::default();
    // Документ читают из записи: так его увидит и проверка, которая меняет в нём по одному полю.
    let film = &relocated(&stage.film, &BTreeMap::new()).unwrap();
    let first = lab.works(service, film, &known);
    let first =
        first.unwrap_or_else(|refusal| panic!("{}: просьба не годится: {refusal:?}", own.id));
    let first = &first[..];
    let mut facts = Facts::default();
    for worked in first {
        facts.reads_files |= worked.reads_files || {
            let inputs = inputs_of(service, &worked.parcel.errand, (film, &known));
            inputs.names_files()
        };
        let laid = worked.lay_on(film, &known);
        let laid =
            laid.unwrap_or_else(|why| panic!("{}: на своём стенде не удалось: {why:?}", own.id));
        // Прибавленное не в счёт: до него этого места не было, и решать рукой было нечего.
        let changes = changed(film, &laid.document).unwrap();
        let rewritten = changes.iter().filter(|own| own.how != How::Added);
        facts
            .rewritten
            .extend(rewritten.map(|own| own.field.clone()));
        facts.usual.get_or_insert(changes);
    }
    prove_the_words(own.id, &stage.midst, film, &facts);
    facts.nudge = nudge_of(service, (film, first), &facts.rewritten);
    facts
}

/// Сверяет сказанное службой о себе с тем, что она сделала.
fn prove_the_words(id: &str, midst: &Midst, film: &Project, facts: &Facts) {
    let rewritten = &facts.rewritten;
    if let Some(why) = midst.only_adds {
        assert!(
            rewritten.is_empty(),
            "{id}: сказано, что итог только прибавляет ({why}), а он переписывает {rewritten:?}"
        );
    }
    let mut decided = vec![false; rewritten.len()];
    for (place, edit) in &midst.by_hand {
        let after = after(film, *place, edit.clone());
        let after = after.unwrap_or_else(|| panic!("{id}: такой правки монтаж не берёт: {edit:?}"));
        let by_hand = changed(film, &after).unwrap();
        let mut is_about = false;
        for (field, decided) in rewritten.iter().zip(&mut decided) {
            if by_hand.iter().any(|own| is_same_place(&own.field, field)) {
                (is_about, *decided) = (true, true);
            }
        }
        let touched: Vec<_> = by_hand.iter().map(|own| &own.field).collect();
        assert!(
            is_about,
            "{id}: рука правит не то, что переписывает работа: {touched:?}, а не {rewritten:?}"
        );
    }
    for (ending, why) in &midst.beyond_hand {
        let mut is_about = false;
        for (field, decided) in rewritten.iter().zip(&mut decided) {
            if field.ends_with(ending) {
                (is_about, *decided) = (true, true);
            }
        }
        assert!(
            is_about,
            "{id}: сказано, что рукой не решают `{ending}` ({why}), а работа его и не переписывает"
        );
    }
    let left = rewritten.iter().zip(decided);
    let left: Vec<_> = left.filter(|(_, is_so)| !is_so).collect();
    let left: Vec<_> = left.into_iter().map(|(field, _)| field.as_str()).collect();
    assert!(
        left.is_empty(),
        "{id} переписывает это, а чем рука решает то же самое, не сказано (`Trial::by_hand`, `Trial::beyond_hand`):\n{}",
        left.join("\n")
    );
    match &midst.files {
        None => assert!(
            facts.reads_files,
            "{id}: какие файлы человека служба читает, не сказано, а по её работе этого не видно: `Trial::reading`"
        ),
        Some(Files::None(why)) => assert!(
            !facts.reads_files,
            "{id}: сказано, что файлов человека служба не читает ({why}), а она их открывала или назвала входом"
        ),
        Some(_) => {}
    }
}

/// Монтаж после одной правки. `None` — он её не берёт.
fn after(film: &Project, place: Place, edit: EditorCommand) -> Option<Project> {
    let done = Rehearsal::of(film, place, [edit], &Knowledge::default());
    done.refused().is_empty().then(|| done.into_document())
}

/// Ищет правку, от которой вход становится другим, а решает она о чём-то своём: ни заменяемого, ни переписанного не трогает. Список общий: служба о нём не знает и подыграть не может.
fn nudge_of<Own: Craft>(
    service: &Own,
    (film, first): (&Project, &[Worked<Own>]),
    rewritten: &[String],
) -> Option<Nudge> {
    let known = Knowledge::default();
    let inputs = |document: &Project| -> Vec<InputVersions> {
        let all = first.iter();
        all.map(|own| own.inputs_of(service, document, &known))
            .collect()
    };
    let before = inputs(film);
    let is_moved = |from: &[InputVersions], to: &[InputVersions]| {
        let mut both = from.iter().zip(to);
        both.any(|(from, to)| from != to)
            && from
                .iter()
                .zip(to)
                .all(|(from, to)| replaced_among(from) == replaced_among(to))
    };
    nudges(film).into_iter().find(|nudge| {
        let (place, edit) = nudge(0);
        let Some(once) = after(film, place, edit) else {
            return false;
        };
        let touched = changed(film, &once).unwrap();
        let is_target = |own: &String| touched.iter().any(|now| is_same_place(&now.field, own));
        if rewritten.iter().any(is_target) {
            return false;
        }
        let (place, edit) = nudge(1);
        let Some(twice) = after(&once, place, edit) else {
            return false;
        };
        let (once, twice) = (inputs(&once), inputs(&twice));
        is_moved(&before, &once) && is_moved(&once, &twice)
    })
}

/// Правки, какие человек делает рядом: громкость дорожек, прозрачность и скорость клипов главного монтажа.
fn nudges(film: &Project) -> Vec<Nudge> {
    let mut all: Vec<Nudge> = Vec::new();
    let mut add = |edit: Box<dyn Fn(f64) -> EditorCommand + Send + Sync>| {
        // Шаг мелкий, но каждый раз новый: с прежним значением правки бы не было.
        all.push(Arc::new(move |number| {
            (Place::MAIN, edit(f64::from(number) * 0.001))
        }));
    };
    for track in film.tracks() {
        let id = track.id();
        add(Box::new(move |step| EditorCommand::SetTrackState {
            track: id,
            state: TrackState::Volume(Volume::from_db(-1.0 - step)),
        }));
        for clip in track.clips() {
            let clip = clip.id();
            add(Box::new(move |step| EditorCommand::EditClipStyle {
                clip,
                edits: vec![StyleEdit::Number(StyleParameter::Opacity, 90.0 - step)],
            }));
            add(Box::new(move |step| EditorCommand::SetClipSpeeds {
                paces: vec![ClipPace {
                    clip,
                    speed: Speed::from_multiplier(1.1 + step as f32)
                        .expect("скорость бывает такой")
                        .into(),
                }],
                gap: GapPolicy::Keep,
                links: LinkPolicy::IgnoreLinks,
            }));
        }
    }
    all
}
