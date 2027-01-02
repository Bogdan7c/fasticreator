//! Что программа уже знает об эффектах: память, одна на пробующего, окно и чужие программы.
//!
//! Диска здесь нет: спрашивают её в каждом кадре. Кладёт сюда тот, кто пробует, а берёт каждый, кому надо знать, можно ли эффект рисовать. Чего здесь нет, того рисовать
//! нельзя.
use super::{Outcome, Refusal, once_each};
use crate::effect_permits::{EffectPermits, needs_trial};
use effect_catalog::{Effect, Fingerprint};
use media_engine::{effect_cost::EffectCost, playback::Wake};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

/// Что известно об эффекте прямо сейчас.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectStanding {
    /// Пробуют или вот-вот начнут.
    Checking,
    Passed(EffectCost),
    Refused(Refusal),
}

/// Эффекту отказали: об этом надо сказать.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectNews {
    pub effect: Arc<Effect>,
    pub refusal: Refusal,
}

/// Эффект и что о нём известно.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownEffect {
    pub effect: Arc<Effect>,
    /// `None` — его не пробовали и не собираются.
    pub standing: Option<EffectStanding>,
}

/// Откуда известно об эффекте. Нужен он там, где без пробы не обойтись, и порядок здесь — срочность.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sought {
    /// Его примеряют прямо сейчас: монтаж показан вместе с ним, а правки ещё нет.
    Shown,
    /// Он стоит в открытом монтаже.
    Montage,
    /// Его ждёт библиотека человека: без пробы плитка не появится.
    Library,
    /// Он просто лежит в папке человека. Сам по себе никому не нужен, но попросить о нём могут.
    Folder,
}

impl Sought {
    /// Нужна ли такому эффекту проба, о которой никто не просил.
    const fn is_needed(self) -> bool {
        !matches!(self, Self::Folder)
    }
}

/// Копия — та же самая память.
#[derive(Clone, Default)]
pub struct KnownEffects(Arc<Memory>);

#[derive(Default)]
struct Memory {
    seen: Mutex<Seen>,
    /// Кого будить, когда узнали новое.
    told: OnceLock<Wake>,
    /// Кого будить, когда понадобилась проба, о которой по документу не узнать.
    sought: OnceLock<Wake>,
}

#[derive(Default)]
struct Seen {
    permits: EffectPermits,
    settled: HashMap<Fingerprint, Settled>,
    /// Что пробуют сейчас.
    underway: HashSet<Fingerprint>,
    /// Где какие эффекты.
    sought: BTreeMap<Sought, Vec<Arc<Effect>>>,
    /// Растёт с каждым итогом.
    edition: u64,
}

struct Settled {
    effect: Arc<Effect>,
    outcome: Outcome,
    /// Который по счёту это итог.
    edition: u64,
}

impl Seen {
    /// Чем кончилось. `None` — ещё ничем: пробы не было, или её как раз повторяют, и прежний отказ уже ничего не значит.
    fn outcome(&self, effect: &Effect) -> Option<&Outcome> {
        let print = effect.fingerprint();
        let settled = self.settled.get(&print);
        let settled = settled.filter(|_| !self.underway.contains(&print));
        settled.map(|own| &own.outcome)
    }

    fn needed(&self) -> impl Iterator<Item = &Arc<Effect>> {
        let needed = self.sought.iter().filter(|(why, _)| why.is_needed());
        needed.flat_map(|(_, effects)| effects)
    }

    /// Пробуют ли его или вот-вот начнут, хотя просьбы не было.
    fn is_awaited(&self, effect: &Effect) -> bool {
        let print = effect.fingerprint();
        self.underway.contains(&print) || self.needed().any(|own| own.fingerprint() == print)
    }
}

impl From<&Outcome> for EffectStanding {
    fn from(outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Passed(cost) => Self::Passed(*cost),
            Outcome::Refused(refusal) => Self::Refused(refusal.clone()),
        }
    }
}

impl KnownEffects {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.0.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Какие эффекты можно рисовать. Копия дешёвая, и берут её одну на весь собираемый монтаж: итог приходит из другого потока.
    pub fn permits(&self) -> EffectPermits {
        self.seen().permits.clone()
    }

    /// Что известно об эффекте, который хотят показать. `None`: проба ему не нужна.
    pub fn standing(&self, effect: &Effect) -> Option<EffectStanding> {
        let seen = self.seen();
        let settled = seen.outcome(effect).map(EffectStanding::from);
        settled.or_else(|| {
            let is_checked = needs_trial(effect) || seen.is_awaited(effect);
            is_checked.then_some(EffectStanding::Checking)
        })
    }

    /// Все эффекты, о которых спрашивали или могут спросить: нужные раньше остальных, каждый по одному разу.
    pub fn all(&self) -> Vec<KnownEffect> {
        let seen = self.seen();
        let mut settled: Vec<_> = seen.settled.iter().collect();
        settled.sort_unstable_by_key(|(print, _)| **print);
        let settled = settled.into_iter().map(|(_, own)| &own.effect);
        let sought = seen.sought.values().flatten();
        let all = once_each(sought.chain(settled).cloned()).into_iter();
        let all = all.map(|effect| {
            let settled = seen.outcome(&effect).map(EffectStanding::from);
            let is_awaited = || seen.is_awaited(&effect);
            KnownEffect {
                standing: settled.or_else(|| is_awaited().then_some(EffectStanding::Checking)),
                effect,
            }
        });
        all.collect()
    }

    /// Ждёт ли пробы эффект, на который смотрят: до её итога в кадре его нет.
    pub fn is_picture_waiting(&self) -> bool {
        let seen = self.seen();
        let shown = [Sought::Shown, Sought::Montage];
        let mut shown = shown
            .iter()
            .filter_map(|why| seen.sought.get(why))
            .flatten();
        shown.any(|effect| seen.outcome(effect).is_none())
    }

    /// Каким эффектам нужна проба, прошла она уже или нет. То, на что смотрят, стоит раньше.
    pub fn needed(&self) -> Vec<Arc<Effect>> {
        once_each(self.seen().needed().cloned())
    }

    /// Понадобятся эти. Названное там же в прошлый раз забывают.
    pub fn seek(&self, why: Sought, effects: Vec<Arc<Effect>>) {
        let is_worth_telling = {
            let mut seen = self.seen();
            let mut fresh = effects.iter();
            let has_unknown = fresh.any(|own| !seen.settled.contains_key(&own.fingerprint()));
            let before = seen.sought.insert(why, effects);
            // Тот же список приходит из каждого кадра. А монтаж называет сам тот, кого пришлось бы будить.
            let is_same = before.as_ref() == seen.sought.get(&why);
            why.is_needed() && why != Sought::Montage && has_unknown && !is_same
        };
        if let Some(wake) = self.0.sought.get().filter(|_| is_worth_telling) {
            wake();
        }
    }

    /// Проба началась.
    pub fn begin(&self, effect: &Effect) {
        self.seen().underway.insert(effect.fingerprint());
        self.tell();
    }

    /// И кончилась.
    pub fn settle(&self, effect: &Arc<Effect>, outcome: Outcome) {
        {
            let mut seen = self.seen();
            let print = effect.fingerprint();
            seen.underway.remove(&print);
            seen.edition += 1;
            if let Outcome::Passed(cost) = outcome {
                seen.permits.allow(print, cost);
            }
            let settled = Settled {
                effect: Arc::clone(effect),
                outcome,
                edition: seen.edition,
            };
            seen.settled.insert(print, settled);
        }
        self.tell();
    }

    /// Пробуют ли его прямо сейчас.
    pub fn is_underway(&self, effect: &Effect) -> bool {
        self.seen().underway.contains(&effect.fingerprint())
    }

    /// Пробовать его сами больше не будут. Что о нём уже знают или узнают прямо сейчас, остаётся: это говорит больше.
    pub fn is_given_up(&self, effect: &Arc<Effect>, why: Refusal) {
        let print = effect.fingerprint();
        let is_known = {
            let seen = self.seen();
            seen.underway.contains(&print) || seen.settled.contains_key(&print)
        };
        if !is_known {
            self.settle(effect, Outcome::Refused(why));
        }
    }

    /// Сколько итогов уже было: дальше спрашивают, что пришло после них.
    pub fn edition(&self) -> u64 {
        self.seen().edition
    }

    /// Чем кончилась последняя проба эффекта, если кончилась она позже итога с этим номером.
    pub fn settled_since(&self, effect: &Effect, edition: u64) -> Option<Outcome> {
        let seen = self.seen();
        let own = seen.settled.get(&effect.fingerprint())?;
        (own.edition > edition).then(|| own.outcome.clone())
    }

    /// Кому отказали после итога с этим номером и какой номер у последнего: с ним спросят в другой раз. Разрешённые эффекты просто появятся в кадре, а остановленную
    /// человеком пробу он и так видел.
    pub fn refused_since(&self, edition: u64) -> (Vec<EffectNews>, u64) {
        let seen = self.seen();
        let fresh = seen.settled.values().filter(|own| own.edition > edition);
        let refused = fresh.filter_map(|own| match &own.outcome {
            Outcome::Passed(_) | Outcome::Refused(Refusal::Stopped) => None,
            Outcome::Refused(refusal) => Some(EffectNews {
                effect: Arc::clone(&own.effect),
                refusal: refusal.clone(),
            }),
        });
        (refused.collect(), seen.edition)
    }

    fn tell(&self) {
        if let Some(wake) = self.0.told.get() {
            wake();
        }
    }

    /// Кому рассказывать об итогах. Окно у программы одно.
    pub fn tells(&self, window: Wake) {
        let is_first = self.0.told.set(window).is_ok();
        debug_assert!(is_first, "окно у программы одно");
    }

    /// Кого будить, когда понадобилась проба эффекта, которого нет в документе.
    pub fn calls(&self, keeper: Wake) {
        let is_first = self.0.sought.set(keeper).is_ok();
        debug_assert!(is_first, "пробует эффекты кто-то один");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::sample_effect;
    use effect_catalog::EffectFiles;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Незнакомый эффект; у каждого имени свой отпечаток.
    fn effect(name: &str) -> Arc<Effect> {
        let kind = sample_effect();
        let files = kind.settings().unwrap().effect().files();
        let description = files.description.replacen("Anamorphic flare", name, 1);
        let shaders = files.shaders.iter();
        let shaders = shaders.map(|(name, text)| (name.as_str(), text.as_ref()));
        Arc::new(Effect::from_files(EffectFiles::new(&description, shaders)).unwrap())
    }

    /// Пока итога нет, рисовать нельзя. Новая проба прежнего отказа гасит его сразу, а прошедший пробу эффект из кадра не уходит.
    #[test]
    fn an_effect_is_drawn_only_after_it_has_passed() {
        let known = KnownEffects::default();
        let flare = effect("Flare");
        assert_eq!(known.standing(&flare), Some(EffectStanding::Checking));
        assert_eq!(known.permits().cost(&flare), None);
        let refusal = Refusal::Interrupted;
        known.settle(&flare, Outcome::Refused(refusal.clone()));
        assert_eq!(
            known.standing(&flare),
            Some(EffectStanding::Refused(refusal))
        );
        assert_eq!(known.permits().cost(&flare), None);
        known.begin(&flare);
        assert_eq!(known.standing(&flare), Some(EffectStanding::Checking));
        known.settle(&flare, Outcome::Passed(EffectCost::BUILT_IN));
        let passed = EffectStanding::Passed(EffectCost::BUILT_IN);
        assert_eq!(known.standing(&flare), Some(passed));
        assert_eq!(known.permits().cost(&flare), Some(EffectCost::BUILT_IN));
    }

    /// Картинка ждёт пробы того, что стоит в монтаже или что примеряют. Плитка библиотеки на неё не влияет.
    #[test]
    fn only_a_shown_effect_keeps_the_picture_waiting() {
        let known = KnownEffects::default();
        let [tile, flare] = ["Tile", "Flare"].map(effect);
        known.seek(Sought::Library, vec![tile]);
        assert!(!known.is_picture_waiting());
        known.seek(Sought::Montage, vec![Arc::clone(&flare)]);
        assert!(known.is_picture_waiting());
        known.settle(&flare, Outcome::Refused(Refusal::Interrupted));
        assert!(!known.is_picture_waiting());
    }

    /// Об отказе говорят один раз, а остановленную пробу человек остановил сам.
    #[test]
    fn a_refusal_is_news_only_once() {
        let known = KnownEffects::default();
        let [broken, stopped, passed] = ["Broken", "Stopped", "Passed"].map(effect);
        let start = known.edition();
        known.settle(&broken, Outcome::Refused(Refusal::Interrupted));
        known.settle(&stopped, Outcome::Refused(Refusal::Stopped));
        known.settle(&passed, Outcome::Passed(EffectCost::BUILT_IN));
        let (news, last) = known.refused_since(start);
        let names: Vec<_> = news.iter().map(|news| news.effect.name()).collect();
        assert_eq!(names, ["Broken"]);
        assert_eq!(last, known.edition());
        assert_eq!(known.refused_since(last), (Vec::new(), last));
        assert!(known.settled_since(&broken, start).is_some());
        assert_eq!(known.settled_since(&broken, known.edition()), None);
    }

    /// То, что примеряют, проверяют раньше монтажа, а плитка библиотеки ждёт своей очереди. То, что просто лежит в папке, само не пробуют.
    #[test]
    fn what_is_looked_at_goes_first_and_a_known_list_wakes_nobody() {
        let known = KnownEffects::default();
        let woken = Arc::<AtomicUsize>::default();
        let bell = Arc::clone(&woken);
        known.calls(Arc::new(move || {
            bell.fetch_add(1, Ordering::Relaxed);
        }));
        let woken = || woken.load(Ordering::Relaxed);
        let [shown, used, tile, spare] = ["Shown", "Used", "Tile", "Spare"].map(effect);
        known.seek(Sought::Folder, vec![spare.clone()]);
        known.seek(Sought::Montage, vec![used.clone()]);
        assert_eq!(
            woken(),
            0,
            "о монтаже говорит тот, кто пробует, а папка подождёт"
        );
        known.seek(Sought::Library, vec![tile.clone(), used.clone()]);
        known.seek(Sought::Shown, vec![shown.clone()]);
        assert_eq!(woken(), 2);
        known.seek(Sought::Shown, vec![shown.clone()]);
        assert_eq!(woken(), 2, "список тот же");
        let names = |effects: Vec<Arc<Effect>>| -> Vec<String> {
            effects.iter().map(|own| own.name().to_owned()).collect()
        };
        assert_eq!(names(known.needed()), ["Shown", "Used", "Tile"]);
        known.settle(&used, Outcome::Passed(EffectCost::BUILT_IN));
        known.seek(Sought::Shown, vec![used]);
        assert_eq!(woken(), 2, "о нём уже всё известно");
        let all = known.all();
        let spare = all.iter().find(|own| own.effect == spare).unwrap();
        assert_eq!(spare.standing, None);
        let names = names(all.into_iter().map(|own| own.effect).collect());
        assert_eq!(names, ["Used", "Tile", "Spare"], "показанного больше нет");
    }

    /// Встроенному проба не нужна вовсе.
    #[test]
    fn a_built_in_effect_is_never_checked() {
        let own = &effect_catalog::built_in::transitions()[0];
        assert_eq!(KnownEffects::default().standing(own), None);
    }
}
