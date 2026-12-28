//! Часть чужой работы: берут названное вместе с тем, без чего оно не живёт, а остальное остаётся как было.
use super::{
    dice::{Dice, clips_where, random_command, random_place, reopened, rich_document, runs},
    merging::{edited, random_base, recounted, written},
    *,
};
use crate::model::{
    difference::DocumentObject,
    dispute::{Part, Unit},
    knowledge::Knowledge,
    project::{CannotChoose, Choice, Clip, LinkPolicy, Pick, Place, SequenceId, Sides},
};
use std::collections::BTreeSet;

/// Несколько случайных правок подряд, каждая со своего места.
pub(crate) fn random_work(dice: &mut Dice, base: &Project, edits: usize) -> (Project, String) {
    let (mut head, mut told) = (base.clone(), String::new());
    for _ in 0..edits {
        let place = random_place(dice, &head);
        let seen = head.seen_from(place, &Knowledge::default()).unwrap();
        let Some(command) = random_command(dice, &seen) else {
            continue;
        };
        let line = format!("{place:?} {command:?}\n");
        if let Some(done) = edited(&head, place, command) {
            head = done;
            told.push_str(&line);
        }
    }
    (head, told)
}

pub(crate) fn units_of(head: &Project, base: &Project) -> Vec<Unit> {
    let claims = head.claims_since(base);
    let written = claims.iter().filter(|claim| claim.hold.is_write());
    let units: BTreeSet<Unit> = written.map(|claim| claim.unit).collect();
    units.into_iter().collect()
}

/// Назвать всё по одному — то же, что взять работу целиком: ни одно свойство при переносе не забыто.
#[test]
fn every_named_part_makes_the_whole() {
    name_every_part(runs());
}

/// Случаи, на которых эта проверка уже падала. 70651: пока правили вложенную графику, копия наружной со своей длиной не видела
/// её содержимого, и середина у неё оставалась прежней. 101952: клипы свернули в графику вместе с переходом между ними, а он
/// оставался и на старом месте. 134985: первый вид графики убрали, и середину титра в оставшемся посчитали заново.
/// 146427: звук графики отделили от её копии, а он появлялся у копии снова.
#[test]
fn rare_works_are_named_whole() {
    name_every_part([70_651, 101_952, 134_985, 146_427]);
}

/// Точка вращения и место клипов, у которых середину держит программа и которые в двух документах стоят на разных точках.
fn middles_in(one: &Project, other: &Project) -> BTreeSet<Unit> {
    let montages = one.sequences();
    let moved = montages.flat_map(|(sequence, montage)| {
        let clips = montage.clips().filter(|clip| {
            let is_held = clip.text_presentation().is_some() || clip.compound().is_some();
            let pivot = other
                .clip_in(sequence, clip.id())
                .map(|clip| clip.style().pivot);
            is_held && pivot.is_some_and(|pivot| pivot != clip.style().pivot)
        });
        let clips: Vec<_> = clips.map(|clip| (sequence, clip.id())).collect();
        clips
    });
    let position = Part::Knob("", crate::model::knobs::POSITION.id());
    let units = moved.flat_map(|(sequence, clip)| {
        [Part::Named("pivot"), position].map(|part| Unit {
            object: DocumentObject::Clip(clip),
            place: Place::of(sequence),
            part,
        })
    });
    units.collect()
}

fn name_every_part(runs: impl IntoIterator<Item = u64>) {
    let nothing = Knowledge::default();
    let (mut tried, mut trembled) = (0, 0);
    for run in runs {
        let mut dice = Dice::new(run + 300_000);
        let base = random_base(&mut dice);
        for step in 0..12 {
            let edits = 1 + dice.roll(8);
            let (head, told) = random_work(&mut dice, &base, edits);
            let units = units_of(&head, &base);
            if units.is_empty() {
                continue;
            }
            let picks = units.iter().copied().map(Pick::Part).collect();
            let chosen = base.choose(&head, &Choice::Only(picks), &nothing);
            let told = format!("прогон {run}, шаг {step}\n{told}");
            let chosen = chosen.unwrap_or_else(|error| panic!("{told}{error:?}"));
            let both = [&chosen.taken, &units].map(|units| -> BTreeSet<Unit> {
                let units = units.iter();
                units
                    .map(|unit| {
                        if unit.place.look.is_some() {
                            unit.curve()
                        } else {
                            *unit
                        }
                    })
                    .collect()
            });
            assert_eq!(&both[0] ^ &both[1], BTreeSet::new(), "{told}");
            assert_eq!((chosen.pulled, chosen.left), (vec![], vec![]), "{told}");
            let left = written(&head.claims_since(&chosen.document));
            // Середину титра и графики держит программа: взяв работу, она считает её заново, а картинка от этого не сдвигается.
            let left = &left - &middles_in(&chosen.document, &head);
            assert_eq!(left, BTreeSet::new(), "{told}");
            trembled += usize::from(chosen.document != head);
            tried += 1;
        }
    }
    // Место, сдвинутое на одно округление, записью не считается и при переносе не едет.
    assert!(trembled * 20 < tried, "{trembled} из {tried}");
}

/// Что в части `part` работы `head` следует из взятого, а самой работой не записано: новая длина графики вместе с местом её
/// копий, их звуковая половина и дорожка под ней.
fn derived_in(part: &Project, [base, head]: [&Project; 2]) -> BTreeSet<Unit> {
    let sides = Sides {
        base,
        ours: base,
        theirs: head,
    };
    let mut derived = recounted(part, sides);
    let has_clip = |clip| {
        let mut montages = [base, head].into_iter().flat_map(Project::sequences);
        montages.any(|(_, montage)| montage.clips().any(|known| known.id() == clip))
    };
    let has_track = |track| {
        let mut montages = [base, head].into_iter().flat_map(Project::sequences);
        montages.any(|(_, montage)| montage.tracks().iter().any(|known| known.id() == track))
    };
    for (sequence, montage) in part.sequences() {
        let unit = |object, part| Unit {
            object,
            place: Place::of(sequence),
            part,
        };
        let made: Vec<_> = montage
            .clips()
            .filter(|clip| !has_clip(clip.id()))
            .collect();
        let links: Vec<_> = made.iter().filter_map(|clip| clip.link()).collect();
        for clip in montage.clips() {
            let object = DocumentObject::Clip(clip.id());
            if made.iter().any(|made| made.id() == clip.id()) {
                derived.insert(unit(object, Part::Whole));
            }
            if clip.link().is_some_and(|link| links.contains(&link)) {
                derived.insert(unit(object, Part::Named("link")));
            }
            let pivot = |clip: &Clip| clip.style().pivot;
            let was = base.clip_in(sequence, clip.id()).map(pivot);
            let there = head.clip_in(sequence, clip.id()).map(pivot);
            let is_moved = was.is_some_and(|was| was != pivot(clip));
            if is_moved || was.zip(there).is_some_and(|(was, there)| was != there) {
                // Середину держит программа, а картинка от этого не сдвигается: вслед за серединой едет место, а у движения —
                // каждый его ключ. Едет оно и тогда, когда взятую середину программа вернула: содержимое-то осталось прежним.
                let position = crate::model::knobs::POSITION.id();
                derived.insert(unit(object, Part::Knob("", position)));
                let claims = part.claims_since(base);
                let own = claims.iter().map(|claim| claim.unit);
                derived.extend(own.filter(|own| {
                    let is_key = matches!(own.part, Part::Key("", knob, _) if knob == position);
                    is_key && own.object == object
                }));
            }
        }
        for track in montage.tracks() {
            let is_other_length = |clip: &&Clip| {
                let length = |document: &Project| {
                    let compound = document.compound(clip.compound()?)?;
                    Some(compound.length())
                };
                length(part) != length(base)
            };
            // Копия графики стала другой длины и подвинула всех, кто стоит за ней. Титр, у которого вместе с местом сменилась и
            // длина, считается начатым иначе: по нему одному не видно, с какого края его резали.
            let moved = track.clips().iter();
            for clip in moved.skip_while(|clip| !is_other_length(clip)) {
                let object = DocumentObject::Clip(clip.id());
                if is_other_length(&clip) {
                    // Вместе с длиной копии переставлены и её ключи.
                    let claims = part.claims_since(base);
                    let own = claims.iter().map(|claim| claim.unit);
                    let own = own.filter(|own| own.object == object);
                    derived.extend(own.filter(|own| matches!(own.part, Part::Key(..))));
                }
                derived.extend(["place", "clock"].map(|part| unit(object, Part::Named(part))));
            }
        }
        for track in montage
            .tracks()
            .iter()
            .filter(|track| !has_track(track.id()))
        {
            derived.insert(unit(DocumentObject::Track(track.id()), Part::Whole));
        }
    }
    // Инструмент, у которого не осталось клипов, уходит сам.
    let left: BTreeSet<_> = part.band().instruments().iter().map(|(id, _)| id).collect();
    let instruments = base.band().instruments().iter().map(|(id, _)| id);
    let kept = part.band().patterns();
    let patterns = base.band().patterns().iter();
    let unplayed = patterns.filter(|(id, _)| kept.get(*id).is_none());
    let unplayed = unplayed.flat_map(|(id, pattern)| {
        let notes = pattern
            .notes()
            .map(|(_, note, _)| DocumentObject::Note(note));
        std::iter::once(DocumentObject::Pattern(id)).chain(notes)
    });
    let instruments = instruments.filter(|id| !left.contains(id));
    let gone = instruments.map(DocumentObject::Instrument).chain(unplayed);
    derived.extend(gone.map(|object| Unit {
        object,
        place: Place::MAIN,
        part: Part::Whole,
    }));
    derived
}

/// Клип, который документ подвинул сам, остаётся той длины, какой его сделали: или прежней, или из работы.
fn cut_by_the_way([base, head]: [&Project; 2], part: &Project) -> Option<String> {
    part.sequences().find_map(|(sequence, montage)| {
        let of = |document: &Project, clip| {
            let known = document.clip_in(sequence, clip)?;
            Some(known.timeline().duration())
        };
        let mut plain = montage.clips().filter(|clip| clip.compound().is_none());
        let odd = plain.find(|clip| {
            let known = [base, head].map(|document| of(document, clip.id()));
            let is_known = known.iter().any(Option::is_some);
            is_known && !known.contains(&of(part, clip.id()))
        })?;
        Some(format!("длина {:?} ниоткуда", odd.id()))
    })
}

/// Что не так с выбранной частью. `None` — всё сошлось.
fn trouble_of([base, head]: [&Project; 2], choice: &Choice, refused: &mut usize) -> Option<String> {
    let nothing = Knowledge::default();
    let chosen = match base.choose(head, choice, &nothing) {
        Ok(chosen) => chosen,
        Err(CannotChoose::Nothing) => return None,
        Err(error) => {
            *refused += 1;
            println!("отказ {error:?} на {choice:?}\n");
            return None;
        }
    };
    let part = &chosen.document;
    let breaches = part.breaches_since(base);
    if !breaches.is_empty() {
        return Some(format!("сломано {breaches:?}"));
    }
    if reopened(part).as_ref() != Ok(part) {
        return Some("открылось другим".to_owned());
    }
    let derived = derived_in(part, [base, head]);
    let curve = |unit: &Unit| {
        let is_look = unit.place.look.is_some();
        if is_look { unit.curve() } else { *unit }
    };
    let named: BTreeSet<Unit> = chosen.taken.iter().map(curve).collect();
    let changed = written(&part.claims_since(base));
    // Названо и то, что вошло не таким, как в работе: обрезанный титр, который документ сразу и подвинул.
    let half_way: BTreeSet<Unit> = chosen.left.iter().map(|own| curve(&own.unit)).collect();
    let extra = &(&(&changed - &named) - &half_way) - &derived;
    if !extra.is_empty() {
        return Some(format!("взято лишнее {extra:?}"));
    }
    let left = written(&head.claims_since(part));
    // Пришедшее следом не обязано стать таким же, но прежним остаться не могло.
    let followed: BTreeSet<Unit> = chosen.pulled.iter().map(|own| curve(&own.unit)).collect();
    let lost: BTreeSet<Unit> = &(&(&left & &named) - &derived) - &(&followed & &changed);
    if !lost.is_empty() {
        return Some(format!("обещанное не дошло {lost:?}"));
    }
    if let Some(odd) = cut_by_the_way([base, head], part) {
        return Some(odd);
    }
    // Чего не просили, названо вслух вместе с причиной.
    let mut odd = chosen.pulled.iter().chain(&chosen.left);
    if let Some(odd) = odd.find(|one| one.with == Some(one.unit)) {
        return Some(format!("причина в себе самой {odd:?}"));
    }
    // Остаток доходит следом, и вместе выходит вся работа.
    let units = units_of(head, part).into_iter().map(Pick::Part).collect();
    let whole = match part.choose(head, &Choice::Only(units), &nothing) {
        Ok(rest) => rest.document,
        Err(CannotChoose::Nothing) => part.clone(),
        Err(error) => return Some(format!("остаток не берётся: {error:?}")),
    };
    let rest = &written(&head.claims_since(&whole)) - &derived_in(&whole, [part, head]);
    (!rest.is_empty()).then(|| format!("остаток дошёл не весь: {rest:?}"))
}

/// Сколько частей взяли, в скольких отказано и что вышло не так.
#[derive(Default)]
struct Tally {
    tried: usize,
    refused: usize,
    troubles: Vec<String>,
}

fn take_random_parts(runs: impl IntoIterator<Item = u64>) -> Tally {
    let (mut tried, mut refused, mut troubles) = (0, 0, Vec::new());
    for run in runs {
        let mut dice = Dice::new(run + 400_000);
        let base = random_base(&mut dice);
        for step in 0..25 {
            let edits = 2 + dice.roll(8);
            let (head, told) = random_work(&mut dice, &base, edits);
            let units = units_of(&head, &base);
            let named: Vec<Pick> = units
                .iter()
                .filter_map(|unit| match dice.roll(15) {
                    0 => Some(Pick::Object(unit.object)),
                    1 | 2 => Some(Pick::Part(*unit)),
                    _ => None,
                })
                .collect();
            if named.is_empty() {
                continue;
            }
            let choice = match dice.roll(3) {
                0 => Choice::Except(named),
                _ => Choice::Only(named),
            };
            tried += 1;
            if let Some(trouble) = trouble_of([&base, &head], &choice, &mut refused) {
                troubles.push(format!(
                    "прогон {run}, шаг {step}\n{told}{choice:?}\n{trouble}"
                ));
            }
        }
    }
    Tally {
        tried,
        refused,
        troubles,
    }
}

/// Случайная часть случайной работы: документ верен, взято ровно то, что названо вслух, а остальное ждёт своей очереди и
/// доходит потом.
#[test]
fn a_random_part_is_taken_and_the_rest_follows() {
    let Tally {
        tried,
        refused,
        troubles,
    } = take_random_parts(runs());
    println!(
        "проб {tried}, отказов {refused}, поломок {}",
        troubles.len()
    );
    let first: Vec<_> = troubles.iter().take(6).cloned().collect();
    assert!(troubles.is_empty(), "{}", first.join("\n\n"));
    assert!(tried > 60 && refused * 20 < tried, "{tried} и {refused}");
}

/// Редкие случаи, на которых эта проверка уже падала. 693: у титра сместилась середина, и за ней поехали ключи места. 856:
/// взяли обрезанный клип, а графика перед ним выросла и сдвинула его — вошедшее считалось оставленным. 1404: то же с клипом,
/// которого не трогали. 2953 и 7058: взяли вид графики без её основы, и убранный в виде ключ вернулся. 11826: клип разрезали и
/// свернули в графику, а взяли его без второго куска. 83568: в виде графики осталось имя куска, которого уже нет, и остаток из-за
/// него не брали. 92660: два клипа начались в один миг, и переход встал бы не между
/// теми. 156255: взяли поворот копии и её середину без того, что эту середину сдвинуло. Остальные — следствия, которые проверка принимала за потерю.
#[test]
fn what_the_document_settles_itself_is_not_lost_work() {
    let found = take_random_parts([
        693, 856, 1404, 2953, 3466, 3871, 4522, 5072, 6599, 6814, 7038, 7058, 11_826, 83_568,
        92_660, 156_255,
    ]);
    assert_eq!(found.troubles, Vec::<String>::new());
    assert!(found.tried > 30);
}

/// Взяли обрезанный титр вместе с графикой перед ним, которая выросла и сдвинула его. Обрезка вошла, но стоит титр не там, где в
/// самой работе, и ответ об этом говорит. Дальше остаток доходит, и ничего не потеряно.
#[test]
fn a_taken_clip_pushed_by_a_longer_graphic_is_told_and_comes_home() {
    let document = rich_document();
    let apply = |document: &Project, place, command| edited(document, place, command).unwrap();
    let copy = clips_where(&document, |clip| clip.compound().is_some())[0];
    let known = document.clip(copy).unwrap();
    let (compound, end) = (known.compound().unwrap(), known.end());
    let title = clips_where(&document, |clip| clip.text_presentation().is_some())[0];
    let behind = EditorCommand::MoveClip {
        clip: title,
        to_track: document.track_of_clip(copy).unwrap().id(),
        start: end,
    };
    let base = apply(&document, Place::MAIN, behind);
    // В ветке копию разобрали, поэтому там титр никто не сдвинул.
    let cut = EditorCommand::TrimClip {
        clip: title,
        edge: ClipEdge::End,
        at: Time::from_ticks(end.ticks() + seconds(1.0).ticks()),
    };
    let apart = EditorCommand::Compound(CompoundEdit::BreakApart {
        clips: vec![copy],
        links: LinkPolicy::IgnoreLinks,
    });
    let inside = Place::of(SequenceId::Compound(compound));
    let within = base.seen_from(inside, &Knowledge::default()).unwrap();
    let grown = clips_where(&within, |_| true)[0];
    let longer = EditorCommand::TrimClip {
        clip: grown,
        edge: ClipEdge::End,
        at: Time::from_ticks(end.ticks() + seconds(3.0).ticks()),
    };
    let head = apply(&base, Place::MAIN, apart);
    let head = apply(&head, Place::MAIN, cut);
    let head = apply(&head, inside, longer);
    let place = |place, clip| {
        Pick::Part(Unit {
            object: DocumentObject::Clip(clip),
            place,
            part: Part::Named("place"),
        })
    };
    let wanted = Choice::Only(vec![place(Place::MAIN, title), place(inside, grown)]);
    let chosen = base.choose(&head, &wanted, &Knowledge::default()).unwrap();
    let part = &chosen.document;
    let shown = part.clip(title).unwrap();
    assert_eq!(shown.start(), part.clip(copy).unwrap().end());
    assert!(shown.start() > end, "графика сдвинула титр");
    assert_eq!(shown.duration(), head.clip(title).unwrap().duration());
    let object = DocumentObject::Clip(title);
    let told: Vec<_> = chosen.left.iter().map(|own| own.unit.object).collect();
    assert_eq!(told, [object]);
    let rest = part.choose(&head, &Choice::Everything, &Knowledge::default());
    assert_eq!(rest.unwrap().document, head);
}

/// В основе графики поставили ключ, а в её виде убрали. Взяли сперва вид, потом остальное: ключа в виде по-прежнему нет.
#[test]
fn a_look_keeps_what_it_removed_when_the_base_comes_later() {
    let nothing = Knowledge::default();
    let base = rich_document();
    let compound = base.compounds()[0].id();
    let inside = Place::of(SequenceId::Compound(compound));
    let look = base.compound(compound).unwrap().looks()[1].id();
    let look = Place {
        look: Some(look),
        ..inside
    };
    let seen = base.seen_from(inside, &nothing).unwrap();
    let clip = clips_where(&seen, |_| true)[0];
    let parameter = crate::model::keyframe::StyleParameter::Rotation.into();
    let at = Time::from_ticks(0);
    let key = EditorCommand::SetClipKeyframe {
        clip,
        parameter,
        at,
        value: property::KnobValue::Number(28.0),
    };
    let head = edited(&base, inside, key).unwrap();
    let gone = EditorCommand::DeleteClipKeyframe {
        clip,
        parameter,
        at,
    };
    let head = edited(&head, look, gone).unwrap();
    let own = units_of(&head, &base).into_iter();
    let own = own.filter(|unit| unit.place == look).map(Pick::Part);
    let part = base.choose(&head, &Choice::Only(own.collect()), &nothing);
    let part = part.unwrap().document;
    let rest = part.choose(&head, &Choice::Everything, &nothing).unwrap();
    assert_eq!(rest.document, head);
    let units = units_of(&head, &part).into_iter().map(Pick::Part).collect();
    let rest = part.choose(&head, &Choice::Only(units), &nothing).unwrap();
    assert_eq!(units_of(&head, &rest.document), []);
}

#[test]
fn what_was_not_changed_cannot_be_taken() {
    let nothing = Knowledge::default();
    let mut dice = Dice::new(1);
    let base = random_base(&mut dice);
    let work = random_work(&mut dice, &base, 6).0;
    let stranger = Pick::Object(DocumentObject::Marker(
        crate::model::ids::IdAllocator::default().marker(),
    ));
    let refused = base.choose(&work, &Choice::Only(vec![stranger]), &nothing);
    assert_eq!(
        refused.err(),
        Some(CannotChoose::NotThere(Box::new(stranger)))
    );
    let same = base.choose(&base, &Choice::Everything, &nothing);
    assert_eq!(same.err(), Some(CannotChoose::Nothing));
}
