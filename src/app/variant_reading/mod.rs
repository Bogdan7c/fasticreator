//! Сравнение ядра готовыми строками панели: перемены собраны по объектам, у каждой слова, место на таймлайне и части, которые
//! уйдут в просьбу принять её.
//!
//! Считается это в своём потоке ([`super::variant_desk`]): у проекта в тысячи клипов — десятки миллисекунд. Окна здесь не
//! знают: на входе ответ ядра и снимки обеих веток.
//!
//! Чего человек отдельно не делал, отдельной строкой не стоит. Дорожка, файл или графика, которые появились вместе с клипом,
//! едут в его строке: галочка у клипа берёт и их.
mod company;
mod index;
mod names;

pub(super) use index::Index;
pub(super) use names::names_of;

use crate::{
    model::{
        dispute::Part,
        ids::{ClipId, MediaId, TrackId},
        project::{Clip, ClipContent, SequenceId},
        text::TextKind,
        time::Time,
    },
    state::variants::{
        ChangeRow, ChangedObject, ClipMark, Comparison, DisputedChange, Sides, Spot,
    },
    ui::variants::words::{self, Clash},
};
use company::Company;
use index::{Home, Seated};
use operations::unit_of;
use protocol::{Difference, ObjectId, Revision, Side, Unit, VariantId};
use std::collections::{BTreeMap, HashMap};

/// Две ветки и версии, которые сравнили.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Pair {
    pub from: VariantId,
    pub into: VariantId,
}

/// Группа строк панели.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    /// Субтитры одной дорожки: их правят десятками, и порознь в списке они заняли бы его весь.
    Captions(SequenceId, TrackId),
    Clip(ClipId),
    Track(TrackId),
    Marker(u64),
    Music,
    Settings,
    Media(MediaId),
    Other(String),
}

impl Group {
    /// В каком порядке группы показывают: сперва то, что на таймлайне, потом остальное.
    const fn shelf(&self) -> u8 {
        match self {
            Self::Captions(..) => 0,
            Self::Clip(_) => 1,
            Self::Track(_) => 2,
            Self::Marker(_) => 3,
            Self::Music => 4,
            Self::Settings => 5,
            Self::Media(_) => 6,
            Self::Other(_) => 7,
        }
    }
}

/// Перемена, которой ещё не нашли строку.
struct Loose<'a> {
    difference: &'a Difference,
    /// `None` — объект целиком или часть, имени которой здесь не знают.
    part: Option<Part>,
}

impl Loose<'_> {
    const fn object(&self) -> &ObjectId {
        &self.difference.unit.object
    }

    const fn is_added(&self) -> bool {
        self.is_whole() && self.difference.base.is_none() && self.difference.theirs.is_some()
    }

    const fn is_removed(&self) -> bool {
        self.is_whole() && self.difference.base.is_some() && self.difference.theirs.is_none()
    }

    const fn is_whole(&self) -> bool {
        self.difference.unit.part.is_none()
    }

    fn is_timing(&self) -> bool {
        self.part.is_some_and(is_timing)
    }
}

/// Место клипа и начало отсчёта его ключей меняются одним движением руки.
fn is_timing(part: Part) -> bool {
    matches!(part, Part::Named("place" | "clock"))
}

/// Какого рода перемена: этим подписывают группу целиком.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Moved,
    Changed,
    Added,
    Removed,
}

impl Kind {
    const fn word(self) -> &'static str {
        match self {
            Self::Moved => "moved",
            Self::Changed => "changed",
            Self::Added => "added",
            Self::Removed => "removed",
        }
    }
}

/// Собирает строки. `versions` — какие версии сравнили: `from` и `into`.
pub(super) fn read(
    pair: Pair,
    versions: (Revision, Revision),
    found: &[Difference],
    [theirs, ours]: [&Index<'_>; 2],
) -> Comparison {
    let reader = Reader { theirs, ours };
    let loose = found.iter().map(|difference| reader.loose(difference));
    let (disputed, taken): (Vec<_>, Vec<_>) =
        loose.partition(|own| own.difference.side == Side::Dispute);
    let company = Company::of(&taken);
    let closed = closed_tracks(&taken);
    let mut groups: BTreeMap<Group, Vec<Loose<'_>>> = BTreeMap::new();
    let mut marks = HashMap::new();
    for one in taken {
        if company.has(&one) {
            continue;
        }
        if let Some(Home::Clip(clip)) = reader.home(one.object()) {
            let is_removed = one.is_removed() && matches!(one.object(), ObjectId::Clip(_));
            mark(
                &mut marks,
                clip,
                if is_removed {
                    ClipMark::Removed
                } else {
                    ClipMark::Changed
                },
            );
        }
        groups.entry(reader.group(&one)).or_default().push(one);
    }
    let mut left = company;
    let objects = groups.into_iter().map(|(group, loose)| {
        let object = reader.object(&group, &loose, &mut left);
        (group.shelf(), object)
    });
    let mut objects: Vec<_> = objects.collect();
    // То, что появилось само по себе: дорожку добавили, а на неё ничего не положили.
    for difference in left.unclaimed() {
        let one = reader.loose(&difference);
        let group = reader.group(&one);
        let object = reader.object(&group, &[one], &mut left);
        objects.push((group.shelf(), object));
    }
    let rows = objects.iter_mut().flat_map(|(_, object)| &mut object.rows);
    for row in rows {
        row.empties = reader.emptied(row, &closed);
    }
    // Стоящее на таймлайне идёт в том же порядке, что и там.
    objects.sort_by_key(|(shelf, object)| (*shelf, object.spot.map(|spot| spot.at)));
    for one in &disputed {
        if let Some(Home::Clip(clip)) = reader.home(one.object()) {
            mark(&mut marks, clip, ClipMark::Disputed);
        }
    }
    Comparison {
        from: pair.from,
        into: pair.into,
        at: versions.0,
        since: versions.1,
        objects: objects.into_iter().map(|(_, object)| object).collect(),
        disputes: reader.disputes(&disputed),
        marks,
    }
}

/// Дорожки, которых в ветке больше нет.
fn closed_tracks(taken: &[Loose<'_>]) -> HashMap<TrackId, Unit> {
    let removed = taken.iter().filter(|one| one.is_removed());
    let tracks = removed.filter_map(|one| {
        let ObjectId::Track(id) = one.object() else {
            return None;
        };
        Some((TrackId::from_value(*id), one.difference.unit.clone()))
    });
    tracks.collect()
}

fn mark(marks: &mut HashMap<ClipId, ClipMark>, clip: ClipId, own: ClipMark) {
    let known = marks.entry(clip).or_insert(own);
    *known = own.max(*known);
}

struct Reader<'a> {
    theirs: &'a Index<'a>,
    ours: &'a Index<'a>,
}

impl Reader<'_> {
    fn loose<'d>(&self, difference: &'d Difference) -> Loose<'d> {
        let unit = &difference.unit;
        let part = unit.part.as_ref().and_then(|_| {
            let known = unit_of(unit, self.theirs.document);
            let known = known.or_else(|_| unit_of(unit, self.ours.document));
            known.ok().map(|unit| unit.part)
        });
        Loose { difference, part }
    }

    /// Убранного в ветке нет: о нём спрашивают ту, куда принимают.
    fn home(&self, object: &ObjectId) -> Option<Home> {
        self.theirs.home(object).or_else(|| self.ours.home(object))
    }

    fn seated(&self, clip: ClipId) -> Option<Seated<'_>> {
        let own = self.theirs.clips.get(&clip);
        own.or_else(|| self.ours.clips.get(&clip)).copied()
    }

    fn group(&self, one: &Loose<'_>) -> Group {
        match self.home(one.object()) {
            Some(Home::Clip(clip)) => match self.seated(clip) {
                Some(seated) if is_caption(seated.clip) => {
                    Group::Captions(seated.sequence, seated.track)
                }
                _ => Group::Clip(clip),
            },
            Some(Home::Track(track)) => Group::Track(track),
            Some(Home::Media(media)) => Group::Media(media),
            None => match one.object() {
                ObjectId::Marker(id) => Group::Marker(*id),
                ObjectId::Project => {
                    let part = one.difference.unit.part.as_deref().unwrap_or_default();
                    if part.starts_with("music") {
                        Group::Music
                    } else {
                        Group::Settings
                    }
                }
                // Виды графики — её же часть.
                ObjectId::Look { compound, .. } => {
                    Group::Other(ObjectId::Compound(*compound).to_string())
                }
                other => Group::Other(other.to_string()),
            },
        }
    }

    fn object(&self, group: &Group, loose: &[Loose<'_>], company: &mut Company) -> ChangedObject {
        let mut summary = None;
        let rows = if let Group::Captions(..) = group {
            let rows = self.captions(loose, company);
            summary = (rows.len() > 1).then(|| summary_of(rows.iter().map(|(kind, _)| *kind)));
            rows.into_iter().map(|(_, row)| row).collect()
        } else {
            let rows = self.rows(loose, company);
            rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>()
        };
        ChangedObject {
            key: format!("{group:?}"),
            title: self.title(group, loose),
            summary,
            spot: rows.iter().find_map(|row: &ChangeRow| row.spot),
            rows,
        }
    }

    /// Каждый субтитр — одна строка со всем, что в нём поменяли.
    fn captions(&self, loose: &[Loose<'_>], company: &mut Company) -> Vec<(Kind, ChangeRow)> {
        let mut clips: BTreeMap<ClipId, Vec<&Loose<'_>>> = BTreeMap::new();
        for one in loose {
            let Some(Home::Clip(clip)) = self.home(one.object()) else {
                continue;
            };
            clips.entry(clip).or_default().push(one);
        }
        let mut clips: Vec<_> = clips.into_iter().collect();
        let start = |clip: &ClipId| self.seated(*clip).map(|own| own.clip.start());
        clips.sort_by_key(|(clip, _)| start(clip));
        let rows = clips.into_iter().filter_map(|(clip, parts)| {
            let rows = self.rows(parts, company);
            let kind = rows.iter().map(|(kind, _)| *kind).max()?;
            let words: Vec<_> = rows.iter().map(|(_, row)| row.words.clone()).collect();
            let title = self.seated(clip)?.clip.title();
            let (mut units, mut brings) = (Vec::new(), Vec::new());
            for (_, row) in rows {
                units.extend(row.units);
                brings.extend(row.brings);
            }
            Some((
                kind,
                ChangeRow {
                    title: Some(words::quote(title)),
                    words: words.join(", "),
                    units,
                    brings,
                    empties: Vec::new(),
                    spot: self.spot(&ObjectId::Clip(clip.value())),
                },
            ))
        });
        rows.collect()
    }

    /// Строки одного объекта.
    fn rows<'l, 'd: 'l>(
        &self,
        loose: impl IntoIterator<Item = &'l Loose<'d>>,
        company: &mut Company,
    ) -> Vec<(Kind, ChangeRow)> {
        let loose: Vec<_> = loose.into_iter().collect();
        let is_of_host = |one: &Loose<'_>| {
            matches!(
                one.object(),
                ObjectId::Clip(_) | ObjectId::Track(_) | ObjectId::Media(_) | ObjectId::Compound(_)
            )
        };
        let host = loose.iter().find(|one| is_of_host(one) && one.is_whole());
        if let Some(host) = host {
            // Клип появился или ушёл целиком: его эффекты и маски — вместе с ним.
            let units = loose.iter().map(|one| one.difference.unit.clone());
            let units: Vec<_> = units.collect();
            let mut brings = Vec::new();
            if host.is_added() {
                brings = self.company_of(host.object(), company);
                brings.retain(|unit| !units.contains(unit));
            }
            let kind = match (host.is_added(), host.is_removed()) {
                (true, _) => Kind::Added,
                (_, true) => Kind::Removed,
                _ => Kind::Changed,
            };
            return vec![(
                kind,
                ChangeRow {
                    title: None,
                    words: self.words(host),
                    units,
                    brings,
                    empties: Vec::new(),
                    spot: self.spot(host.object()),
                },
            )];
        }
        let mut rows: Vec<(Kind, ChangeRow)> = Vec::new();
        let mut notes: BTreeMap<String, Vec<&Loose<'_>>> = BTreeMap::new();
        for one in loose.iter().filter(|one| !one.is_timing()) {
            if let ObjectId::Note(_) = one.object() {
                notes.entry(self.change(one)).or_default().push(one);
                continue;
            }
            rows.push((Kind::Changed, self.row(vec![one], self.words(one))));
        }
        for (change, parts) in notes {
            let words = match parts.len() {
                1 => format!("a note {change}"),
                count => format!("{count} notes {change}"),
            };
            rows.push((Kind::Changed, self.row(parts, words)));
        }
        let timing: Vec<_> = loose
            .iter()
            .copied()
            .filter(|one| one.is_timing())
            .collect();
        // Место сказано подробнее, чем начало отсчёта: там есть и дорожка.
        let place = |one: &&&Loose<'_>| one.part == Some(Part::Named("place"));
        if let Some(told) = timing.iter().find(place).or_else(|| timing.first()) {
            let mut row = self.row(timing.clone(), self.change(told));
            row.brings = self.new_track(told.object(), company);
            rows.insert(0, (Kind::Moved, row));
        }
        rows
    }

    fn row(&self, parts: Vec<&Loose<'_>>, words: String) -> ChangeRow {
        let spot = parts.first().and_then(|one| self.spot(one.object()));
        let units = parts.into_iter().map(|one| one.difference.unit.clone());
        ChangeRow {
            title: None,
            words,
            units: units.collect(),
            brings: Vec::new(),
            empties: Vec::new(),
            spot,
        }
    }

    /// Убранные дорожки, с которых перемена уносит клип: он убран вместе с ними или переехал.
    fn emptied(&self, row: &ChangeRow, closed: &HashMap<TrackId, Unit>) -> Vec<Unit> {
        let gone = row.units.iter().filter_map(|unit| {
            let ObjectId::Clip(id) = &unit.object else {
                return None;
            };
            let clip = ClipId::from_value(*id);
            let stood = self.ours.clips.get(&clip)?.track;
            let stands = self.theirs.clips.get(&clip).map(|seated| seated.track);
            let has_left = stands != Some(stood);
            let is_about_place = matches!(unit.part.as_deref(), None | Some("place"));
            closed.get(&stood).filter(|_| has_left && is_about_place)
        });
        gone.cloned().collect()
    }

    /// Дорожка, которая появилась ради этого клипа.
    fn new_track(&self, clip: &ObjectId, company: &mut Company) -> Vec<Unit> {
        let seated = self.seated_there(clip);
        let track = seated.map(|own| ObjectId::Track(own.track.value()));
        track.map_or_else(Vec::new, |track| company.claim(&track).collect())
    }

    /// Клип, каким он стоит в той ветке, откуда берут.
    fn seated_there(&self, clip: &ObjectId) -> Option<&Seated<'_>> {
        let ObjectId::Clip(id) = clip else {
            return None;
        };
        self.theirs.clips.get(&ClipId::from_value(*id))
    }

    /// Всё, что появилось вместе с новой вещью: у клипа — то, без чего его нет, у остального — оно само с внутренностями.
    fn company_of(&self, object: &ObjectId, company: &mut Company) -> Vec<Unit> {
        let Some(seated) = self.seated_there(object) else {
            return company.claim(object).collect();
        };
        let mut units = self.new_track(object, company);
        match seated.clip.content() {
            ClipContent::Media(media) => {
                units.extend(company.claim(&ObjectId::Media(media.value())));
            }
            ClipContent::Compound(compound) => {
                units.extend(company.claim(&ObjectId::Compound(compound.value())));
            }
            ClipContent::Instrument(played) => {
                let instrument = ObjectId::Instrument(played.instrument().value());
                units.extend(company.claim(&instrument));
                for pattern in played.patterns() {
                    units.extend(company.claim(&ObjectId::Pattern(pattern.value())));
                }
            }
            _ => {}
        }
        units
    }

    /// Слова о перемене вместе с именем того, что лежит на клипе: «Blur: radius 4 → 8».
    fn words(&self, one: &Loose<'_>) -> String {
        let change = self.change(one);
        match self.inner_name(one.object()) {
            Some(name) if one.is_added() || one.is_removed() => format!("{name} {change}"),
            Some(name) => format!("{name}: {change}"),
            None => change,
        }
    }

    fn change(&self, one: &Loose<'_>) -> String {
        let Difference { base, theirs, .. } = one.difference;
        self.about(one, |subject| {
            words::change(subject, base.as_ref(), theirs.as_ref())
        })
    }

    /// Внутрь графики, которой на экране ещё нет, до приёма не зайти: вести туда некуда.
    fn spot(&self, object: &ObjectId) -> Option<Spot> {
        let is_here = |spot: &Spot| self.ours.document.montage(spot.sequence).is_some();
        self.place_of(object).filter(is_here)
    }

    fn place_of(&self, object: &ObjectId) -> Option<Spot> {
        if let ObjectId::Marker(id) = object {
            let own = self.ours.marker(*id);
            let is_here = own.is_some();
            let (sequence, marker) = own.or_else(|| self.theirs.marker(*id))?;
            return Some(Spot {
                sequence,
                clip: None,
                marker: is_here.then(|| marker.id()),
                at: marker.at(),
            });
        }
        if let ObjectId::Transition(id) = object {
            let known = self.ours.transition(*id);
            let (sequence, _, at) = known.or_else(|| self.theirs.transition(*id))?;
            return Some(Spot {
                sequence,
                clip: None,
                marker: None,
                at,
            });
        }
        let Home::Clip(clip) = self.home(object)? else {
            return None;
        };
        // На экране ветка, куда принимают: клип ищут в ней, а нового там ещё нет — виден только его миг.
        let here = self.ours.clips.get(&clip);
        let seated = here.or_else(|| self.theirs.clips.get(&clip))?;
        Some(Spot {
            sequence: seated.sequence,
            clip: here.map(|own| own.clip.id()),
            marker: None,
            at: seated.clip.start().max(Time::ZERO),
        })
    }

    fn disputes(&self, disputed: &[Loose<'_>]) -> Vec<DisputedChange> {
        let mut disputes: Vec<DisputedChange> = Vec::new();
        let mut timed: HashMap<String, usize> = HashMap::new();
        for one in disputed {
            let Difference {
                unit,
                base,
                ours,
                theirs,
                rule,
                because_of,
                ..
            } = one.difference;
            let stand = Sides {
                mine: ours.clone(),
                theirs: theirs.clone(),
            };
            if one.is_timing() {
                let name = unit.object.to_string();
                if let Some(known) = timed.get(&name) {
                    disputes[*known].units.push(unit.clone());
                    disputes[*known].sides.push(stand);
                    continue;
                }
                timed.insert(name, disputes.len());
            }
            let clash = if rule.is_some() || because_of.is_some() {
                Clash::DoNotFit
            } else {
                Clash::SameThing
            };
            let sides = [ours.as_ref(), theirs.as_ref()];
            let told = self.about(one, |subject| {
                words::dispute(subject, base.as_ref(), sides, clash)
            });
            let host = self.title(&self.group(one), std::slice::from_ref(one));
            let title = match (self.home(one.object()), self.inner_name(one.object())) {
                (Some(Home::Clip(clip)), None) => self.clip_title(clip),
                (_, Some(inner)) => format!("{host} · {inner}"),
                _ => host,
            };
            disputes.push(DisputedChange {
                title,
                was: told.was,
                mine: told.mine,
                theirs: told.theirs,
                units: vec![unit.clone()],
                sides: vec![stand],
                spot: self.spot(one.object()),
            });
        }
        disputes
    }
}

fn is_caption(clip: &Clip) -> bool {
    let text = clip.text_presentation();
    text.is_some_and(|text| matches!(text.kind(), TextKind::Subtitle { .. }))
}

/// «14 moved, 1 removed».
fn summary_of(kinds: impl Iterator<Item = Kind>) -> String {
    let mut counts: BTreeMap<Kind, usize> = BTreeMap::new();
    for kind in kinds {
        *counts.entry(kind).or_default() += 1;
    }
    let told = counts.into_iter();
    let told: Vec<_> = told
        .map(|(kind, count)| format!("{count} {}", kind.word()))
        .collect();
    told.join(", ")
}

#[cfg(test)]
mod tests;
