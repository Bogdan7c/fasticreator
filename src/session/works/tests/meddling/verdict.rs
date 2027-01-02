//! Что обязано остаться от мира, когда работа кончилась, чьей бы она ни была.
use super::{world::World, *};
use document::project_file::{Changed, changed};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

/// Столько ждут, не начнётся ли исполненное ещё раз.
const QUIET: Duration = Duration::from_millis(30);

/// Файлы папок службы и что в них.
pub(super) type Listing = BTreeMap<PathBuf, Vec<u8>>;

/// Мир в тот миг, когда человек кончил свою перемену: таким ему и остаться, разве что примут работу.
pub(super) struct Told {
    /// Документы всех веток.
    pub documents: BTreeMap<VariantId, Project>,
    pub revision: u64,
    pub files: Listing,
    /// Что лежало в папках службы до просьбы.
    pub files_before: Listing,
    /// Что человек изменил в главной ветке, пока работа стояла.
    pub by_hand: Vec<Changed>,
    /// Что было на этих местах до перемены.
    pub former: Vec<Changed>,
}

/// Чем всё кончилось.
pub(super) struct Ended {
    pub change: Change,
    /// Где работа стояла, когда случилась перемена.
    pub moment: Moment,
    pub state: JobState,
    /// От чьего имени просили.
    pub link: Link,
    /// Сколько ещё правок человек сделал, пока ждал конца.
    pub edits: u64,
}

impl Ended {
    fn is_done(&self) -> bool {
        matches!(self.state, JobState::Done { .. })
    }
}

impl World<'_> {
    pub fn judges(&self, told: &Told, ended: &Ended) {
        self.comes_to_rest();
        self.expects(told, ended);
        self.is_kept(told, ended);
        self.leaves_no_trace(told, ended);
        self.keeps_what_was_put(told, ended);
        self.is_undone_at_once(told, ended);
        self.is_made_once(ended);
    }

    /// Окну о снятой просьбе отвечают сразу, а работа узнаёт об этом на своём потоке чуть позже. Мир сверяют, когда кончилась и она: иначе сделанного напоследок никто не увидел бы.
    pub fn comes_to_rest(&self) {
        let deadline = Instant::now() + PATIENCE;
        while !self.still_going().is_empty() {
            let left = self.still_going();
            assert!(Instant::now() < deadline, "не кончается: {left:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Незаконченные работы этой службы, у которых есть заказчик.
    fn still_going(&self) -> Vec<Job> {
        let left = self.bench.host.unfinished_jobs(&[&self.own.capability.id]);
        left.into_iter().filter(|job| job.owner.is_some()).collect()
    }

    /// Исход назван, и это тот исход, который здесь возможен.
    fn expects(&self, told: &Told, ended: &Ended) {
        let Ended { change, state, .. } = ended;
        if let JobState::Failed { refusal } = state {
            let why = refusal.reason.as_deref();
            let why = why.or_else(|| refusal.missing_right.map(|_| "нет права"));
            assert!(why.is_some(), "отказ без причины: {refusal:?}");
            let is_fallen = why == Some(reasons::CRASHED);
            assert!(
                !is_fallen || *change == Change::Fallen,
                "служба упала: {refusal:?}"
            );
            let is_closed = why == Some("session.closing");
            assert!(!is_closed, "программу никто не закрывал");
        }
        let is_done = ended.is_done();
        // Файл уже убрали или переименовали: назад этого не взять, и об этом говорят как есть. Но у последнего слова передумать ещё не поздно.
        let is_in_time = matches!(ended.moment, Moment::LastWord(_));
        // Поставленное на место здесь видно не всегда: полку моделей, например, стенд держит в памяти.
        let is_placed = ended.moment == Moment::HandIn && self.halt.last_words() > 0;
        let is_moved = is_placed || told.files != told.files_before;
        let was_too_late = is_done && !is_in_time && is_moved;
        match change {
            // Отказались или сделали остальное — решает служба, а решённое рукой сверят ниже.
            Change::ByHand => assert_ne!(*state, JobState::Cancelled, "просьбу никто не снимал"),
            Change::Beside | Change::Variant => assert!(is_done, "постороннее помешало: {state:?}"),
            Change::Project => {
                let is_about_it = self.own.is_about_project();
                assert!(
                    !(is_about_it && is_done),
                    "работа о прежнем проекте удалась"
                );
            }
            Change::Right => assert!(!is_done || was_too_late, "без права удалась: {state:?}"),
            Change::Stopped => {
                let is_stopped = *state == JobState::Cancelled;
                assert!(is_stopped || was_too_late, "просьбу сняли, а она {state:?}");
            }
            Change::Fallen => {
                let is_named = matches!(state, JobState::Failed { .. });
                assert!(is_named, "исполнитель упал, а она {state:?}");
            }
            // Чем именно кончится, решает служба: важно, что исход назван и мир цел.
            Change::Undone
            | Change::Swapped
            | Change::Removed
            | Change::Held
            | Change::Restless
            | Change::RestlessGivenUp => {}
        }
        if self.asker == Asker::Window && *change != Change::Project {
            // Монтаж тот же — просьба в силе, и окну говорят, чем она кончилась, а не что вход устарел.
            assert_ne!(*state, JobState::Outdated, "окну такого не говорят");
        }
    }

    /// Решённое человеком цело, лишнего в монтаже нет.
    fn is_kept(&self, told: &Told, ended: &Ended) {
        let is_done = ended.is_done();
        let now = self.documents();
        let other = told.documents.iter();
        for (variant, told) in other.filter(|(own, _)| **own != VariantId::MAIN) {
            let touched = changed(told, &now[variant]).unwrap();
            assert!(touched.is_empty(), "тронули чужую ветку: {touched:?}");
        }
        let edits = self.revision() - told.revision - ended.edits;
        let allowed = u64::from(is_done);
        let state = &ended.state;
        assert!(edits <= allowed, "правок вышло {edits}, а исход {state:?}");
        if ended.change.is_restless() {
            // Правил здесь и сам человек: чужое от своего отличает счёт.
            return;
        }
        let touched = changed(&told.documents[&VariantId::MAIN], &now[&VariantId::MAIN]).unwrap();
        if !is_done {
            assert!(
                touched.is_empty(),
                "работы не приняли, а в монтаже {touched:?}"
            );
        }
        for own in &told.by_hand {
            let mut lost = touched.iter();
            let lost = lost.find(|now| is_same_place(&now.field, &own.field));
            let is_lost = match ended.change {
                // Отменённое не решает, чему здесь быть. Оно не вправе вернуться.
                Change::Undone => told.former.iter().any(|former| Some(former) == lost),
                _ => lost.is_some(),
            };
            assert!(
                !is_lost,
                "решённое рукой переписали: {own:?} стало {lost:?}"
            );
        }
        if is_done && ended.change != Change::Project {
            self.does_the_rest(told, &touched);
        }
    }

    /// «Готово» — значит, сделано всё, чего рука не решала. Уступить ей и молча бросить остальное нельзя.
    fn does_the_rest(&self, told: &Told, touched: &[Changed]) {
        let usual = self.own.facts.usual.as_deref().unwrap_or_default();
        let is_decided = |own: &Changed| {
            let mut by_hand = told.by_hand.iter();
            by_hand.any(|hand| is_same_place(&hand.field, &own.field))
        };
        let left = undone(usual, touched, is_decided);
        assert!(
            left.is_empty(),
            "работа «готова», а этого не сделала: {left:?}"
        );
    }

    /// Пометки о черновиках стирают в стороне, поэтому следов ждут, пока их не станет.
    fn leaves_no_trace(&self, told: &Told, ended: &Ended) {
        let extra = || -> Vec<PathBuf> {
            let now = self.files();
            let all: BTreeSet<&PathBuf> = now.keys().chain(told.files.keys()).collect();
            let is_left = |path: &&PathBuf| match is_draft(path) {
                true => now.contains_key(*path),
                // Готовому место есть. А не приняли работу — всё лежит так, как оставил человек.
                false => !ended.is_done() && now.get(*path) != told.files.get(*path),
            };
            let left = all.into_iter().filter(is_left).cloned();
            left.chain(self.noted_drafts()).collect()
        };
        let deadline = Instant::now() + PATIENCE;
        while !extra().is_empty() {
            assert!(Instant::now() < deadline, "остались следы: {:?}", extra());
            std::thread::sleep(Duration::from_millis(1));
        }
        // Человек файлов не трогал, работу не приняли — значит, не тронула их и она.
        let is_about_files = matches!(ended.change, Change::Swapped | Change::Removed);
        // До первого последнего слова не сделано ещё ничего, и наполовину сделанного здесь не бывает. А упавшему после него сделанного не вернуть.
        let is_untouched = matches!(ended.moment, Moment::Begun | Moment::LastWord(1));
        let may_be_partial = self.midst.may_stop_halfway.is_some() && !is_untouched;
        let fell_too_late = ended.change == Change::Fallen && self.halt.last_words() > 0;
        let may_be_partial = may_be_partial || fell_too_late;
        if !ended.is_done() && !is_about_files && !may_be_partial {
            let moved = told.files_before.iter();
            let mut moved = moved.filter(|(path, content)| told.files.get(*path) != Some(*content));
            let moved = moved.next().map(|(path, _)| path);
            let state = &ended.state;
            assert!(moved.is_none(), "{moved:?} уже не тот, а исход {state:?}");
        }
    }

    /// Файл, который человек положил под этим именем или взял на монтаж, остаётся у него.
    fn keeps_what_was_put(&self, told: &Told, ended: &Ended) {
        let now = self.files();
        for file in &self.read {
            let path = file.display();
            match ended.change {
                // Переименовать его служба вправе, если о нём и просили. Убрать — нет.
                Change::Swapped => {
                    let put = &told.files[file];
                    // Заголовок записи при этом чинят, а звук в ней тот же.
                    let sound = &put[put.len() / 2..];
                    let mut left = now.iter().filter(|(own, _)| !is_thrown(own));
                    let is_left = left.any(|(_, own)| own.ends_with(sound));
                    assert!(is_left, "убрали чужой файл: {path}");
                }
                Change::Held if told.files.contains_key(file) => {
                    assert!(now.contains_key(file), "увели файл из-под проекта: {path}");
                }
                _ => {}
            }
        }
    }

    /// Итог лёг одной записью: одна отмена возвращает ровно то, что было до него.
    fn is_undone_at_once(&self, told: &Told, ended: &Ended) {
        let is_step = self.own.capability.history == HistoryEffect::OneStep;
        let is_edited = self.revision() > told.revision;
        let is_elsewhere = matches!(ended.change, Change::Project | Change::Variant);
        let is_here = !is_elsewhere && !ended.change.is_restless();
        if !(is_step && is_edited && ended.is_done() && is_here) {
            return;
        }
        self.bench.undoes_of(ended.link);
        let now = self.document_of(VariantId::MAIN);
        let left = changed(&told.documents[&VariantId::MAIN], &now).unwrap();
        assert!(left.is_empty(), "одна отмена вернула не всё: {left:?}");
    }

    /// Ни одну работу не взяли дважды, и повторяли её, только когда есть что повторять.
    fn is_made_once(&self, ended: &Ended) {
        std::thread::sleep(QUIET);
        let made = self.halt.made();
        let distinct: BTreeSet<u64> = made.iter().map(|job| job.0).collect();
        let is_once = distinct.len() == made.len();
        assert!(is_once, "работу исполнили дважды: {made:?}");
        let is_about_it = matches!(ended.change, Change::ByHand | Change::Undone);
        let is_about_it = is_about_it || ended.change.is_restless();
        let may_repeat = self.asker == Asker::Window && is_about_it;
        let (count, state) = (made.len(), &ended.state);
        assert!(
            may_repeat || count == 1,
            "одна просьба, а работ {count}: {state:?}"
        );
        let left = self.still_going();
        assert!(left.is_empty(), "после конца началось снова: {left:?}");
    }
}

/// Недописанный файл: такое имя ему даёт книга черновиков или тот, кто пишет сам.
fn is_draft(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with(".fasticreator-draft-") || name.ends_with(".part")
}

/// Файл в корзине проверок.
fn is_thrown(path: &Path) -> bool {
    path.extension().is_some_and(|own| own == "thrown")
}
