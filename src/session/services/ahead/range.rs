//! Готовые кадры отрезка, о котором попросили: человек — чтобы место игралось без заминок, программа — чтобы заранее узнать, как оно выйдет.
//!
//! Рисуют кусками по нескольку секунд. Какими они выйдут, знает разбор монтажа, а он есть только у того, что на экране. Поэтому, если просят о другом, помощнику называют номер куска, и
//! отпечаток узнаёт он сам.
use super::{
    edges::EdgesTally,
    helper::{Helper, Pace},
    making::{Ended, LOOKS_EVERY, Taken, Work, do_one, is_cache_full, prepared},
    pieces::{Piece, UnseenPart},
    postponed::{Lack, Request, Waiting},
    seen_from,
    told::{edges_total, totals_of_footage},
};
use crate::{
    engine::{
        ahead::{
            AskedFrames,
            footage::FootagePlan,
            frames::{
                FrameJob, FramesPlan, FramesShelf, OriginalState, SeenVersion, Verdict,
                WhichFrames, checking,
            },
        },
        ports::input,
        to_media_time,
    },
    model::project::Project,
    session::works::{
        asker::Asker,
        craft::Made,
        tools::Chosen,
        underway::{Underway, left},
    },
};
use kernel::{Frozen, ProjectTurn, reasons};
use media_engine::{
    films::FilmStyle,
    stacks::{StackGrid, StackOrder, StackPrint},
    time::{MediaRange, MediaTime},
    timeline::PixelSize,
};
use operations::wire::{Around, time::Span};
use protocol::{FormatId, LookId, Place, Refusal, RefusalCode, Sequence};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FramesInput {
    /// Рисуют кусками по нескольку секунд: все, которых отрезок коснулся.
    pub range: Span,
    #[serde(default)]
    pub sequence: Sequence,
    /// Вид графики. Не назван — первый.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<LookId>,
    /// Формат кадра проекта. Не назван — основной.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatId>,
    #[serde(default)]
    pub purpose: FramesFor,
}

/// Ради чего рисуют.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FramesFor {
    /// Чтобы монтаж играл без заминок: размер и качество — из настроек.
    #[default]
    Playback,
    /// Чтобы увидеть, что отдаст экспорт: полный размер и лучшее качество.
    Originals,
}

/// Отрезок и монтаж, в котором его просили.
pub struct AskedRange {
    project: ProjectTurn,
    range: MediaRange,
    shelf: FramesShelf,
    version: SeenVersion,
}

impl FramesInput {
    /// Монтаж, каким его видно из названного места, и отрезок в нём.
    pub(super) fn read(
        self,
        frozen: &Frozen,
        settings: &Chosen,
    ) -> Result<(Project, AskedRange), Refusal> {
        let shelf = match self.purpose {
            FramesFor::Playback => FramesShelf::Playback,
            FramesFor::Originals => FramesShelf::Originals,
        };
        if shelf == FramesShelf::Playback && settings.ahead.frames.which == WhichFrames::Nothing {
            return Err(Refusal::new(RefusalCode::Unavailable).because(reasons::FRAMES_ARE_OFF));
        }
        let place = Place {
            variant: frozen.variant,
            sequence: self.sequence,
            look: self.look,
            format: self.format,
        };
        let seen = seen_from(&frozen.document, &frozen.knowledge, &place);
        let seen = seen.map_err(in_frames)?;
        let names = input::no_names();
        let around = Around::new(&seen, &names, &frozen.knowledge);
        let range = input::field(self.range, &around, "frames.range")?;
        let length = seen.content_duration();
        if range.start() >= length {
            return Err(Refusal::new(RefusalCode::OutOfRange)
                .because(reasons::MOMENT_OUTSIDE)
                .in_field("frames.range")
                .with("duration_s", length.as_secs_f64()));
        }
        let end = range.end().min(length);
        let version = SeenVersion {
            variant: frozen.variant,
            revision: frozen.revision,
            place: seen.place(),
        };
        let range = MediaRange::new(to_media_time(range.start()), to_media_time(end));
        Ok((
            seen,
            AskedRange {
                project: frozen.project,
                range,
                shelf,
                version,
            },
        ))
    }
}

fn in_frames(refusal: Refusal) -> Refusal {
    refusal.in_field("frames")
}

/// Чем кончилось с одним куском.
#[derive(Clone, Copy)]
enum Outcome {
    Ready(Written),
    /// Ничего не нарисовано, и писать нечего.
    Empty,
    /// В кадре не всё посчитано, и считать это никто не собирается.
    Early,
    /// Кеш полон, и класть его некуда.
    NoRoom,
    Failed,
    /// Пока рисовали остальные, его поправили: прежний никому не нужен.
    Outdated,
}

/// Кусок, который положили на полку.
#[derive(Clone, Copy)]
struct Written {
    /// `None` — каким он вышел, знает только помощник.
    print: Option<StackPrint>,
    /// Номер полки до того, как за кусок взялись. Стал другим — её чистили.
    era: u64,
}

/// Как сейчас обстоят дела с куском.
enum Now {
    /// Лежит на полке.
    Ready(StackPrint),
    /// Рисовать его незачем или рано.
    Known(Outcome),
    /// `None` — отпечатка не знает никто: монтажа нет на экране.
    Missing(Option<StackPrint>),
}

/// Как рисуют весь отрезок.
struct Way<'a> {
    document: &'a Project,
    pace: Pace,
    underway: &'a Underway<'a>,
    /// Какими куски были в той версии, о которой просили.
    prints: HashMap<i64, StackPrint>,
}

type Settled = Vec<(i64, Outcome)>;

/// Что от просьбы уже сделано. Поправили монтаж — начинают сначала: куски в нём могли стать другими.
#[derive(Clone)]
pub(super) struct Begun {
    version: SeenVersion,
    left: Vec<i64>,
    /// Готовое здесь — это обещание: лежит ли оно на полке, спрашивают у неё в самом конце.
    settled: Settled,
}

/// Чем кончился один заход.
struct Course {
    rows: Vec<Value>,
    /// Чего не хватило, чтобы кончить дело, и что к этому мигу сделано.
    lack: Option<(Lack, Option<Begun>)>,
    shown: Option<AskedFrames>,
}

/// Что вышло у одного захода по кускам.
struct Drawn {
    begun: Begun,
    lack: Option<Lack>,
}

/// Под этим именем в итоге стоит, чего не хватило.
const WAITS_FOR: &str = "waits_for";
/// А под этим — номер просьбы, которая осталась ждать.
const REQUEST: &str = "request";

/// Исполняет просьбу об отрезке. Не хватило места или масок — работа кончается, а просьба остаётся ждать. `number` — под каким номером её уже помнят.
/// Ждущая держится на праве того, кто просил: отобрали — за неё больше не берутся.
pub(super) fn do_range(
    (document, asked): (&Project, &AskedRange),
    (number, request): (Option<u64>, &Request),
    underway: &Underway<'_>,
) -> Result<Made, Refusal> {
    let postponed = &underway.tools().ahead.known.postponed;
    let say = |share: f32| {
        underway.report(share);
        if let Some(number) = number {
            postponed.did(number, share);
        }
    };
    let begun = request.begun.clone();
    let course = match one_course((document, asked), begun, underway, &say) {
        Ok(course) => course,
        Err(refusal) => {
            if let Some(number) = number {
                if refusal.code == RefusalCode::Cancelled {
                    postponed.is_interrupted(number);
                } else {
                    postponed.is_over(number);
                }
            }
            return Err(refusal);
        }
    };
    let mut answer = Map::from_iter([prepared(course.rows)]);
    if let Some((lack, begun)) = course.lack {
        let request = Request {
            begun,
            ..request.clone()
        };
        let which = match number {
            Some(number) => Some(Waiting::Again(number)),
            None => Asker::of(underway).map(Waiting::New),
        };
        // Проект успели сменить — просьба прежнего в список нового не встаёт.
        let mut kept = None;
        if let Some(which) = which {
            let known = &underway.tools().ahead.known;
            known.hears_of(underway.project(), |known| {
                kept = known.postponed.waits(which, request, lack, course.shown);
            });
        }
        if let Some(number) = kept {
            answer.insert(WAITS_FOR.to_owned(), json!(lack.name()));
            answer.insert(REQUEST.to_owned(), json!(number));
        }
    } else if let Some(number) = number {
        postponed.is_over(number);
    }
    Ok(Made::told(answer))
}

/// По строке на всё, из чего рисуют кадры.
fn rows_of_files(edges: &EdgesTally, footage: &FootagePlan) -> Vec<Value> {
    let mut rows = vec![edges_total(edges)];
    rows.extend(totals_of_footage(footage));
    rows
}

/// Рисует кадры отрезка. Сперва готовит края и файлы, по которым их рисуют, — тоже только этого отрезка.
fn one_course(
    (document, asked): (&Project, &AskedRange),
    begun: Option<Begun>,
    underway: &Underway<'_>,
    say: &dyn Fn(f32),
) -> Result<Course, Refusal> {
    let Some(work) = Work::of(document, Some(asked.range), underway)? else {
        let mut rows = rows_of_files(&EdgesTally::default(), &FootagePlan::default());
        rows.push(row_of(asked.shelf, &[], 0));
        return Ok(Course {
            rows,
            lack: None,
            shown: None,
        });
    };
    let parts = Parts::of(&work, asked, underway)?;
    // Пока просьба жива, на полосе над линейкой видно, что эти куски ждут.
    let is_playback = asked.shelf == FramesShelf::Playback;
    let shown = is_playback.then(|| {
        let numbers = parts.numbers.iter().copied().collect();
        let known = &underway.tools().ahead.known;
        known.frames.asks(asked.version, numbers)
    });
    // Сколько труда в файлах, до плана неизвестно: отдаём им первую половину, а кадрам — вторую. Файлов не нужно — вся полоса достаётся кадрам.
    let lacking = || {
        let (mut pieces, edges) = work.edges()?;
        let (improved, footage) = work.footage()?;
        pieces.extend(improved);
        Ok((pieces, rows_of_files(&edges, &footage)))
    };
    let (pieces, _) = lacking()?;
    let share_of_files = if pieces.is_empty() { 0.0 } else { 0.5 };
    let mut rows = work.one_by_one(&lacking, &mut |share| say(share * share_of_files))?;
    let begun = begun.filter(|begun| begun.version == asked.version);
    let begun = begun.unwrap_or_else(|| Begun {
        version: asked.version,
        left: parts.numbers.clone(),
        settled: Vec::new(),
    });
    let arrivals = underway.tools().ahead.known.arrivals();
    let (left, _) = lacking()?;
    let waits_for_room = left.iter().any(Piece::waits_for_room) && is_cache_full(underway);
    let Drawn { begun, lack } = if waits_for_room {
        // Файлам не хватило места, а рисовать по неулучшенным незачем: такие кадры никому не нужны.
        Drawn {
            begun,
            lack: Some(Lack::Room(arrivals)),
        }
    } else {
        let mut say = |share: f32| say(share_of_files + share * (1.0 - share_of_files));
        parts.draw(document, underway, begun, &mut say)?
    };
    let mut begun = begun;
    if lack.is_some() {
        // Просьба остаётся ждать, а полку за это время могли почистить: стёртое ждёт вместе с недостающим.
        let swept = parts.take_swept(&mut begun.settled, underway);
        begun.left.extend(swept);
    }
    rows.push(row_of(asked.shelf, &begun.settled, begun.left.len()));
    Ok(Course {
        rows,
        lack: lack.map(|lack| (lack, Some(begun))),
        shown,
    })
}

/// `waiting` — сколько кусков осталось ждать вместе с просьбой.
fn row_of(shelf: FramesShelf, settled: &[(i64, Outcome)], waiting: usize) -> Value {
    let count = |is_so: fn(&Outcome) -> bool| {
        let own = settled.iter().filter(|(_, outcome)| is_so(outcome));
        own.count()
    };
    json!({
        "what": shelf.kind(),
        "ready": count(|own| matches!(own, Outcome::Ready(_))),
        "empty": count(|own| matches!(own, Outcome::Empty)),
        "missing": waiting + count(|own| matches!(own, Outcome::Early | Outcome::NoRoom)),
        "failed": count(|own| matches!(own, Outcome::Failed)),
        "outdated": count(|own| matches!(own, Outcome::Outdated)),
    })
}

/// Куски отрезка и то, какими их рисуют.
struct Parts<'a> {
    asked: &'a AskedRange,
    /// От плейхеда до конца, а потом назад от него: ближнее нужнее.
    numbers: Vec<i64>,
    size: PixelSize,
    style: FilmStyle,
}

impl<'a> Parts<'a> {
    fn of(
        work: &Work<'_>,
        asked: &'a AskedRange,
        underway: &Underway<'_>,
    ) -> Result<Self, Refusal> {
        let montage = &work.montage;
        let grid = StackGrid::of(montage);
        let last = asked.range.end.saturating_sub(MediaTime::from_ticks(1));
        let numbers = grid.place(asked.range.start).0..=grid.place(last).0;
        let here = grid.place(work.playhead()).0;
        let (ahead, behind): (Vec<_>, Vec<_>) = numbers.partition(|number| *number >= here);
        let rules = underway.settings().ahead;
        let style = rules.style(&underway.tools().workshop.for_file()?.trials);
        let (size, style) = match asked.shelf {
            FramesShelf::Playback => (rules.frames.frame_size(montage.canvas), style),
            FramesShelf::Originals => (montage.canvas, checking(style)),
        };
        Ok(Self {
            asked,
            numbers: ahead.into_iter().chain(behind.into_iter().rev()).collect(),
            size,
            style,
        })
    }

    fn draw(
        &self,
        document: &Project,
        underway: &Underway<'_>,
        begun: Begun,
        say: &mut dyn FnMut(f32),
    ) -> Result<Drawn, Refusal> {
        // Все куски рисует один помощник: падение считают один раз, а второго кодера в одном процессе не бывает.
        let mut helper = Helper::default();
        let drawn = self.draw_with(&mut helper, (document, underway), begun, say);
        helper.leaves(underway);
        drawn
    }

    fn draw_with(
        &self,
        helper: &mut Helper,
        (document, underway): (&Project, &Underway<'_>),
        begun: Begun,
        say: &mut dyn FnMut(f32),
    ) -> Result<Drawn, Refusal> {
        let calm = underway.settings().calm;
        let pace = match self.asked.shelf {
            // Готовые кадры уступают руке, даже когда о них попросили.
            FramesShelf::Playback => Pace {
                before: calm,
                during: calm,
            },
            FramesShelf::Originals => Pace::ASKED,
        };
        let way = Way {
            document,
            pace,
            underway,
            prints: self.prints_in(&*Self::plan(helper, underway)?),
        };
        let tools = underway.tools();
        let masks = tools.objects.memory().masks();
        let Begun {
            version,
            mut left,
            mut settled,
        } = begun;
        let whole = self.numbers.len().max(1) as f32;
        let drawn = |left, settled, lack| Drawn {
            begun: Begun {
                version,
                left,
                settled,
            },
            lack,
        };
        loop {
            let (seen, arrivals) = (masks.grown(), tools.ahead.known.arrivals());
            let mut early = Vec::new();
            for (at, number) in left.iter().enumerate() {
                let done = settled.len() + early.len();
                let mut say = |share: f32| say((done as f32 + share) / whole);
                match self.draw_one(*number, &way, helper, &mut say)? {
                    Outcome::NoRoom => {
                        let rest = left[at..].iter().copied().chain(early).collect();
                        return Ok(drawn(rest, settled, Some(Lack::Room(arrivals))));
                    }
                    Outcome::Early => early.push(*number),
                    outcome => settled.push((*number, outcome)),
                }
            }
            let swept = self.take_swept(&mut settled, underway);
            if !swept.is_empty() {
                left = swept.into_iter().chain(early).collect();
                continue;
            }
            // Спрашивают в этом порядке: у плёнки, которую больше не делают, новое число уже видно.
            let is_coming = masks.is_any_coming(self.asked.project, version.variant);
            if !early.is_empty() && (is_coming || masks.grown() != seen) {
                return Ok(drawn(early, settled, Some(Lack::Masks(seen))));
            }
            let early = early.into_iter().map(|number| (number, Outcome::Early));
            settled.extend(early);
            return Ok(drawn(Vec::new(), settled, None));
        }
    }

    /// Забирает из готового то, чего на полке уже нет: пока рисовали остальные, её могли почистить. Такие куски рисуют снова.
    fn take_swept(&self, settled: &mut Settled, underway: &Underway<'_>) -> Vec<i64> {
        let ahead = &underway.tools().ahead;
        let shelf = self.asked.shelf;
        let era = ahead.gates.era(shelf.kind());
        ahead.known.frames.look_at(shelf);
        let shelves = ahead.known.frames.shelves();
        let mut swept = Vec::new();
        settled.retain_mut(|(number, outcome)| {
            let Outcome::Ready(written) = outcome else {
                return true;
            };
            let is_there = match written.print {
                Some(print) => shelves.of(shelf).has(print),
                // Каким вышел кусок, знает только помощник: верят ему, пока полку не чистили.
                None => written.era == era,
            };
            if is_there {
                return true;
            }
            if written.era == era {
                // Полки не касались, а куска на ней нет: он не вышел, и снова не выйдет.
                *outcome = Outcome::Failed;
                return true;
            }
            swept.push(*number);
            false
        });
        swept
    }

    fn draw_one(
        &self,
        number: i64,
        way: &Way<'_>,
        helper: &mut Helper,
        say: &mut dyn FnMut(f32),
    ) -> Result<Outcome, Refusal> {
        let underway = way.underway;
        let shelf = self.asked.shelf;
        let mut draw = |piece, helper: &mut Helper| {
            let piece = Arc::new(piece);
            let how = (way.pace, Taken::Asked);
            do_one((&piece, way.document), how, helper, underway, say)
        };
        loop {
            let era = underway.tools().ahead.gates.era(shelf.kind());
            let plan = Self::plan(helper, underway)?;
            let mut print = match self.look_at(number, &plan, &way.prints) {
                Now::Ready(print) => {
                    let print = Some(print);
                    return Ok(Outcome::Ready(Written { print, era }));
                }
                Now::Known(outcome) => return Ok(outcome),
                Now::Missing(print) => print,
            };
            if shelf == FramesShelf::Playback && is_cache_full(underway) {
                return Ok(Outcome::NoRoom);
            }
            let mut ended = draw(self.piece(number, print), helper)?;
            // Пока готовили файлы, монтаж на экране стал другим, а окно его ещё не пересобрало. Каким выйдет кусок, скажет помощник.
            if print.is_some()
                && let Ended::Lost(refusal) = &ended
                && is_about_another_montage(refusal)
            {
                print = None;
                ended = draw(self.piece(number, print), helper)?;
            }
            return Ok(match ended {
                Ended::Ready => Outcome::Ready(Written { print, era }),
                Ended::Empty => Outcome::Empty,
                Ended::TooEarly => Outcome::Early,
                Ended::Lost(_) => Outcome::Failed,
                Ended::Swept => continue,
            });
        }
    }

    fn piece(&self, part: i64, print: Option<StackPrint>) -> Piece {
        let (shelf, size, style) = (self.asked.shelf, self.size, self.style);
        match print {
            Some(print) => Piece::Frames(FrameJob::Render(
                shelf,
                StackOrder {
                    part,
                    print,
                    size,
                    style,
                },
            )),
            None => Piece::UnseenFrames(UnseenPart {
                shelf,
                part,
                size,
                style,
            }),
        }
    }

    /// План монтажа на экране. Пока его считают, ждут: по нему видно, что уже готово. Экрана нет — план пуст.
    fn plan(helper: &mut Helper, underway: &Underway<'_>) -> Result<Arc<FramesPlan>, Refusal> {
        let known = &underway.tools().ahead.known.frames;
        loop {
            if let Some(plan) = known.settled() {
                return Ok(plan);
            }
            if underway.should_stop() {
                return Err(left());
            }
            helper.yields(underway);
            underway.wait_for_news_within(LOOKS_EVERY);
        }
    }

    /// Какими куски были в той версии, о которой просили. Запоминают их все сразу: до последнего дойдут, когда монтаж, может быть, уже поправят.
    fn prints_in(&self, plan: &FramesPlan) -> HashMap<i64, StackPrint> {
        let is_ours = plan.version() == Some(&self.asked.version);
        let numbers = self.numbers.iter().filter(|_| is_ours);
        let prints = numbers.filter_map(|number| Some((*number, plan.part(*number)?.whole)));
        prints.collect()
    }

    /// `prints` — какими куски были в той версии, о которой просили: после правки по ним видно, кого она задела.
    fn look_at(&self, number: i64, plan: &FramesPlan, prints: &HashMap<i64, StackPrint>) -> Now {
        let Some(version) = plan.version() else {
            return Now::Missing(None);
        };
        if *version == self.asked.version {
            let Some(part) = plan.part(number) else {
                return Now::Known(Outcome::Empty);
            };
            let is_ready = match self.asked.shelf {
                FramesShelf::Playback => part.verdict == Verdict::Ready,
                FramesShelf::Originals => part.original == OriginalState::Ready,
            };
            return if is_ready {
                Now::Ready(part.whole)
            } else if part.is_waiting {
                Now::Known(Outcome::Early)
            } else {
                Now::Missing(Some(part.whole))
            };
        }
        let print = prints.get(&number).copied();
        match print {
            Some(print) if version.is_same_montage(&self.asked.version) => {
                if plan.has(print) {
                    Now::Missing(Some(print))
                } else {
                    Now::Known(Outcome::Outdated)
                }
            }
            _ => Now::Missing(None),
        }
    }
}

/// Не вышло потому, что собрал помощник не тот монтаж, о котором его просили.
fn is_about_another_montage(refusal: &Refusal) -> bool {
    let why = crate::engine::refusal::EngineRefusal::NotPlayable.name();
    refusal.details.get("why").and_then(Value::as_str) == Some(why)
}
