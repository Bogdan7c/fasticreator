//! Случайные прогулки по веткам: правят, принимают вверх и вниз, целиком и частями, отменяют чужое по одному и рядами, ходят
//! назад и вперёд. Сколько бы шагов человек ни сделал подряд, его Ctrl+Z возвращает и документ, и начала веток ровно такими,
//! какими они были, а Ctrl+Shift+Z — такими, какими стали.
//!
//! Работу при этом берут по частям, и что не взяли, то сравнение предлагает и дальше. С зерна [`FIRST_MIXING_RUN`] ещё и сводят
//! звук: дорожки глушат, слушают соло, убавляют, кладут на них эффекты и снимают с них последний клип.
//!
//! С зерна [`FIRST_WIDE_RUN`] ещё и сворачивают клипы, в том числе выключенные, показывают то одну ветку, то другую, правят спорное
//! между показом и решением и отменяют ранний приём после поздних. Каждый шаг такой прогулки проходит через файл проекта: его
//! записывают, строго читают и сверяют все ветки, их начала и показанную.
//!
//! Прогонов больше: `FASTICREATOR_RANDOM_EDITS=300 cargo test -p kernel --test branch_walks`.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    Dice,
    branch::everything_of,
    desk::{Client, Desk, MAIN, clips, command, fade, mark, turn},
};
use document::{
    model::project::Project,
    project_file::{AtomicProjectWriter, ProjectRecord, load_document, save_document},
    test_support::TempDir,
};
use kernel::{Moment, Whole};
use protocol::*;
use serde_json::{Value, json};

/// Сколько прогулок сделать, если не сказано иначе.
const USUAL_RUNS: u64 = 12;
/// Сколько раз за прогулку кто-нибудь работает подряд.
const BURSTS: u64 = 12;
/// Сколько клипов делят все: тесно нарочно.
const SHARED_CLIPS: usize = 3;
/// С этого зерна сводят и звук. Прежние остались какими были: на них уже находили ошибки.
const FIRST_MIXING_RUN: u64 = 10_000_000;
/// С этого — сворачивают клипы, выбирают ветку, мешают решать споры и сверяют каждый шаг с файлом.
const FIRST_WIDE_RUN: u64 = 20_000_000;
/// Прогулка, на которой начало перед приёмом сложили заново таким же, а приём, вернувшись, оставил убранную им пустую дорожку.
const REFOLDED: [u64; 1] = [23_000_448];
/// Больше веток рядом на прогулке не заводят.
const MOST_VARIANTS: usize = 4;

fn runs() -> Vec<u64> {
    let Ok(asked) = std::env::var("FASTICREATOR_RANDOM_EDITS") else {
        let mixing = FIRST_MIXING_RUN..FIRST_MIXING_RUN + USUAL_RUNS;
        let wide = FIRST_WIDE_RUN..FIRST_WIDE_RUN + USUAL_RUNS;
        let every = (0..USUAL_RUNS).chain(mixing).chain(wide);
        return every.chain(REFOLDED).collect();
    };
    let number = |text: &str| -> u64 { text.trim().parse().unwrap() };
    let asked = match asked.split_once("..") {
        Some((from, to)) => number(from)..number(to),
        None => 0..number(&asked),
    };
    asked.collect()
}

/// Документ ветки и начала всех, какими их записали бы в файл.
#[derive(Clone, Debug, PartialEq)]
struct Scene {
    document: Project,
    bases: Vec<(u64, Project)>,
}

struct Walk {
    desk: Desk,
    people: Vec<Client>,
    clips: Vec<String>,
    dice: Dice,
    keys: u64,
    run: u64,
    file: File,
    early: u64,
    disturbed: u64,
}

/// Файл проекта, через который проходит каждый шаг.
struct File {
    folder: TempDir,
    /// Что в него легло в прошлый раз: то же самое второй раз не пишут.
    written: Option<Moment>,
}

impl File {
    fn new() -> Self {
        Self {
            folder: TempDir::new("branch-walk"),
            written: None,
        }
    }

    /// Проект, записанный и прочитанный заново. `None` — с прошлого раза в нём ничего не поменялось.
    fn round_trip(&mut self, (whole, at): &(Whole, Moment)) -> Option<Whole> {
        if self.written.replace(*at) == Some(*at) {
            return None;
        }
        let path = self.folder.path().join("walk.fcreator");
        let record = ProjectRecord::of_project(&whole.document, None);
        let record = record.with_variants(&whole.variants);
        save_document(record, &path, &AtomicProjectWriter::new()).unwrap();
        let loaded = load_document(&path).unwrap();
        Some(Whole {
            document: loaded.document,
            variants: loaded.variants,
        })
    }
}

fn picks_of(found: &[Difference], side: Side) -> Vec<Unit> {
    let own = found.iter().filter(|one| one.side == side);
    own.map(|one| one.unit.clone()).collect()
}

/// Сколько чего удалось: прогулка, на которой ни разу не отменяли принятого, ничего не проверила бы.
#[derive(Debug, Default)]
struct Tally {
    accepted: u64,
    reverted: u64,
    returned: u64,
    /// Только на широких прогулках: отменённые приёмы, после которых были и другие, и споры, поправленные перед решением.
    early: u64,
    disturbed: u64,
}

impl Walk {
    fn new(run: u64) -> Self {
        let desk = Desk::new();
        let people = vec![desk.owner(), desk.editor("ann"), desk.editor("bob")];
        let clips = clips(&desk.document());
        people[1].branch("first");
        Self {
            clips: clips.into_iter().take(SHARED_CLIPS).collect(),
            people,
            desk,
            dice: Dice::new(run + 1),
            keys: 0,
            run,
            file: File::new(),
            early: 0,
            disturbed: 0,
        }
    }

    const fn is_wide(&self) -> bool {
        self.run >= FIRST_WIDE_RUN
    }

    /// Проект, каким он ляжет в файл, из файла возвращается таким же: главная, все ветки, их начала и показанная.
    fn check_the_file(&mut self) {
        if !self.is_wide() {
            return;
        }
        let kept = self.desk.host.work();
        let Some(read) = self.file.round_trip(&kept) else {
            return;
        };
        let (Whole { document, variants }, run) = (kept.0, self.run);
        assert_eq!(read.variants.shown, variants.shown, "прогон {run}");
        assert_eq!(read.variants.next, variants.next, "прогон {run}");
        assert!(read.document == document, "прогон {run}: главная из файла");
        assert_eq!(read.variants.list.len(), variants.list.len());
        for (read, own) in read.variants.list.iter().zip(&variants.list) {
            let name = &own.name;
            assert!(
                read.base == own.base,
                "прогон {run}: начало {name} из файла"
            );
            assert!(
                read.document == own.document,
                "прогон {run}: {name} из файла"
            );
            assert_eq!(read, own, "прогон {run}");
        }
    }

    fn key(&mut self) -> String {
        self.keys += 1;
        format!("key {}", self.keys)
    }

    fn roll(&mut self, sides: usize) -> usize {
        usize::try_from(self.dice.below(sides as u64)).unwrap()
    }

    fn variants(&self) -> Vec<(VariantId, Option<VariantId>)> {
        let list = self.people[0].list().into_iter();
        list.map(|own| (own.id, own.parent)).collect()
    }

    fn scene(&self, variant: VariantId) -> Scene {
        let (whole, _) = self.desk.host.work();
        let list = whole.variants.list;
        let own = list.iter().find(|own| own.id == variant.0);
        Scene {
            document: own.map_or(whole.document, |own| own.document.clone()),
            bases: list.into_iter().map(|own| (own.id, own.base)).collect(),
        }
    }

    /// Сводит звук в ветке: крутит дорожку, снимает с неё всё или возвращает на неё клип с другой.
    fn mix(&mut self, variant: VariantId) -> Option<Command> {
        let owner = &self.people[0];
        let rows = |query: &str| -> Vec<Value> {
            let page = owner.read_in(variant, query, json!({})).unwrap();
            page.items.as_array().unwrap().clone()
        };
        let mut tracks = rows("track.list");
        tracks.retain(|track| track["kind"] == "audio");
        let mut clips = rows("clip.list");
        clips.retain(|clip| tracks.iter().any(|track| track["track"] == clip["track"]));
        if tracks.is_empty() {
            return None;
        }
        let track = tracks[self.roll(tracks.len())]["track"].clone();
        let on = self.roll(2) == 0;
        let volume = [-6.0, 0.0, 3.0][self.roll(3)];
        Some(match self.roll(8) {
            0 => command("track.set_muted", json!({ "track": track, "muted": on })),
            1 => command("track.set_solo", json!({ "track": track, "solo": on })),
            2 | 3 => {
                let input = json!({ "track": track, "volume": volume });
                command("track.set_volume", input)
            }
            4 => {
                let kind = json!({ "named": { "name": "high_pass" } });
                command("track.add_effect", json!({ "track": track, "kind": kind }))
            }
            5 | 6 => {
                clips.retain(|clip| clip["track"] == track);
                let own: Vec<_> = clips.iter().map(|clip| clip["clip"].clone()).collect();
                command(
                    "clip.delete",
                    json!({ "clips": own, "links": "ignore_links" }),
                )
            }
            _ => {
                let clip = clips.get(self.roll(clips.len().max(1)))?["clip"].clone();
                let start = format!("{}s", self.roll(60));
                command(
                    "clip.move",
                    json!({ "clip": clip, "to": track, "start": start }),
                )
            }
        })
    }

    /// Сворачивает один или два клипа в графику, иногда сперва выключив их, или возвращает содержимое на место. Соло на дорожке с
    /// такой графикой ничего не глушит, а правила у документа, у слияния и у файла обязаны сойтись и на ней.
    fn fold(&mut self, variant: VariantId) -> Option<Vec<Command>> {
        let page = self.people[0].read_in(variant, "clip.list", json!({}));
        let clips = page.unwrap().items.as_array().unwrap().clone();
        let own = clips.get(self.roll(clips.len().max(1)))?.clone();
        let mut chosen = vec![own["clip"].clone()];
        let beside = clips[self.roll(clips.len())]["clip"].clone();
        if self.roll(3) == 0 && beside != chosen[0] {
            chosen.push(beside);
        }
        let links = ["preserve_links", "ignore_links"][self.roll(2)];
        let on = self.roll(2) == 0;
        let enable = |on: bool| {
            let input = json!({ "clips": chosen, "enabled": on, "links": links });
            command("clip.set_enabled", input)
        };
        let input = json!({ "clips": chosen, "links": links });
        let solo = json!({ "track": own["track"], "solo": on });
        Some(match self.roll(8) {
            0 => vec![enable(on)],
            1 => vec![command("graphic.break_apart", input)],
            2 => vec![command("track.set_solo", solo)],
            3 | 4 => vec![command("graphic.fold", input)],
            _ => vec![enable(false), command("graphic.fold", input)],
        })
    }

    /// Правки одной посылки: обычно она из одной.
    fn package(&mut self, variant: VariantId) -> Vec<Command> {
        let is_folding = self.is_wide() && self.roll(4) == 0;
        let folded = is_folding.then(|| self.fold(variant)).flatten();
        folded.unwrap_or_else(|| vec![self.work(variant)])
    }

    /// Что сделать в ветке.
    fn work(&mut self, variant: VariantId) -> Command {
        let is_mixing = self.run >= FIRST_MIXING_RUN && self.roll(2) == 0;
        let mixed = is_mixing.then(|| self.mix(variant)).flatten();
        mixed.unwrap_or_else(|| self.change())
    }

    /// Значений мало нарочно: одинаковое в двух ветках должно встречаться часто.
    fn change(&mut self) -> Command {
        let at = self.roll(self.clips.len());
        let clip = self.clips[at].clone();
        let value = [10.0, 20.0, 40.0][self.roll(3)];
        match self.roll(5) {
            0..2 => fade(&clip, value),
            2..4 => turn(&clip, value),
            _ => mark(self.dice.below(400) as f64 / 10.0),
        }
    }

    /// Второй маркер на то же место не ставят, и занятое место не занимают. А понимать правку ядро обязано любую.
    fn try_edit(&self, who: usize, variant: VariantId, key: &str, change: Vec<Command>) {
        let done = self.people[who].send_in(variant, key, change.clone());
        if let Err(refusal) = done {
            let unread = [RefusalCode::Malformed, RefusalCode::UnknownOperation];
            assert!(!unread.contains(&refusal.code), "{change:?}: {refusal:?}");
        }
    }

    /// Чья-нибудь правка в любой ветке, кроме `except`.
    fn edit_beside(&mut self, except: VariantId) {
        let mut others = self.variants();
        others.retain(|(variant, _)| *variant != except);
        let (variant, _) = others[self.roll(others.len())];
        let who = self.roll(self.people.len());
        let (key, change) = (self.key(), self.package(variant));
        self.try_edit(who, variant, &key, change);
    }

    /// Спор показали, а пока решали, в `into` спорное поправили ещё раз. Отдаёт то, что поправили.
    fn disturb(&mut self, into: VariantId, found: &[Difference]) -> Option<Unit> {
        let is_knob = |one: &&Difference| {
            let part = one.unit.part.as_deref();
            let is_look = matches!(part, Some("look.opacity" | "look.rotation"));
            let is_shared = self.clips.contains(&one.unit.object.to_string());
            one.side == Side::Dispute && is_look && is_shared
        };
        let units = found.iter().filter(is_knob).map(|one| one.unit.clone());
        let units: Vec<_> = units.collect();
        let unit = units.get(self.roll(units.len().max(1)))?.clone();
        // Такого значения на прогулке больше никто не ставит: спор остаётся спором.
        let value = 50.0 + self.roll(40) as f64;
        let clip = unit.object.to_string();
        let change = match unit.part.as_deref() {
            Some("look.opacity") => fade(&clip, value),
            _ => turn(&clip, value),
        };
        let (who, key) = (self.roll(self.people.len()), self.key());
        let was = self.people[who].revision_of(into);
        let done = self.people[who].send_in(into, &key, vec![change]);
        // Там могло уже стоять ровно это число, с прошлого такого раза: тогда ничего и не поменяли.
        done.is_ok_and(|done| done.revision != was).then_some(unit)
    }

    /// Принимает в `into` работу соседней ветки: всю, часть или всё, кроме части. Споры иногда решает сам.
    fn accept(&mut self, who: usize, into: VariantId) -> bool {
        let list = self.variants();
        let parent = list.iter().find(|own| own.0 == into).and_then(|own| own.1);
        let children = list.iter().filter(|own| own.1 == Some(into));
        let near: Vec<_> = children.map(|own| own.0).chain(parent).collect();
        let Some(from) = near.get(self.roll(near.len().max(1))).copied() else {
            return false;
        };
        // Сравнивают всегда выросшую с родителем: свежее из него — это «наше».
        let child = if parent == Some(from) { into } else { from };
        let side = if child == from {
            Side::Theirs
        } else {
            Side::Ours
        };
        let seen = self.people[0].compare_whole(child);
        // Решают о том, что видели: чьё из двух сравнённых берут, та версия и называется первой.
        let (at, into_at) = if child == from {
            (seen.theirs.revision, seen.ours.revision)
        } else {
            (seen.ours.revision, seen.theirs.revision)
        };
        let found = seen.differences;
        let picks: Vec<_> = found.iter().filter(|one| one.side == side).collect();
        let pick = (!picks.is_empty()).then(|| picks[self.roll(picks.len())].unit.clone());
        let choice = match (self.roll(4), pick) {
            (0, Some(pick)) => Choice::Only(vec![Pick::Part(pick)]),
            (1, Some(pick)) => Choice::Except(vec![Pick::Part(pick)]),
            _ => Choice::Everything,
        };
        let disputes = found.iter().filter(|one| one.side == Side::Dispute);
        let prevails = disputes.map(|one| Pick::Part(one.unit.clone())).collect();
        let work = AcceptWork {
            into: Some(into),
            choice,
            ..everything_of(from)
        };
        let work = if who == 0 && self.roll(2) == 0 {
            AcceptWork {
                at: Some(at),
                into_at: Some(into_at),
                prevails,
                ..work
            }
        } else {
            work
        };
        let is_disturbed = self.is_wide() && !work.prevails.is_empty() && self.roll(3) == 0;
        let late = is_disturbed.then(|| self.disturb(into, &found)).flatten();
        self.disturbed += u64::from(late.is_some());
        let key = self.key();
        let Ok(done) = self.people[who].accept(&key, &work) else {
            return false;
        };
        if let Some(late) = late {
            let is_late = |own: &Unit| own.object == late.object && own.part == late.part;
            assert!(
                !done.overruled.iter().any(is_late),
                "прогон {}: решили за человека: {late:?}",
                self.run
            );
        }
        self.check_the_rest(child, picks_of(&found, side), &done.taken);
        true
    }

    /// Часть, которую предложило сравнение и не взяло принятие, оно предлагает и дальше: сама она или спор о ней.
    fn check_the_rest(&self, child: VariantId, offered: Vec<Unit>, taken: &[Unit]) {
        let found = self.people[0].compare(child);
        let gone = |object: &ObjectId| {
            // Дорожка, с которой в работе унесли последний клип, ушла сама: осталась она у принявшего — ждать тут нечего.
            let is_track = matches!(object, ObjectId::Track(_));
            is_track && {
                let input = json!({ "object": object });
                self.people[0].read_in(child, "object.get", input).is_err()
            }
        };
        for unit in offered {
            // Место в принятом названо той веткой, из которой взяли, а в сравнении — выросшей.
            let is_same = |own: &Unit| own.object == unit.object && own.part == unit.part;
            // О споре говорят один раз, и второе, из-за чего он вышел, названо рядом.
            let is_offered = |one: &Difference| {
                let because = one.because_of.as_ref();
                let mut named = because.into_iter().chain([&one.unit]);
                one.side != Side::Same && named.any(|own| own.object == unit.object)
            };
            let is_told = taken.iter().any(is_same) || found.iter().any(is_offered);
            assert!(
                is_told || gone(&unit.object),
                "прогон {}: {unit:?} не взяли, и больше не предлагают: {found:#?}",
                self.run
            );
        }
    }

    /// Владелец отменяет чужую работу: одну правку или ряд. Своей не трогает: обращённая так, из его Ctrl+Z она ушла бы.
    fn revert(&mut self, variant: VariantId) -> bool {
        let past = self.people[0].past(variant);
        let standing: Vec<_> = past
            .iter()
            .filter(|edit| edit.is_standing && !edit.is_yours)
            .collect();
        if standing.is_empty() {
            return false;
        }
        // Ближние чаще: за дальние почти всегда что-нибудь держится.
        let mut at = self.roll(standing.len().min(4));
        let mut is_early = false;
        if self.is_wide() && self.roll(2) == 0 {
            // Приём, после которого было ещё что-то принято.
            let taken = standing.iter().enumerate().skip(1);
            let taken = taken.filter(|(_, edit)| edit.from_variant.is_some());
            let taken: Vec<_> = taken.map(|(at, _)| at).collect();
            if let Some(early) = taken.get(self.roll(taken.len().max(1))) {
                (at, is_early) = (*early, true);
            }
        }
        let edit = (variant, standing[at].revision);
        let reach = [Reach::ThisEdit, Reach::FromHereOn][self.roll(2)];
        let key = self.key();
        let is_done = self.people[0].revert(&key, edit, reach).is_ok();
        self.early += u64::from(is_done && is_early);
        is_done
    }

    /// Кто-нибудь идёт по своей истории назад или вперёд, хотя после его работы была и чужая.
    fn wander(&mut self) {
        let list = self.variants();
        let (variant, _) = list[self.roll(list.len())];
        let who = self.roll(self.people.len());
        let is_back = self.roll(3) != 0;
        for _ in 0..=self.roll(3) {
            let (key, person) = (self.key(), &self.people[who]);
            let done = if is_back {
                person.undo_in(variant, &key)
            } else {
                person.redo_in(variant, &key)
            };
            if done.is_err() {
                return;
            }
            self.check_the_file();
        }
    }

    /// Человек смотрит то одну ветку, то другую. Файл откроется на той, что показана.
    fn look_around(&mut self) {
        let list = self.variants();
        let (variant, _) = list[self.roll(list.len())];
        let key = self.key();
        self.people[0].choose(&key, variant).unwrap();
    }

    /// Один человек делает подряд несколько дел в одной ветке, а рядом тем временем правят другие. Потом он идёт назад и снова
    /// вперёд.
    fn burst(&mut self, tally: &mut Tally) {
        let list = self.variants();
        let (variant, _) = list[self.roll(list.len())];
        let who = self.roll(self.people.len());
        let mut scenes = vec![self.scene(variant)];
        for _ in 0..=self.roll(4) {
            if self.roll(2) == 0 {
                self.edit_beside(variant);
            }
            let was = self.people[0].revision_of(variant);
            let disturbed = self.disturbed;
            match self.roll(6) {
                0..3 => tally.accepted += u64::from(self.accept(who, variant)),
                3 if who == 0 => tally.reverted += u64::from(self.revert(variant)),
                _ => {
                    let (key, change) = (self.key(), self.package(variant));
                    self.try_edit(who, variant, &key, change);
                }
            }
            self.check_the_file();
            if self.disturbed != disturbed {
                // Рядом с этим шагом лёг чужой: назад к прежнему виду отсюда уже не вернуться, и счёт шагов начинается заново.
                scenes.clear();
            } else if self.people[0].revision_of(variant) == was {
                // Документ прежний, и записи в истории нет. Начало при этом могло сдвинуться: обе стороны сделали одно и то же.
                scenes.pop();
            }
            scenes.push(self.scene(variant));
        }
        let steps = scenes.len() - 1;
        for round in 0..=self.roll(2) {
            for at in (0..steps).rev() {
                let key = self.key();
                let undone = self.people[who].undo_in(variant, &key);
                assert!(undone.is_ok(), "прогон {}: {undone:?}", self.run);
                let message = format!("прогон {}, круг {round}, назад к {at}", self.run);
                self.check(variant, &scenes[at], &message);
                self.check_the_file();
            }
            for (at, scene) in scenes.iter().enumerate().skip(1) {
                let key = self.key();
                let redone = self.people[who].redo_in(variant, &key);
                assert!(redone.is_ok(), "прогон {}: {redone:?}", self.run);
                let message = format!("прогон {}, круг {round}, вперёд к {at}", self.run);
                self.check(variant, scene, &message);
                self.check_the_file();
            }
            tally.returned += steps as u64;
        }
        // Часть остаётся отменённой: следующие дела встретят и такую историю.
        for _ in 0..self.roll(steps + 1) {
            let key = self.key();
            self.people[who].undo_in(variant, &key).unwrap();
        }
    }

    fn check(&self, variant: VariantId, wanted: &Scene, message: &str) {
        let now = self.scene(variant);
        assert!(now.document == wanted.document, "{message}: документ");
        for (now, wanted) in now.bases.iter().zip(&wanted.bases) {
            assert_eq!(now.0, wanted.0, "{message}");
            assert!(now.1 == wanted.1, "{message}: начало ветки {}", now.0);
        }
    }

    fn grow(&mut self) {
        let list = self.variants();
        if list.len() >= MOST_VARIANTS {
            return;
        }
        let (parent, _) = list[self.roll(list.len())];
        let who = self.roll(self.people.len());
        let key = self.key();
        let input = serde_json::json!({ "name": key, "parent": parent });
        self.people[who].make_as(&key, input).unwrap();
    }
}

#[test]
fn random_steps_back_return_the_document_and_every_base() {
    let mut tally = Tally::default();
    for run in runs() {
        let mut walk = Walk::new(run);
        for _ in 0..BURSTS {
            if walk.roll(4) == 0 {
                walk.grow();
            }
            walk.edit_beside(MAIN);
            if walk.is_wide() {
                walk.look_around();
                walk.wander();
            }
            walk.burst(&mut tally);
        }
        tally.early += walk.early;
        tally.disturbed += walk.disturbed;
    }
    if std::env::var_os("FASTICREATOR_RANDOM_EDITS").is_some() {
        println!("{tally:?}");
    }
    assert!(tally.accepted > 0, "{tally:?}");
    assert!(tally.reverted > 0, "{tally:?}");
    assert!(tally.returned > 0, "{tally:?}");
}
