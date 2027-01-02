//! Что руки узнали об управлениях окна: на что нажали, что это доказало и до чего не дотянулись.
use super::{hand::Step, proof::Proof, screen::Control};
use std::collections::{BTreeMap, BTreeSet};

/// Что вышло.
#[derive(Debug)]
pub(super) struct Pressed {
    pub(super) state: String,
    /// Чем открыли то, где лежит управление.
    pub(super) way: Vec<String>,
    /// То же для руки: по этому пути к нему возвращаются.
    pub(super) steps: Vec<Step>,
    pub(super) step: Step,
    pub(super) control: Control,
    pub(super) proof: Proof,
    /// Вела ли рука: пока она ведёт, просьбы повторяются каждый кадр.
    pub(super) is_dragged: bool,
}

impl Pressed {
    /// Как это управление названо в списке. Строки одного списка — одна ручка: их перечень растёт вместе с форматами и моделями, а смысл у него один.
    pub(super) fn shown(&self) -> String {
        match self.way.last() {
            Some(list) if list.starts_with("ComboBox") => format!("строка списка {list}"),
            _ => self.control.plain(),
        }
    }

    /// Где оно встретилось: состояние окна и чем открыли то, на чём оно лежит.
    pub(super) fn met(&self) -> String {
        let way = std::iter::once(self.state.as_str()).chain(self.way.iter().map(String::as_str));
        way.collect::<Vec<_>>().join(" / ")
    }
}

/// Управление и как до него дойти: нажали впустую или ещё не нажимали.
#[derive(Clone, Debug)]
pub(super) struct Empty {
    pub(super) state: String,
    pub(super) way: Vec<Step>,
    pub(super) step: Step,
}

/// Вид, подпись и имена: одинаковые управления рисует одно место кода.
pub(super) type Kind = (String, Vec<String>);

/// Сколько раз на такое нажали и что оно этим доказало.
#[derive(Clone, Debug, Default)]
pub(super) struct Record {
    pub(super) times: usize,
    /// Сколько из них было ещё до этого круга.
    before: usize,
    /// Имена, до которых довело оно само или то, что оно открыло: список — своими строками, кнопка — окошком.
    pub(super) proven: BTreeSet<String>,
}

impl Record {
    /// Доказало ли хоть что-то из обещанного.
    pub(super) fn proves_any_of(&self, names: &[String]) -> bool {
        names.iter().any(|name| self.proven.contains(name))
    }
}

/// Управление и его имена — как их пишут в списках.
pub(super) fn listed((told, names): &Kind) -> String {
    format!("{told} [{}]", names.join(" "))
}

/// Почему на увиденное не нажали.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unpressed {
    /// Выключено: сейчас этого сделать нельзя.
    Disabled,
    /// Закрыто другим.
    Covered,
}

/// Куда записывать нажатие.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    pub(super) kind: Kind,
    pub(super) rank: Rank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rank {
    First,
    /// На экране есть такое же выше, но о другом: о первой дорожке, первом эффекте.
    Second,
    /// Строка раскрытого списка. Доказывать каждую незачем: за неё отвечает сам список.
    Row,
}

/// В скольких состояниях пробуют управление, пока его обещание никем не доказано.
const TRIES: usize = 8;
/// То же, когда до имени уже довело другое управление, а само оно ещё нет.
const OWN_TRIES: usize = 2;
/// Столько других состояний помнят об одном управлении.
pub(super) const LATER: usize = 40;

/// Что узнал обход.
#[derive(Debug, Default)]
pub(super) struct Found {
    /// Что доказало каждое управление само.
    pub(super) known: BTreeMap<Kind, Record>,
    /// То же о втором из одинаковых: о второй дорожке, втором эффекте.
    pub(super) second: BTreeMap<Kind, Record>,
    /// Строки раскрытых списков.
    pub(super) rows: BTreeMap<Kind, Record>,
    /// До чего довело хоть одно нажатие.
    pub(super) reached: BTreeSet<String>,
    /// До чего руку доводят другие проверки.
    elsewhere: BTreeSet<String>,
    /// Нажатия, которые обещали имя и ни до чего не довели.
    pub(super) empty: Vec<Empty>,
    /// Где ещё видели управление, на которое больше не жмут: там оно, может быть, и сработает. Копить все места незачем.
    pub(super) later: BTreeMap<Place, Vec<Empty>>,
    /// Имена, которые видели на управлениях. Нажимают не на все: строки одного длинного списка ведут к одному.
    pub(super) seen: BTreeSet<String>,
    /// Всё увиденное, с числами в подписи и без них: строка списка об управлении, которого больше нет, лишняя.
    pub(super) met: BTreeSet<Kind>,
    /// В каких панелях видели каждое управление.
    stands: BTreeMap<Kind, BTreeSet<String>>,
    /// Что лежит в меню и окошках, которые открывает нажатие. Открывают такое меню в одном-двух местах, а стоит оно и в остальных.
    inside: BTreeMap<Kind, BTreeSet<Kind>>,
    pub(super) pressed: Vec<Pressed>,
    /// Что видели, но ни в одном состоянии не достали, и где.
    pub(super) out_of_reach: BTreeMap<Kind, (Unpressed, String)>,
    /// Одинаковые управления одного экрана, о которых не сказано, чем они различаются.
    pub(super) twins: BTreeMap<Kind, String>,
    /// У кого по правой кнопке не открылось ничего.
    pub(super) without_menu: BTreeSet<Kind>,
    /// Места, где обход упал.
    pub(super) fallen: BTreeSet<String>,
    /// Строки длинных списков, до которых не дошли: список и сколько их в нём.
    pub(super) skipped_rows: BTreeMap<String, usize>,
    /// Меню, в которые не зашли: они глубже, чем обход заходит.
    pub(super) too_deep: BTreeSet<String>,
}

impl Found {
    /// До этих имён руку уже доводят другие проверки.
    pub(super) fn knowing(reached: BTreeSet<String>) -> Self {
        Self {
            elsewhere: reached.clone(),
            reached,
            ..Self::default()
        }
    }

    /// То, с чего начинает одна рука в новом круге: всё, от чего зависит, нажимать ли.
    pub(super) fn apart(&self) -> Self {
        let known = |records: &BTreeMap<Kind, Record>| {
            let known = records.iter().map(|(kind, own)| {
                let own = Record {
                    before: own.times,
                    ..own.clone()
                };
                (kind.clone(), own)
            });
            known.collect()
        };
        Self {
            known: known(&self.known),
            second: known(&self.second),
            rows: known(&self.rows),
            reached: self.reached.clone(),
            elsewhere: self.elsewhere.clone(),
            without_menu: self.without_menu.clone(),
            ..Self::default()
        }
    }

    /// Прибавляет узнанное рукой, которая начинала с [`Found::apart`].
    pub(super) fn join(&mut self, own: Self) {
        let add = |records: &mut BTreeMap<Kind, Record>, learned: BTreeMap<Kind, Record>| {
            for (kind, learned) in learned {
                let record = records.entry(kind).or_default();
                record.times += learned.times - learned.before;
                record.proven.extend(learned.proven);
            }
        };
        add(&mut self.known, own.known);
        add(&mut self.second, own.second);
        add(&mut self.rows, own.rows);
        self.reached.extend(own.reached);
        self.empty.extend(own.empty);
        for place in own.later.into_values().flatten() {
            self.keep_for_later(place);
        }
        self.seen.extend(own.seen);
        self.met.extend(own.met);
        for (kind, panels) in own.stands {
            self.stands.entry(kind).or_default().extend(panels);
        }
        for (kind, inside) in own.inside {
            self.inside.entry(kind).or_default().extend(inside);
        }
        self.pressed.extend(own.pressed);
        for (kind, met) in own.out_of_reach {
            self.out_of_reach.entry(kind).or_insert(met);
        }
        for (kind, met) in own.twins {
            self.twins.entry(kind).or_insert(met);
        }
        self.without_menu.extend(own.without_menu);
        self.fallen.extend(own.fallen);
        for (list, skipped) in own.skipped_rows {
            let most = self.skipped_rows.entry(list).or_default();
            *most = skipped.max(*most);
        }
        self.too_deep.extend(own.too_deep);
    }

    /// Стоит ли нажать: такого ещё не было, или само оно обещанного пока не доказало, а в другом состоянии может и доказать.
    pub(super) fn wants(&self, place: &Place) -> bool {
        let Some(record) = self.recorded(place) else {
            return true;
        };
        let names = &place.kind.1;
        let is_whole = names.iter().all(|name| record.proven.contains(name));
        // Запасное имя доказало такое же управление — своего довольно одного.
        let is_proven = is_whole || record.proves_any_of(names) && self.knows_spare_names(names);
        let is_reached = names.iter().all(|name| self.reached.contains(name));
        let tries = if is_reached { OWN_TRIES } else { TRIES };
        record.times == 0 || !is_proven && record.times < tries
    }

    /// Больше на это нажимать незачем: оно доказало обещанное, а не обещало ничего — на него уже нажали.
    pub(super) fn is_settled(&self, place: &Place) -> bool {
        let names = &place.kind.1;
        let record = self.recorded(place);
        record.is_some_and(|own| match names.is_empty() {
            true => own.times > 0,
            false => own.proves_any_of(names),
        })
    }

    fn recorded(&self, place: &Place) -> Option<&Record> {
        let records = match place.rank {
            Rank::First => &self.known,
            Rank::Second => &self.second,
            Rank::Row => &self.rows,
        };
        records.get(&place.kind)
    }

    pub(super) fn record(&mut self, place: &Place) -> &mut Record {
        let records = match place.rank {
            Rank::First => &mut self.known,
            Rank::Second => &mut self.second,
            Rank::Row => &mut self.rows,
        };
        records.entry(place.kind.clone()).or_default()
    }

    /// Здесь на него не нажали, а ничего ещё не доказано: запоминает, где его видели.
    pub(super) fn keep_for_later(&mut self, place: Empty) {
        let kept = self.later.entry(place.step.place.clone()).or_default();
        if kept.len() < LATER && kept.iter().all(|own| own.state != place.state) {
            kept.push(place);
        }
    }

    /// Увидели, но не нажали.
    pub(super) fn miss(&mut self, kind: Kind, why: Unpressed, state: &str) {
        let met = self.out_of_reach.entry(kind);
        met.or_insert_with(|| (why, state.to_owned()));
    }

    pub(super) fn see(&mut self, shown: &[Control]) {
        for own in shown {
            self.seen.extend(own.deeds.iter().cloned());
            for told in [own.told(), own.plain()] {
                self.met.insert((told, own.deeds.clone()));
            }
            if let Some(panel) = &own.panel {
                let panels = self.stands.entry(own.kind()).or_default();
                panels.insert(panel.clone());
            }
        }
    }

    /// Нажатие на `opener` открыло `new`.
    pub(super) fn open(&mut self, opener: &Control, new: &[Control]) {
        // Раскрытый раздел и сменившаяся страница — это уже не меню: в другой панели та же кнопка покажет своё.
        let is_in_menu = |own: &&Control| own.panel == opener.panel && !own.is_beside(opener);
        let same = new.iter().filter(is_in_menu);
        let inside = self.inside.entry(opener.kind()).or_default();
        inside.extend(same.map(Control::kind));
    }

    /// В каких панелях бывают управления каждого имени и чем это видно: и те, что стоят на экране, и те, что лежат в таком же меню другой панели.
    pub(super) fn panels(&self) -> BTreeMap<String, BTreeMap<String, String>> {
        let mut stands = self.stands.clone();
        loop {
            let before = stands.clone();
            for (opener, inside) in &self.inside {
                let panels = before.get(opener).cloned().unwrap_or_default();
                for own in inside {
                    let known = stands.entry(own.clone()).or_default();
                    // Одинаково подписанное в чужой панели — уже другая кнопка: меню повторяют разделы одной.
                    let whole = |panel: &str| panel.split('/').next().map(str::to_owned);
                    let here: BTreeSet<_> = known.iter().map(|own| whole(own)).collect();
                    let same = panels.iter().filter(|panel| here.contains(&whole(panel)));
                    known.extend(same.cloned());
                }
            }
            if stands == before {
                break;
            }
        }
        let mut by_name: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for ((told, names), panels) in &stands {
            for name in names {
                let known = by_name.entry(name.clone()).or_default();
                for panel in panels {
                    known.entry(panel.clone()).or_insert_with(|| told.clone());
                }
            }
        }
        by_name
    }

    /// Одинаковые на одном экране обязаны сказать, о ком каждое: иначе и рука, и программа путают их.
    pub(super) fn compare(&mut self, state: &str, shown: &[Control]) {
        for (index, own) in shown.iter().enumerate() {
            let is_twin = |other: &Control| {
                other.is_like(own) && other.label == own.label && other.about == own.about
            };
            let twin = shown[..index].iter().find(|other| is_twin(other));
            let Some(twin) = twin.filter(|_| !own.deeds.is_empty()) else {
                continue;
            };
            let met = self.twins.entry((own.told(), own.deeds.clone()));
            met.or_insert_with(|| {
                let (one, other) = (twin.middle(), own.middle());
                format!("{state}: {one:?} и {other:?}, оба о {:?}", own.about)
            });
        }
    }

    /// Оставляет среди недоступного только то, чего не достали нигде. Выключенное подписано с причиной после точки, и без неё это уже знакомое управление.
    pub(super) fn forget_what_was_reached(&mut self) {
        let Self {
            pressed,
            out_of_reach,
            ..
        } = self;
        let pressed: BTreeSet<&Kind> = pressed.iter().map(|own| &own.step.place.kind).collect();
        out_of_reach.retain(|(told, names), _| {
            let own = told.split(". ").next().unwrap_or_default();
            let whole = (format!("{own}»"), names.clone());
            let is_known = |kind: &Kind| pressed.contains(kind);
            !is_known(&(told.clone(), names.clone())) && !is_known(&whole)
        });
    }

    /// Довело ли до этого имени хоть одно управление с такими же обещаниями: ключ все ручки раздела ставят одной дорогой.
    pub(super) fn proves_together(&self, names: &[String], name: &str) -> bool {
        let records = self.known.iter().chain(&self.second);
        let mut alike = records.filter(|((_, own), _)| own == names);
        alike.any(|(_, record)| record.proven.contains(name))
    }

    /// Доказаны ли все эти имена хоть кем-нибудь из таких же управлений или другой проверкой. По этому же судят и правила.
    pub(super) fn knows_spare_names(&self, names: &[String]) -> bool {
        let mut names_left = names.iter();
        names_left.all(|name| self.elsewhere.contains(name) || self.proves_together(names, name))
    }

    /// Имена, которые называют сами управления.
    pub(super) fn promised(&self) -> BTreeSet<String> {
        self.seen.clone()
    }

    /// До чего довели нажатия.
    pub(super) fn reached(&self) -> impl Iterator<Item = String> {
        let pressed = self.pressed.iter();
        pressed.flat_map(|own| own.proof.proven().cloned())
    }

    /// Управления без имени, которые до ядра не довели ни разу, и где одно из таких нашлось.
    pub(super) fn staying(&self) -> BTreeMap<String, String> {
        let silent = self.pressed.iter();
        let silent = silent.filter(|own| own.control.deeds.is_empty() && own.proof.is_empty());
        silent.map(|own| (own.shown(), own.met())).collect()
    }
}
