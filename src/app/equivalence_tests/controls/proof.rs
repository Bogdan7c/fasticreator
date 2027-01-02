//! Что доказывает одно нажатие: до какого имени довело, о ком, сколько раз и чем кончилось.
use super::screen::Control;
use crate::{
    app::{
        editing_tests::Window,
        reached::{self, End, Reached},
    },
    model::ids::ClipId,
    session::works::Ticket,
    widgets::deed::{ONE_OF_THEM, UNDER_PLAYHEAD, WHO_CAN},
};
use protocol::{JobState, ObjectId};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// Столько ждут, пока просьбу составят. Делают это за миллисекунды. Дольше стоит только та, что начнётся вслед за другой работой.
const PATIENCE: Duration = Duration::from_secs(3);

/// Об этом окно просит само: у проекта появилась своя папка, и в ней ищут недописанные записи голоса.
const BY_ITSELF: &str = "voice.find_unfinished";

/// Так в журнале говорит о себе просмотр. Следом за делом или за переходом в другой монтаж он идёт сам.
const PLAYBACK: &str = "player.";

/// Одна просьба окна, когда уже известно, приняли ли её.
#[derive(Clone, Debug)]
pub(super) struct Made {
    pub(super) name: String,
    pub(super) words: BTreeSet<String>,
    /// Клипы, связанные с названными: звук идёт за своей картинкой, и просят об одном из пары.
    partners: BTreeSet<String>,
    pub(super) end: Verdict,
}

impl Made {
    fn objects(&self) -> impl Iterator<Item = &String> {
        self.words.iter().filter(|word| kind_of(word).is_some())
    }

    fn is_about(&self, whom: &String) -> bool {
        self.words.contains(whom) || self.partners.contains(whom)
    }
}

/// Какого вида предмет назван: «clip» у «clip:12», «force» у «force:3/1». `None` — это не имя предмета.
fn kind_of(word: &str) -> Option<&str> {
    let (kind, _) = word.split_once(':')?;
    let is_known = word.parse::<ObjectId>().is_ok() || kind == "variant";
    is_known.then_some(kind)
}

/// Так начинаются имена всех дел с настройками: у настройки вместо номера своё имя.
const SETTINGS: &str = "settings.";

const FOR_CAPTIONS: &str = "captions.edit";

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Verdict {
    /// Правка вошла в документ, настройка сменилась, работу взяли.
    Done,
    /// Приняли, но менять было нечего.
    Same,
    /// Показали кадр под рукой.
    Shown,
    Refused(String),
    /// Просьба всё ещё ждёт, и взяли ли её, неизвестно.
    Waits,
}

/// Что вышло из нажатия.
#[derive(Clone, Debug, Default)]
pub(super) struct Proof {
    pub(super) made: Vec<Made>,
    /// Сколько записей прибавилось в истории правок.
    pub(super) steps: usize,
    /// Сказало ли окно что-нибудь человеку.
    pub(super) is_told: bool,
}

/// Окно перед нажатием: после него видно, сколько записей прибавилось.
pub(super) struct Before {
    steps: usize,
}

impl Before {
    pub(super) fn of(window: &mut Window) -> Self {
        reached::take();
        window.app().state.last_notice = None;
        Self {
            steps: steps_in(window),
        }
    }

    pub(super) fn proof(self, window: &mut Window) -> Proof {
        let made: Vec<Made> = reached::take()
            .into_iter()
            .map(|own| decided(window, own))
            .collect();
        // Пока до ядра не дошло ничего, не сдвинулась и история.
        let steps = match made.is_empty() {
            true => 0,
            false => steps_in(window).saturating_sub(self.steps),
        };
        let is_told = window.app().state.last_notice.is_some();
        Proof {
            made,
            steps,
            is_told,
        }
    }
}

fn steps_in(window: &mut Window) -> usize {
    let past = window.app().controller.past();
    past.expect("история показанной ветки").len()
}

fn partners_of(window: &mut Window, words: &BTreeSet<String>) -> BTreeSet<String> {
    let document = window.app().document();
    let named = words.iter().filter_map(|word| match word.parse().ok()? {
        ObjectId::Clip(clip) => Some(ClipId::from_value(clip)),
        _ => None,
    });
    let partners = named.flat_map(|clip| document.linked_partners(clip));
    partners
        .map(|clip| ObjectId::Clip(clip.value()).to_string())
        .collect()
}

fn decided(window: &mut Window, own: Reached) -> Made {
    let Reached { name, words, end } = own;
    let end = match end {
        End::Done | End::Handed => Verdict::Done,
        End::Same => Verdict::Same,
        End::Shown => Verdict::Shown,
        End::Refused(why) => Verdict::Refused(why),
        End::Asked(ticket) => verdict_on(window, &ticket),
    };
    let partners = match name == FOR_CAPTIONS {
        // Вид у субтитров из речи общий: просьба правит все и номеров не называет.
        true => {
            let captions = window.app().document().captions();
            let captions = captions.map(|own| ObjectId::Clip(own.id().value()).to_string());
            captions.collect()
        }
        false => partners_of(window, &words),
    };
    Made {
        name,
        words,
        partners,
        end,
    }
}

/// Взяли ли работу. Чем она кончится, здесь не смотрят: исполнители в обходе подставные, а итоги доказывают намерения.
fn verdict_on(window: &mut Window, ticket: &Ticket) -> Verdict {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if ticket.is_placed() {
            return Verdict::Done;
        }
        match window.app().controller.work_state(ticket) {
            JobState::Failed { refusal } => return Verdict::Refused(format!("{refusal:?}")),
            // Просить стало не о чем раньше, чем её составили: так кончается и отмена.
            JobState::Cancelled => return Verdict::Same,
            _ if Instant::now() > deadline => return Verdict::Waits,
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

impl Proof {
    pub(super) fn is_empty(&self) -> bool {
        self.made.is_empty()
    }

    /// Имена, которые нажатие и правда исполнило: что-то поменялось или показано под рукой. Отказ, «менять нечего» и «ещё неизвестно» не доказывают ничего.
    pub(super) fn proven(&self) -> impl Iterator<Item = &String> {
        let made = self.made.iter();
        let made = made.filter(|own| matches!(own.end, Verdict::Done | Verdict::Shown));
        made.map(|own| &own.name)
    }

    /// До чего довело, а в имени управления этого нет.
    pub(super) fn undeclared<'a>(
        &self,
        declared: impl IntoIterator<Item = &'a str>,
    ) -> BTreeSet<&String> {
        let declared: BTreeSet<&str> = declared.into_iter().collect();
        let names: BTreeSet<&String> = self.made.iter().map(|own| &own.name).collect();
        // Просят о просмотре по одному делу за нажатие. Пауза вместе с переходом — это уже следствие: открыли другой монтаж.
        let has_deed = names.len() > 1;
        // Настройку владельца программе не сменить. Ошибка — если управление при этом обещает ей `settings.set` и ничего обещанного не сделало; промолчало — всё верно.
        let keeps_word =
            declared.is_empty() || names.iter().any(|name| declared.contains(name.as_str()));
        let is_told = |name: &str| match name {
            reached::OWNER_ONLY => !keeps_word,
            // Отказ полки. Имя самой просьбы записано раньше.
            reached::SHELF => false,
            _ => true,
        };
        let meant = names.into_iter().filter(|name| {
            let is_deed = !name.starts_with(PLAYBACK);
            (!has_deed || is_deed) && is_told(name) && *name != BY_ITSELF
        });
        meant
            .filter(|name| !declared.contains(name.as_str()))
            .collect()
    }

    /// Отказы. О том, чего окно просит само, здесь не судят.
    pub(super) fn refused(&self) -> impl Iterator<Item = String> {
        let asked = self.made.iter().filter(|own| own.name != BY_ITSELF);
        asked.filter_map(|own| match &own.end {
            Verdict::Refused(why) => Some(format!("{}: {why}", own.name)),
            _ => None,
        })
    }

    /// Исполнено больше одного раза. Движение руки настройка повторяет каждый кадр, и это не повтор: `is_drag`.
    pub(super) fn doubled(&self, is_drag: bool) -> Option<String> {
        if self.steps > 1 {
            return Some(format!("в истории прибавилось {} записи", self.steps));
        }
        if is_drag {
            return None;
        }
        let mut counts: BTreeMap<(&str, &BTreeSet<String>), usize> = BTreeMap::new();
        for own in self.made.iter().filter(|own| own.end == Verdict::Done) {
            *counts.entry((&own.name, &own.words)).or_default() += 1;
        }
        let twice = counts.into_iter().find(|(_, count)| *count > 1);
        twice.map(|((name, words), count)| format!("{name} {count} раза подряд о {words:?}"))
    }

    /// Сделано не о том, на чём стоит управление, или оно о своём предмете не сказало.
    pub(super) fn astray(&self, control: &Control) -> Option<String> {
        let made = self.made.iter();
        let made = made.filter(|own| control.deeds.contains(&own.name));
        let made = made.filter(|own| matches!(own.end, Verdict::Done | Verdict::Shown));
        let (settings, edits): (Vec<&Made>, Vec<&Made>) =
            made.partition(|own| own.name.starts_with(SETTINGS));
        let wrong = astray_settings(&settings, control);
        let wrong = wrong.or_else(|| other_knob(&edits, control));
        wrong.or_else(|| astray_edits(&edits, control, self.is_told))
    }
}

/// Строка настроек бывает о двух сразу, и меняют в ней что-то одно. О чём она, сказано ближним кругом.
fn astray_settings(made: &[&Made], control: &Control) -> Option<String> {
    let changed = made.first()?;
    let named = control.about.first();
    let is_own = named.is_some_and(|circle| circle.iter().any(|whom| changed.is_about(whom)));
    (!is_own).then(|| format!("стоит на {named:?}, а сменило {:?}", changed.words))
}

/// Ближним кругом ручка называет саму себя, словом языка: «radius». Тогда это слово обязано быть и в просьбе. В `key.set` перед ним бывает раздел: «shape.radius».
fn other_knob(made: &[&Made], control: &Control) -> Option<String> {
    let [knob] = control.about.first()?.as_slice() else {
        return None;
    };
    let is_mark =
        [UNDER_PLAYHEAD, ONE_OF_THEM, WHO_CAN].contains(&knob.as_str()) || knob.contains(':');
    let is_it =
        |word: &String| word == knob || word.rsplit_once('.').is_some_and(|(_, own)| own == knob);
    let is_named = made.iter().any(|own| own.words.iter().any(is_it));
    (!is_mark && !made.is_empty() && !is_named).then(|| {
        let told: Vec<_> = made.iter().map(|own| (&own.name, &own.words)).collect();
        format!("это «{knob}», а в просьбе такого нет: {told:?}")
    })
}

/// У правки сверяют ближний круг, в котором есть предметы того же вида: кнопка эффекта правит этот эффект, а ползунок нескольких клипов — каждый из них. `is_told` — окно
/// при этом что-то сказало.
fn astray_edits(made: &[&Made], control: &Control, is_told: bool) -> Option<String> {
    let done: BTreeSet<&String> = made.iter().flat_map(|own| own.objects()).collect();
    let kinds: BTreeSet<&str> = done.iter().filter_map(|word| kind_of(word)).collect();
    if kinds.is_empty() {
        // Вставить можно и новое, а правка субтитров касается всех сразу: предмета в такой просьбе нет.
        return None;
    }
    let is_alike = |whom: &&String| kind_of(whom).is_some_and(|kind| kinds.contains(kind));
    let circles = control.about.iter();
    let mut circles = circles.map(|circle| circle.iter().filter(is_alike).collect::<Vec<_>>());
    let own = circles.find(|circle| !circle.is_empty());
    let told = || {
        let told: Vec<_> = made.iter().map(|own| (&own.name, &own.words)).collect();
        format!("{told:?}")
    };
    let all = control.about.iter().flatten();
    let takes_what_is_shown = all.clone().any(|own| own == UNDER_PLAYHEAD);
    let takes_one = all.clone().any(|own| own == ONE_OF_THEM);
    let takes_able = all.clone().any(|own| own == WHO_CAN);
    // Сделанное мимо всех названных. Сосед на склейке и пара со звуком — не лишние.
    let is_beside = |own: &[&String]| {
        let is_one = |made: &&&Made| own.iter().any(|whom| made.is_about(whom));
        let kind = own.first().and_then(|whom| kind_of(whom));
        let is_alike = |made: &&&Made| made.objects().any(|whom| kind_of(whom) == kind);
        let mut beside = made.iter().filter(is_alike).filter(|made| !is_one(made));
        beside.next().is_some()
    };
    match own {
        // Не выделено ничего: кого взяли под курсором времени, заранее не сказать.
        None if takes_what_is_shown => None,
        None => Some(format!(
            "о {kinds:?} не сказано ничего, а сделано {}",
            told()
        )),
        Some(own) if is_beside(&own) && !takes_what_is_shown => {
            Some(format!("стоит на {own:?}, а сделано и мимо: {}", told()))
        }
        Some(_) if takes_one => None,
        // Из выделенного берут то, что под курсором. Лишнего быть не должно.
        Some(own) if takes_what_is_shown => {
            let is_named = |whom: &&String| own.contains(whom);
            let done = done.iter().filter(|whom| kind_of(whom) == kind_of(own[0]));
            let extra: Vec<_> = done.copied().filter(|whom| !is_named(whom)).collect();
            (!extra.is_empty()).then(|| format!("стоит на {own:?}, а взяло и {extra:?}"))
        }
        Some(own) => {
            let is_done = |whom: &&String| made.iter().any(|own| own.is_about(whom));
            let missed: Vec<&String> = own.into_iter().filter(|whom| !is_done(whom)).collect();
            let is_excused = takes_able && is_told;
            let is_wrong = !missed.is_empty() && !is_excused;
            is_wrong.then(|| format!("стоит на {missed:?}, а сделано {}", told()))
        }
    }
}

/// Правила сверяют с нарочными ошибками: обход зелёный и тогда, когда ошибок нет, и тогда, когда правило ослепло.
#[cfg(test)]
mod tests {
    use super::*;

    fn made(name: &str, words: &[&str], end: Verdict) -> Made {
        Made {
            name: name.to_owned(),
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            partners: BTreeSet::new(),
            end,
        }
    }

    fn proof(made: Vec<Made>, steps: usize) -> Proof {
        Proof {
            made,
            steps,
            is_told: false,
        }
    }

    const EFFECT: &str = "effect.set";

    #[test]
    fn a_control_that_edits_the_first_of_two_is_caught() {
        let second = Control::imagined(&[EFFECT], &[&["radius"], &["effect:2"], &["clip:1"]]);
        let about = |effect| proof(vec![made(EFFECT, &[effect, "radius"], Verdict::Done)], 1);
        assert_eq!(about("effect:2").astray(&second), None);
        assert!(about("effect:1").astray(&second).is_some(), "чужой эффект");
    }

    #[test]
    fn a_control_answers_for_every_chosen_clip() {
        let both = Control::imagined(&["clip.set_look"], &[&["clip:1", "clip:2"]]);
        let look = |clips: &[&str]| {
            let made = clips
                .iter()
                .map(|own| made("clip.set_look", &[own], Verdict::Done));
            proof(made.collect(), 1)
        };
        assert_eq!(look(&["clip:1", "clip:2"]).astray(&both), None);
        assert!(look(&["clip:1"]).astray(&both).is_some(), "второй забыт");
    }

    #[test]
    fn a_silent_control_is_caught() {
        let silent = Control::imagined(&["clip.split"], &[]);
        let split = proof(vec![made("clip.split", &["clip:1"], Verdict::Done)], 1);
        assert!(split.astray(&silent).is_some(), "не сказано, о ком");
    }

    #[test]
    fn what_is_under_the_playhead_is_taken_only_from_the_chosen() {
        let split = Control::imagined(&["clip.split"], &[&[UNDER_PLAYHEAD], &["clip:1", "clip:2"]]);
        let of = |clip| proof(vec![made("clip.split", &[clip], Verdict::Done)], 1);
        assert_eq!(of("clip:1").astray(&split), None, "второй не под курсором");
        assert!(of("clip:3").astray(&split).is_some(), "не выделяли");
        let nothing = Control::imagined(&["clip.split"], &[&[UNDER_PLAYHEAD]]);
        assert_eq!(of("clip:3").astray(&nothing), None, "не выделено ничего");
    }

    #[test]
    fn one_of_the_chosen_is_enough_when_it_is_said() {
        let tile = Control::imagined(&["effect.add"], &[&[ONE_OF_THEM, "clip:1", "clip:2"]]);
        let on = |clip| proof(vec![made("effect.add", &[clip], Verdict::Done)], 1);
        assert_eq!(on("clip:2").astray(&tile), None);
        assert!(on("clip:3").astray(&tile).is_some(), "мимо выделенных");
    }

    #[test]
    fn who_was_passed_over_is_told_about() {
        let tile = Control::imagined(&["effect.add"], &[&[WHO_CAN, "clip:1", "clip:2"]]);
        let on = |clips: &[&str], is_told| {
            let made = clips
                .iter()
                .map(|own| made("effect.add", &[own], Verdict::Done));
            let proof = Proof {
                is_told,
                ..proof(made.collect(), 1)
            };
            proof.astray(&tile)
        };
        assert_eq!(on(&["clip:1", "clip:2"], false), None);
        assert_eq!(on(&["clip:1"], true), None, "обошло и сказало");
        assert!(on(&["clip:1"], false).is_some(), "обошло молча");
        assert!(on(&["clip:1", "clip:2", "clip:3"], true).is_some());
    }

    #[test]
    fn a_control_that_edits_a_stranger_too_is_caught() {
        let own = Control::imagined(&["clip.set_look"], &[&["clip:1"]]);
        let look = |clip| made("clip.set_look", &[clip], Verdict::Done);
        let both = proof(vec![look("clip:1"), look("clip:2")], 1);
        assert!(both.astray(&own).is_some(), "и чужой клип");
    }

    #[test]
    fn a_setting_is_the_one_on_its_row() {
        let row = Control::imagined(&["settings.set"], &[&["proxies.quality"]]);
        let set = |name| proof(vec![made("settings.set", &[name], Verdict::Done)], 0);
        assert_eq!(set("proxies.quality").astray(&row), None);
        assert!(
            set("proxies.coder").astray(&row).is_some(),
            "соседняя строка"
        );
    }

    #[test]
    fn a_knob_turns_itself() {
        let knob = Control::imagined(&[EFFECT], &[&["radius"], &["effect:2"]]);
        let turned = |name| proof(vec![made(EFFECT, &["effect:2", name], Verdict::Done)], 1);
        assert_eq!(turned("radius").astray(&knob), None);
        assert_eq!(turned("blur.radius").astray(&knob), None, "с разделом");
        assert!(turned("strength").astray(&knob).is_some(), "соседняя ручка");
        assert!(turned("outer_radius").astray(&knob).is_some(), "похожая");
    }

    #[test]
    fn a_deed_done_twice_is_caught() {
        let cut = || made("clip.cut", &["clip:1"], Verdict::Done);
        assert_eq!(proof(vec![cut()], 1).doubled(false), None);
        assert!(proof(vec![cut(), cut()], 1).doubled(false).is_some());
        let set = || made("settings.set", &["interface.scale"], Verdict::Done);
        let moved = proof(vec![set(), set()], 0);
        assert_eq!(moved.doubled(true), None, "ползунок ведут кадр за кадром");
        assert!(proof(vec![cut()], 2).doubled(true).is_some(), "две отмены");
    }

    #[test]
    fn a_refusal_and_an_empty_deed_prove_nothing() {
        let ends = [
            Verdict::Same,
            Verdict::Refused("нет места".to_owned()),
            Verdict::Waits,
        ];
        for end in ends {
            let own = proof(vec![made("clip.cut", &["clip:1"], end.clone())], 0);
            assert_eq!(own.proven().count(), 0, "{end:?}");
        }
        let done = proof(vec![made("clip.cut", &["clip:1"], Verdict::Done)], 1);
        assert_eq!(done.proven().count(), 1);
    }

    #[test]
    fn a_name_that_was_not_promised_is_caught() {
        let done = proof(vec![made("clip.cut", &["clip:1"], Verdict::Done)], 1);
        assert!(done.undeclared(["clip.cut"]).is_empty());
        assert_eq!(done.undeclared(["clip.delete"]).len(), 1);
    }
}
