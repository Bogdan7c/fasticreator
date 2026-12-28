//! Чего не хватает выбранной части и чем это восполнить.
//!
//! Взяли маску из новой фигуры — нужна сама фигура; отказались от фигуры — без неё не живёт маска. Подходящих перемен рядом
//! бывает много: всё, что поменяли у обоих клипов. Берут из них самое малое, с чем документ снова верен: независимая привязка
//! того же титра маске не нужна, и приносить её без спроса нельзя.
use super::{CannotChoose, Group, Selection, Way};
use crate::model::{
    difference::DocumentObject,
    knowledge::Knowledge,
    project::{Project, Rule, Track, place::Place},
};
use std::collections::{BTreeMap, BTreeSet};

/// До чего довели документ, в котором нашли нехватку.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// Выбранное только перенесли.
    Taken,
    /// И пересчитали всё выведенное.
    Settled,
}

/// Клип назвал того, кого в документе нет.
#[derive(Clone, Copy)]
struct LostMention {
    object: DocumentObject,
    place: Place,
    mentioned: DocumentObject,
}

/// Что именно неверно. По этому узнают, помогла ли перемена.
enum Trouble {
    /// Перемены, которые помогут, уже названы поимённо.
    Known,
    Mentions(Vec<LostMention>),
    Rules(Vec<Broken>),
}

/// Нарушенное правило: какое, где и кем.
type Broken = (Rule, Place, Vec<DocumentObject>);

/// Чего не хватает выбранному.
pub(super) struct Lack {
    /// Перемены, с которыми стало бы верно.
    pub(super) cure: BTreeSet<Group>,
    /// Взятые перемены, из-за которых стало неверно.
    pub(super) cause: BTreeSet<Group>,
    pub(super) otherwise: CannotChoose,
    trouble: Trouble,
    stage: Stage,
}

impl Selection<'_> {
    /// Та же нехватка, но из перемен, которые её восполнят, оставлены только необходимые. Лишнее отбрасывают пробой: собирают
    /// документ без него и смотрят, вернулась ли беда.
    pub(super) fn fewest(
        &self,
        lack: Lack,
        way: Way,
        taken: &BTreeSet<Group>,
        knowledge: &Knowledge,
    ) -> Lack {
        if matches!(lack.trouble, Trouble::Known) {
            return lack;
        }
        let all = self.items.groups();
        // Набор, который растёт: взятое или оставленное. Перемена приходит вместе со всем, без чего она не живёт.
        let grown: BTreeSet<Group> = match way {
            Way::Pull => taken.clone(),
            Way::Leave => &all - taken,
        };
        let is_over = |more: &BTreeSet<Group>| {
            let mut grown = &grown | more;
            self.close(way, &mut grown, &mut BTreeMap::new());
            let taken = self.taken(way, &all, &grown);
            let document = self.document_with(&taken, lack.stage, knowledge);
            match &lack.trouble {
                Trouble::Known => true,
                Trouble::Mentions(lost) => !lost.iter().any(|one| one.is_lost_in(&document)),
                Trouble::Rules(broken) => {
                    let now = self.broken_in(&document);
                    !broken.iter().any(|one| now.contains(one))
                }
            }
        };
        match way {
            Way::Pull => {
                let cure = fewest_of(&lack.cure, is_over);
                Lack { cure, ..lack }
            }
            Way::Leave => {
                let cause = fewest_of(&lack.cause, is_over);
                Lack { cause, ..lack }
            }
        }
    }

    /// Внутри графики появился звук, и пересчёт завёл её копии новую половину. Такая же, под своим номером, у этой работы уже
    /// есть: берут её, а не вторую.
    pub(super) fn made_twice(&self, document: &Project, taken: &BTreeSet<Group>) -> Option<Lack> {
        let is_known = |sequence, clip| {
            let mut documents = [self.base, self.head].into_iter();
            documents.any(|known| known.clip_in(sequence, clip).is_some())
        };
        let (mut cure, mut cause) = (BTreeSet::new(), BTreeSet::new());
        for (sequence, montage) in document.sequences() {
            let made = montage
                .clips()
                .filter(|clip| !is_known(sequence, clip.id()));
            for half in made {
                let twins = self.items.list.iter().enumerate().filter(|(_, item)| {
                    let shown = match item.object {
                        DocumentObject::Clip(clip) if item.is_new() => {
                            self.head.clip_in(item.place.sequence, clip)
                        }
                        _ => None,
                    };
                    item.place.sequence == sequence
                        && shown.is_some_and(|shown| {
                            shown.stream() == half.stream() && shown.has_same_material(half)
                        })
                });
                let twins = twins.map(|(index, _)| self.items.group_of(index));
                cure.extend(twins.filter(|twin| !taken.contains(twin)));
                let inside = half.compound().map(DocumentObject::Compound);
                let inside =
                    inside.map(|graphic| self.items.matching(|item| item.is_inside(graphic)));
                let inside = inside.into_iter().flatten();
                cause.extend(inside.filter(|group| taken.contains(group)));
            }
        }
        let is_clear = cure.is_empty() || cause.is_empty();
        (!is_clear).then_some(Lack {
            cure,
            cause,
            otherwise: CannotChoose::Nothing,
            trouble: Trouble::Known,
            stage: Stage::Settled,
        })
    }

    /// Чего не хватает документу, в который перенесли `taken`. `None` — он верен.
    pub(super) fn lack_of(
        &self,
        document: &Project,
        taken: &BTreeSet<Group>,
        stage: Stage,
    ) -> Option<Lack> {
        let lack = self
            .lost_mention(document, taken)
            .or_else(|| self.broken_rule(document, taken))
            .or_else(|| self.idle(document, taken))?;
        Some(Lack { stage, ..lack })
    }

    /// Новый инструмент, на котором никто не играет, и новая дорожка без клипов, которые на ней стояли, и без настроек документу
    /// не нужны:
    /// он убрал бы их сам, а взятое обязано дойти.
    fn idle(&self, document: &Project, taken: &BTreeSet<Group>) -> Option<Lack> {
        let mut played = document.clone();
        played.drop_unplayed();
        let is_idle = |object| match object {
            DocumentObject::Instrument(_)
            | DocumentObject::Pattern(_)
            | DocumentObject::Note(_) => !played.has_object(object, Place::MAIN),
            DocumentObject::Track(track) => {
                let is_spare = |project: &Project| {
                    let mut tracks = project
                        .sequences()
                        .flat_map(|(_, montage)| montage.tracks());
                    let track = tracks.find(|known| known.id() == track);
                    track.is_none_or(Track::is_spare)
                };
                is_spare(document) && !is_spare(self.head)
            }
            _ => false,
        };
        let items = self.items.list.iter().enumerate();
        let mut idle = items.filter(|(index, item)| {
            taken.contains(&self.items.group_of(*index)) && item.is_new() && is_idle(item.object)
        });
        let (index, item) = idle.next()?;
        // Хватит одного: остальные, кому он нужен, требуют его сами.
        let user = self.items.list.iter().enumerate().find(|(index, user)| {
            let is_left = !taken.contains(&self.items.group_of(*index));
            let mut named = self.head.mentioned_by(user.object, user.place);
            named.extend(user.holders().iter().copied());
            is_left && user.moves_a_clip() && named.contains(&item.object)
        });
        Some(Lack {
            cure: user
                .map(|(index, _)| self.items.group_of(index))
                .into_iter()
                .collect(),
            cause: BTreeSet::from([self.items.group_of(index)]),
            otherwise: CannotChoose::Nothing,
            trouble: Trouble::Known,
            stage: Stage::Taken,
        })
    }

    /// Взятое называет того, кого здесь нет, или взяли уход того, кого всё ещё называют.
    fn lost_mention(&self, document: &Project, taken: &BTreeSet<Group>) -> Option<Lack> {
        let mut lack: Option<Lack> = None;
        let mut lost = Vec::new();
        let mut note = |one: LostMention| {
            let LostMention {
                object,
                place,
                mentioned,
            } = one;
            lost.push(one);
            let both = [object, mentioned];
            let of_both = both.iter().flat_map(|one| self.items.of_object(*one));
            let of_both = of_both.filter(|(_, item)| item.carries_mentions());
            let groups = of_both.map(|(index, _)| self.items.group_of(index));
            let (cause, cure): (BTreeSet<Group>, BTreeSet<Group>) =
                groups.partition(|group| taken.contains(group));
            let found = lack.get_or_insert(Lack {
                cure: BTreeSet::new(),
                cause: BTreeSet::new(),
                otherwise: CannotChoose::Breaks {
                    rule: Rule::TieLost,
                    place,
                    objects: both.to_vec(),
                },
                trouble: Trouble::Known,
                stage: Stage::Taken,
            });
            found.cure.extend(cure);
            found.cause.extend(cause);
        };
        for (object, place) in self.watched(document, taken) {
            for mentioned in document.mentioned_by(object, place) {
                let one = LostMention {
                    object,
                    place,
                    mentioned,
                };
                // Проект мог открыться таким, а могла и сама работа оставить в виде графики имя того, кого убрали из её основы:
                // оттого, что взяли часть, никто не пропал.
                let was_lost = || {
                    let mut sides = [self.base, self.head].into_iter();
                    sides.any(|document| one.is_lost_in(document))
                };
                if !document.has_object(mentioned, place) && !was_lost() {
                    note(one);
                }
            }
        }
        lack.map(|lack| Lack {
            trouble: Trouble::Mentions(lost),
            ..lack
        })
    }

    /// Объекты, которые могли потерять названного: взятые, а если что-то убрали — все.
    fn watched(
        &self,
        document: &Project,
        taken: &BTreeSet<Group>,
    ) -> BTreeSet<(DocumentObject, Place)> {
        let items = self.items.list.iter().enumerate();
        let items = items.filter(|(index, _)| taken.contains(&self.items.group_of(*index)));
        let mut watched: BTreeSet<(DocumentObject, Place)> = BTreeSet::new();
        let mut has_removed = false;
        for (_, item) in items {
            has_removed |= item.is_whole_thing();
            watched.insert((item.object, item.place));
            // Маску и эффект называет не документ, а их клип: у него и спрашивают.
            let clip = item.clip().map(DocumentObject::Clip);
            watched.extend(clip.map(|clip| (clip, item.place)));
        }
        if has_removed {
            for (sequence, montage) in document.sequences() {
                let place = Place::of(sequence);
                let clips = montage.clips().map(|clip| DocumentObject::Clip(clip.id()));
                watched.extend(clips.map(|clip| (clip, place)));
            }
        }
        watched
    }

    /// Какие правила документ нарушает из-за того, что взяли только часть.
    fn broken_in(&self, document: &Project) -> Vec<Broken> {
        let breaches = document.breaches_since(self.base).into_iter();
        let breaches = breaches.map(|one| (one.rule, one.place, one.objects));
        let layered = self.head.crowded_since(self.base);
        let crowded = document.crowded_since(self.base).into_iter();
        let crowded = crowded.filter(|pair| !layered.contains(pair)).map(|pair| {
            let clips = pair.clips.map(DocumentObject::Clip);
            (Rule::SpotTaken, Place::of(pair.sequence), clips.to_vec())
        });
        breaches.chain(crowded).collect()
    }

    fn broken_rule(&self, document: &Project, taken: &BTreeSet<Group>) -> Option<Lack> {
        let broken = self.broken_in(document);
        let mut lack: Option<Lack> = None;
        for (rule, place, objects) in broken.clone() {
            let is_about_place = matches!(
                rule,
                Rule::SpotTaken | Rule::ClipsOutOfOrder | Rule::WrongTrack
            );
            let related = self.items.matching(|item| {
                let is_named = objects.iter().any(|object| item.is_inside(*object));
                is_named && (!is_about_place || item.moves_a_clip())
            });
            let (cause, cure): (BTreeSet<Group>, BTreeSet<Group>) =
                related.into_iter().partition(|group| taken.contains(group));
            let found = lack.get_or_insert(Lack {
                cure: BTreeSet::new(),
                cause: BTreeSet::new(),
                otherwise: CannotChoose::Breaks {
                    rule,
                    place,
                    objects,
                },
                trouble: Trouble::Known,
                stage: Stage::Taken,
            });
            found.cure.extend(cure);
            found.cause.extend(cause);
        }
        lack.map(|lack| Lack {
            trouble: Trouble::Rules(broken),
            ..lack
        })
    }
}

impl LostMention {
    /// Назван ли он в документе и всё ли ещё его там нет.
    fn is_lost_in(self, document: &Project) -> bool {
        let named = document.mentioned_by(self.object, self.place);
        named.contains(&self.mentioned) && !document.has_object(self.mentioned, self.place)
    }
}

/// Самое малое из `all`, чего ещё хватает. Отбрасывают сперва половинами, потом по одному: нужны почти всегда одна-две
/// перемены, а рядом с ними бывают сотни. Не хватает и всего — остаётся всё, и отказ назовёт причину.
fn fewest_of(
    all: &BTreeSet<Group>,
    is_enough: impl Fn(&BTreeSet<Group>) -> bool,
) -> BTreeSet<Group> {
    if all.len() < 2 || !is_enough(all) {
        return all.clone();
    }
    let mut kept: Vec<Group> = all.iter().copied().collect();
    let mut size = kept.len() / 2;
    while size > 0 {
        let mut from = 0;
        while from < kept.len() {
            let to = (from + size).min(kept.len());
            let rest = kept[..from].iter().chain(&kept[to..]).copied().collect();
            if is_enough(&rest) {
                kept.drain(from..to);
            } else {
                from = to;
            }
        }
        size /= 2;
    }
    kept.into_iter().collect()
}
