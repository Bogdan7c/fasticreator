//! Случайные права: гостю открыто то одно, то другое, то в одной ветке, то в нескольких, и посреди дела это меняется. Рядом
//! работают люди, которым можно всё, и каждый их титр, имя ветки и имя записи — приметное слово.
//!
//! Что бы гость ни сделал, в пришедшем к нему нет ни слова из закрытых веток, ни их номеров, правит он только то, что ему
//! разрешено, и чужих слов туда, где сам их прочёл бы, не переносит. Права здесь считает сама проверка, ядра она не спрашивает.
//!
//! Прогонов больше: `FASTICREATOR_RANDOM_EDITS=300 cargo test -p kernel --test branch_veils`.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    Dice, EVERY_TOPIC, allow,
    branch::{everything_of, package_in},
    desk::{Client, Desk, MAIN, clips, command, fade, turn},
    grant,
};
use document::model::project::Project;
use protocol::*;
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

const USUAL_RUNS: u64 = 12;
const STEPS: usize = 40;
const MOST_VARIANTS: usize = 5;
/// С этого начинается каждое приметное слово. В самих документах и в языке ядра такого нет.
const MARK: &str = "qx";
/// Ветки с таким номером не бывает: ответ о закрытой сверяют с ответом о ней.
const ABSENT: VariantId = VariantId(7_777);
/// Права, от которых здесь что-то зависит.
const PLAYED: [Right; 5] = [
    Right::ReadProject,
    Right::ReadContent,
    Right::EditOwnVariant,
    Right::EditDirectly,
    Right::Merge,
];

type Words = BTreeSet<String>;

fn runs() -> std::ops::Range<u64> {
    let Ok(asked) = std::env::var("FASTICREATOR_RANDOM_EDITS") else {
        return 0..USUAL_RUNS;
    };
    let number = |text: &str| -> u64 { text.trim().parse().unwrap() };
    match asked.split_once("..") {
        Some((from, to)) => number(from)..number(to),
        None => 0..number(&asked),
    }
}

/// Приметные слова в тексте.
fn words_in(text: &str) -> Words {
    let parts = text.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words = parts.filter(|part| part.starts_with(MARK) && part.len() > MARK.len());
    words.map(str::to_owned).collect()
}

/// Номера веток, названные в сообщении где угодно.
fn variants_in(message: &Value, found: &mut BTreeSet<u64>) {
    const NAMES: [&str; 6] = [
        "variant",
        "parent",
        "from",
        "into",
        "from_variant",
        "variants",
    ];
    match message {
        Value::Array(list) => list.iter().for_each(|own| variants_in(own, found)),
        Value::Object(fields) => {
            for (name, own) in fields {
                if NAMES.contains(&name.as_str()) {
                    found.extend(own.as_u64());
                }
                variants_in(own, found);
            }
        }
        _ => {}
    }
}

struct Veil {
    desk: Desk,
    people: Vec<Client>,
    guest: Client,
    grants: Vec<Grant>,
    /// Ветки, которые завёл гость.
    owned: BTreeSet<VariantId>,
    /// Все слова, которые когда-либо стояли в ветке: прежние её версии читают так же, как нынешнюю.
    words: BTreeMap<VariantId, Words>,
    seen: BTreeMap<VariantId, Project>,
    /// Прежние просьбы гостя: их он иногда повторяет слово в слово.
    sent: Vec<Request>,
    clips: Vec<String>,
    title: String,
    dice: Dice,
    keys: u64,
    told: String,
    tally: Tally,
}

/// Сколько чего случилось: прогон, где гостю всё закрыто, ничего не проверил бы.
#[derive(Debug, Default)]
struct Tally {
    changed: u64,
    refused: u64,
    words: u64,
    closed: u64,
}

impl Veil {
    fn new(run: u64) -> Self {
        let desk = Desk::new();
        let clips = clips(&desk.document());
        let titles = desk.owner().read("clip.list", json!({ "kind": "text" }));
        let title = titles.unwrap().items[0]["clip"]
            .as_str()
            .unwrap()
            .to_owned();
        let guest = desk.join("guest", Vec::new());
        Self {
            people: vec![desk.owner(), desk.editor("ann")],
            guest,
            desk,
            grants: Vec::new(),
            owned: BTreeSet::new(),
            words: BTreeMap::new(),
            seen: BTreeMap::new(),
            sent: Vec::new(),
            clips,
            title,
            dice: Dice::new(run + 1),
            keys: 0,
            told: format!("прогон {run}\n"),
            tally: Tally::default(),
        }
    }

    fn key(&mut self) -> String {
        self.keys += 1;
        format!("key {}", self.keys)
    }

    fn word(&mut self) -> String {
        self.keys += 1;
        format!("{MARK}{}", self.keys)
    }

    fn roll(&mut self, sides: usize) -> usize {
        usize::try_from(self.dice.below(sides as u64)).unwrap()
    }

    fn list(&self) -> Vec<Variant> {
        self.people[0].list()
    }

    fn any_variant(&mut self) -> VariantId {
        let list = self.list();
        list[self.roll(list.len())].id
    }

    /// Разрешено ли это гостю в этой ветке: решает первая подошедшая выдача.
    fn may(&self, right: Right, variant: VariantId) -> bool {
        let mut fits = self.grants.iter().filter(|grant| {
            let variants = &grant.scope.variants;
            grant.right == right && (variants.is_empty() || variants.contains(&variant))
        });
        let first = fits.next();
        first.is_some_and(|grant| grant.decision == Decision::Allow)
    }

    fn sees(&self, variant: VariantId) -> bool {
        self.may(Right::ReadProject, variant)
    }

    fn reads(&self, variant: VariantId) -> bool {
        self.sees(variant) && self.may(Right::ReadContent, variant)
    }

    fn edits(&self, variant: VariantId) -> bool {
        let is_home = self.owned.contains(&variant) && self.may(Right::EditOwnVariant, variant);
        is_home || self.may(Right::EditDirectly, variant)
    }

    /// Знает ли гость об этой ветке. Кому дали править её или принимать в неё вслепую, тот знает, что она есть, и спор назовёт ему
    /// место, но не значения.
    fn knows(&self, variant: VariantId) -> bool {
        self.sees(variant) || self.edits(variant) || self.may(Right::Merge, variant)
    }

    /// Слова, которые гостю можно прочесть сейчас.
    fn open_words(&self) -> Words {
        let open = self
            .words
            .iter()
            .filter(|(variant, _)| self.reads(**variant));
        open.flat_map(|(_, words)| words.iter().cloned()).collect()
    }

    /// Запоминает слова, которые появились в ветках, и отдаёт те, что пришли туда только что.
    fn note_words(&mut self) -> BTreeMap<VariantId, Words> {
        let (whole, _) = self.desk.host.work();
        let list = whole.variants.list.into_iter();
        let grown = list.map(|own| (VariantId(own.id), own.document));
        let documents: Vec<_> = std::iter::once((MAIN, whole.document))
            .chain(grown)
            .collect();
        let mut fresh = BTreeMap::new();
        for (variant, document) in documents {
            let mut words = Words::new();
            if self.seen.get(&variant) != Some(&document) {
                words = words_in(&format!("{document:?}"));
                self.seen.insert(variant, document);
            }
            let labels = self.people[0].past(variant).into_iter();
            words.extend(
                labels
                    .filter_map(|edit| edit.label)
                    .flat_map(|label| words_in(&label)),
            );
            let known = self.words.entry(variant).or_default();
            let new: Words = words.difference(known).cloned().collect();
            known.extend(new.iter().cloned());
            fresh.insert(variant, new);
        }
        for own in self.list() {
            let name = words_in(&own.name.unwrap_or_default());
            self.words.entry(own.id).or_default().extend(name);
        }
        fresh
    }

    /// Права меняются: каждому виду — нигде, всюду, в нескольких ветках или всюду, кроме одной.
    fn change_rights(&mut self) {
        let variants: Vec<_> = self.list().iter().map(|own| own.id).collect();
        let mut grants = Vec::new();
        for right in PLAYED {
            let some: Vec<_> = variants
                .iter()
                .copied()
                .filter(|_| self.dice.below(2) == 0)
                .collect();
            let scoped = |decision| Grant {
                scope: Scope {
                    variants: some.clone(),
                    ..Scope::default()
                },
                ..grant(right, decision)
            };
            // Пустой список веток значил бы «всюду».
            match self.dice.below(6) {
                0 => {}
                1..=2 if !some.is_empty() => grants.push(scoped(Decision::Allow)),
                3 if !some.is_empty() => grants.extend([scoped(Decision::Deny), allow(right)]),
                _ => grants.push(allow(right)),
            }
        }
        self.told.push_str(&format!("права {grants:?}\n"));
        let connector = common::connector("guest");
        // Право на ветку без подписи проекта не действует: гость читал бы меньше, чем думает проверка.
        let signed = self.desk.host.signed(grants.clone());
        self.desk
            .host
            .set_rights(&connector, common::rights(signed));
        self.grants = grants;
        // Отозванное право обрывает и подписку.
        let asked = Request::Subscribe(Subscribe {
            topics: EVERY_TOPIC.to_vec(),
            after: None,
        });
        self.guest.ask(asked);
    }

    /// Человек, которому можно всё, делает что-нибудь в случайной ветке.
    fn work_beside(&mut self) {
        let who = self.roll(self.people.len());
        let variant = self.any_variant();
        let (key, word) = (self.key(), self.word());
        let person = self.people[who].clone();
        let clip = self.dice.pick(&self.clips).unwrap().clone();
        let list = self.list();
        let parent = list
            .iter()
            .find(|own| own.id == variant)
            .and_then(|own| own.parent);
        match self.roll(9) {
            0..3 => {
                let write = json!({ "clip": self.title, "text": word });
                let mut edit = package_in(
                    variant,
                    &key,
                    person.revision_of(variant),
                    vec![command("title.write", write)],
                );
                let label = self.word();
                // Набор одного автора складывается в одну запись, и в истории остаётся первое имя, а новость скажет это.
                self.words.entry(variant).or_default().insert(label.clone());
                edit.label = Some(label);
                person.edit(edit).unwrap();
            }
            3 => {
                let _ = person.send_in(variant, &key, vec![turn(&clip, 20.0), fade(&clip, 30.0)]);
            }
            4 if list.len() < MOST_VARIANTS => {
                let input = json!({ "name": word, "parent": variant });
                person.make_as(&key, input).unwrap();
            }
            5 if parent.is_some() => {
                let at = person.revision_of(variant);
                let input = json!({ "variant": variant, "name": word, "at": at });
                person.act(&key, "variant.rename", input).unwrap();
            }
            6 | 7 if parent.is_some() => {
                let work = AcceptWork {
                    label: (self.roll(2) == 0).then(|| word.clone()),
                    ..everything_of(variant)
                };
                let _ = person.accept(&key, &work);
            }
            8 if list.len() > 2 => {
                let _ = person.drop_branch(&key, variant);
            }
            _ => {
                let _ = person.undo_in(variant, &key);
            }
        }
        self.told
            .push_str(&format!("рядом {who} {variant:?} {key} {word}\n"));
    }

    /// О чём гость просит на этот раз. Ветку он называет любую, хоть закрытую.
    fn wish(&mut self) -> Request {
        if !self.sent.is_empty() && self.roll(5) == 0 {
            return self.dice.pick(&self.sent).unwrap().clone();
        }
        let variant = self.any_variant();
        let other = self.any_variant();
        let operation = common::operation(&self.key());
        let clip = self.dice.pick(&self.clips).unwrap().clone();
        // Версию он берёт оттуда же, откуда взял бы кто угодно: из ответа или наугад.
        let revision = self.people[0].revision_of(variant);
        let past = self.people[0].past(variant);
        let edit = past.first().map_or(revision, |edit| edit.revision);
        let read = |query: &str, input: Value| {
            Request::Read(Read {
                query: query.to_owned(),
                input,
                place: Place::root(variant),
                state: DocumentState::Confirmed,
                at: None,
                page: None,
            })
        };
        let act = |action: &str, input: Value| {
            Request::Act(Action {
                operation: operation.clone(),
                seen: Some(EventNumber(0)),
                action: action.to_owned(),
                input,
            })
        };
        let mode = ["apply", "dry_run"][self.roll(2)];
        match self.roll(14) {
            0 => read("variant.list", json!({})),
            1 | 2 => read("variant.compare", json!({ "with": other })),
            3 => read("history.list", json!({})),
            4 => read("object.get", json!({ "object": self.title })),
            5 => read("project.get", json!({})),
            6 | 7 => act(
                "variant.accept",
                json!({ "from": variant, "into": other, "mode": mode }),
            ),
            8 => act("variant.make", json!({ "name": "Mine", "parent": variant })),
            9 => act("variant.remove", json!({ "variant": variant })),
            10 => act(
                "history.revert",
                json!({ "variant": variant, "edit": edit, "mode": mode }),
            ),
            11 => act("variant.choose", json!({ "variant": variant })),
            12 => Request::Undo {
                operation,
                variant,
                expected: revision,
            },
            _ => {
                // Просьба от старой версии: спор рассказал бы, что там поменяли.
                let first = past.last().map_or(revision, |edit| edit.revision);
                let expected = [revision, first][self.roll(2)];
                let words = command("title.write", json!({ "clip": self.title, "text": "Mine" }));
                let change = [turn(&clip, 10.0), fade(&clip, 60.0), words][self.roll(3)].clone();
                Request::Edit(package_in(
                    variant,
                    operation.as_str(),
                    expected,
                    vec![change],
                ))
            }
        }
    }

    fn ask_and_check(&mut self) {
        let request = self.wish();
        self.told.push_str(&format!("гость {request:?}\n"));
        let before: BTreeMap<_, _> = self
            .list()
            .into_iter()
            .map(|own| (own.id, own.revision))
            .collect();
        let open = self.open_words();
        let answer = self.guest.ask(request.clone());
        if !matches!(request, Request::Read(_)) {
            self.sent.push(request.clone());
        }
        self.tally.refused += u64::from(matches!(answer, ServerMessage::Refused { .. }));
        self.check_message(&answer, &open);
        let after: BTreeMap<_, _> = self
            .list()
            .into_iter()
            .map(|own| (own.id, own.revision))
            .collect();
        for (variant, revision) in &after {
            match before.get(variant) {
                Some(was) if was == revision => {}
                Some(_) => {
                    self.tally.changed += 1;
                    self.check_change(&request, *variant);
                }
                None => {
                    assert!(self.sees_all_of(&request), "{}", self.told);
                    self.owned.insert(*variant);
                }
            }
        }
        for gone in before.keys().filter(|variant| !after.contains_key(variant)) {
            assert!(
                self.owned.contains(gone),
                "{}чужую ветку убрал гость",
                self.told
            );
            self.tally.changed += 1;
        }
        // Чужое слово не появилось там, где гость его прочёл бы, если прежде оно было ему закрыто.
        for (variant, fresh) in self.note_words() {
            if self.reads(variant) {
                let carried: Vec<_> = fresh.difference(&open).collect();
                assert!(
                    carried.is_empty(),
                    "{}перенёс {carried:?} в {variant:?}",
                    self.told
                );
            }
        }
    }

    /// Ветку заводят от той, что видно.
    fn sees_all_of(&self, request: &Request) -> bool {
        let Request::Act(action) = request else {
            return false;
        };
        let parent = action.input["parent"].as_u64().map_or(MAIN, VariantId);
        self.sees(parent)
    }

    fn check_change(&self, request: &Request, variant: VariantId) {
        let is_accepted =
            matches!(request, Request::Act(action) if action.action == "variant.accept");
        // Принимать разрешает своё право, а свежее из родителя в свою ветку берут как правят её.
        let is_allowed = self.edits(variant) || (is_accepted && self.may(Right::Merge, variant));
        assert!(is_allowed, "{}поправил {variant:?}", self.told);
    }

    fn check_message(&mut self, message: &impl Serialize, open: &Words) {
        let message = serde_json::to_value(message).unwrap();
        let words = words_in(&message.to_string());
        let secret: Vec<_> = words.difference(open).collect();
        assert!(
            secret.is_empty(),
            "{}увидел {secret:?} в {message}",
            self.told
        );
        self.tally.words += words.len() as u64;
        let mut variants = BTreeSet::new();
        variants_in(&message, &mut variants);
        let closed: Vec<_> = variants
            .into_iter()
            .filter(|own| !self.knows(VariantId(*own)))
            .collect();
        assert!(
            closed.is_empty(),
            "{}узнал о ветках {closed:?} из {message}",
            self.told
        );
    }

    /// Закрытая ветка неотличима от той, которой нет. Свою, хоть и закрытую, гость помнит сам: он её заводил.
    fn check_closed(&mut self) {
        let variant = self.any_variant();
        let is_home = self.owned.contains(&variant);
        if is_home || self.knows(variant) || self.knows(ABSENT) {
            return;
        }
        self.tally.closed += 1;
        let key = self.key();
        let asked = |variant: VariantId, number: usize| {
            let place = Place::root(variant);
            let read = |query: &str| {
                Request::Read(Read {
                    query: query.to_owned(),
                    input: json!({}),
                    place: place.clone(),
                    state: DocumentState::Confirmed,
                    at: None,
                    page: None,
                })
            };
            let act = |action: &str, input: Value| {
                Request::Act(Action {
                    operation: common::operation(&format!("{key} {action} {variant:?}")),
                    seen: Some(EventNumber(0)),
                    action: action.to_owned(),
                    input,
                })
            };
            let request = match number {
                0 => read("variant.compare"),
                1 => read("history.list"),
                2 => read("project.get"),
                3 => act("variant.make", json!({ "name": "Mine", "parent": variant })),
                4 => act("variant.remove", json!({ "variant": variant })),
                5 => act("variant.accept", json!({ "from": variant, "into": MAIN })),
                6 => act("variant.accept", json!({ "from": MAIN, "into": variant })),
                _ => act("variant.choose", json!({ "variant": variant })),
            };
            serde_json::to_value(self.guest.ask(request)).unwrap()
        };
        for number in 0..8 {
            let [closed, absent] = [variant, ABSENT].map(|variant| asked(variant, number));
            assert_eq!(closed, absent, "просьба {number} о закрытой {variant:?}");
        }
    }
}

#[test]
fn a_guest_with_random_rights_learns_and_changes_only_what_is_open() {
    let mut whole = Tally::default();
    for run in runs() {
        let mut veil = Veil::new(run);
        veil.note_words();
        veil.change_rights();
        for _ in 0..STEPS {
            match veil.roll(8) {
                0 => veil.change_rights(),
                1..4 => {
                    veil.work_beside();
                    veil.note_words();
                }
                4 => veil.check_closed(),
                _ => veil.ask_and_check(),
            }
            let open = veil.open_words();
            let events = veil.guest.hear().events;
            veil.check_message(&events, &open);
        }
        let Tally {
            changed,
            refused,
            words,
            closed,
        } = veil.tally;
        whole.changed += changed;
        whole.refused += refused;
        whole.words += words;
        whole.closed += closed;
    }
    let Tally {
        changed,
        refused,
        words,
        closed,
    } = whole;
    assert!(
        changed > 0 && refused > 0 && words > 0 && closed > 0,
        "{whole:?}"
    );
}
