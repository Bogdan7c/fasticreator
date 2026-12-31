//! Что уже расслышано, чего хотят дальше и почему не вышло. Память одна у службы, окна и чтений.
//!
//! Сам по себе редактор ничего не слушает. Пока об этом не попросили, берут только то, что уже лежит на диске, и то когда текст кому-то нужен. После просьбы текст догоняет
//! монтаж сам: до остановки, до другой модели или до другого проекта.
use crate::{
    engine::speech::{SpeechListening, SpeechMaterial, speech_print},
    model::ids::MediaId,
    session::works::Afresh,
    spoken::gaps::GapRules,
};
use kernel::{Frozen, ProjectTurn, Warrant};
use media_engine::transcript::{Listener, Reach, SpeechProgress, Transcripts};
use protocol::{ClientId, Refusal, VariantId};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Всё, от чего зависит, что слушать.
#[derive(Clone)]
pub(super) struct View {
    /// Каждая ветка, показанная первой.
    pub documents: Vec<Frozen>,
    /// По нему видно, что для речи в ветках ничего не сменилось: клип двигают и красят часто, а текста это не касается.
    prints: Vec<(VariantId, u64)>,
    /// Сколько уже слышно о громкости: по ней отличают речь от музыки.
    heard: u64,
    pub listener: Listener,
    /// Сколько раз файлы пропадали или возвращались.
    files: u64,
}

impl View {
    pub fn new(documents: Vec<Frozen>, heard: u64, listener: Listener) -> Self {
        let print = |frozen: &Frozen| (frozen.variant, speech_print(&frozen.document));
        Self {
            prints: documents.iter().map(print).collect(),
            documents,
            heard,
            listener,
            files: 0,
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        self.prints == other.prints
            && self.heard == other.heard
            && self.listener == other.listener
            && self.files == other.files
    }
}

/// Что велено сейчас: по этому и слушают.
#[derive(Clone)]
pub(super) struct Asked {
    pub view: Arc<View>,
    pub reach: Reach,
}

impl Asked {
    fn project(&self) -> Option<ProjectTurn> {
        self.view.documents.first().map(|frozen| frozen.project)
    }

    fn is_same(&self, other: &Self) -> bool {
        self.reach == other.reach
            && (Arc::ptr_eq(&self.view, &other.view) || self.view.is_same(&other.view))
    }
}

#[derive(Default)]
struct Known {
    project: Option<ProjectTurn>,
    /// Кто велел слушать то, чего на диске нет. Ни одного действующего — новое не слушают.
    listeners: Vec<Asker>,
    /// Нужен ли кому-то готовый текст. Однажды понадобился — догоняет монтаж, пока открыт проект.
    is_read: bool,
    /// Какой моделью. Выбрали другую — о ней ещё не просили.
    model: Option<String>,
    /// Номер захода: по нему работу узнают и помнят. Растёт вместе с решением, что всё известно.
    run: u64,
    /// Чего хотят сейчас. `None` — ничего.
    asked: Option<Asked>,
    /// Для чего всё уже известно.
    settled: Option<Asked>,
    refusal: Option<Refusal>,
    /// Сколько просьб слушать сейчас исполняют. Пока такая идёт, сама служба за то же самое не берётся.
    in_hands: usize,
    files: u64,
    material: Option<SpeechMaterial>,
    lost: Arc<HashSet<MediaId>>,
    rules: Option<GapRules>,
}

/// Копия — та же самая память.
#[derive(Clone)]
pub struct Speech(Arc<Own>);

struct Own {
    ear: Arc<dyn SpeechListening>,
    shelf: PathBuf,
    known: Mutex<Known>,
    services: Afresh,
}

/// Кто велел слушать.
#[derive(Clone)]
pub(super) enum Asker {
    /// Хозяин окна: его права не отбирают.
    Owner,
    /// Программа: слушают, пока держится разрешение, на котором она просила.
    Program(Warrant),
}

impl Asker {
    fn stands(&self) -> bool {
        match self {
            Self::Owner => true,
            Self::Program(warrant) => !warrant.is_void(),
        }
    }

    fn is_of(&self, client: ClientId) -> bool {
        matches!(self, Self::Program(warrant) if warrant.client() == client)
    }

    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Owner, Self::Owner) => true,
            (Self::Program(own), Self::Program(other)) => own.is_same(other),
            _ => false,
        }
    }

    /// На чьём праве заводить продолжение. Есть хозяин — это его дело, и чужие права тут ни при чём.
    fn among(askers: &[Self]) -> Option<Warrant> {
        if askers.iter().any(|own| matches!(own, Self::Owner)) {
            return None;
        }
        askers.iter().find_map(|own| match own {
            Self::Program(warrant) => Some(warrant.clone()),
            Self::Owner => None,
        })
    }
}

/// Заход службы: по нему работу узнают и помнят.
pub(super) struct Run {
    pub number: u64,
    /// На чьём праве слушают. `None` — это дело самого редактора и хозяина окна.
    pub on_behalf: Option<Warrant>,
}

/// Чьё слушание прекращают.
pub(super) enum Whose {
    /// Велел хозяин окна: не слушают никому.
    Everyone,
    /// Программа останавливает своё.
    Client(ClientId),
}

/// Чем кончился заход.
pub(super) enum Settled {
    /// Пока слушали, захотели другого.
    ThereIsNews,
    Done,
    Failed(Refusal),
}

impl Speech {
    pub fn new(ear: Arc<dyn SpeechListening>, shelf: PathBuf, services: Afresh) -> Self {
        Self(Arc::new(Own {
            ear,
            shelf,
            known: Mutex::default(),
            services,
        }))
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn ear(&self) -> &dyn SpeechListening {
        &*self.0.ear
    }

    /// Всё, что уже расслышано в файлах.
    pub fn transcripts(&self) -> Transcripts {
        self.0.ear.transcripts()
    }

    /// Как идёт дело. `None` — ничего и не просили.
    pub fn progress(&self) -> Option<SpeechProgress> {
        self.0.ear.progress()
    }

    /// Велено ли слушать новое: текст догоняет монтаж сам.
    pub fn listens(&self) -> bool {
        self.known().listeners.iter().any(Asker::stands)
    }

    /// Почему не вышло. Пока не попросят снова, за дело больше не берутся: иначе каждая правка заставляла бы видеокарту браться за то, что ей не по силам.
    pub fn refusal(&self) -> Option<Refusal> {
        self.known().refusal.clone()
    }

    /// Идёт ли дело: есть чего хотеть, и ещё не всё известно.
    pub fn is_working(&self) -> bool {
        let known = self.known();
        known.in_hands > 0
            || known.asked.is_some() && known.refusal.is_none() && !known.is_settled()
    }

    /// Папка с готовыми текстами.
    pub(super) fn shelf(&self) -> PathBuf {
        self.0.shelf.clone()
    }

    /// Есть ли в показанной ветке, что слушать. `None` — ещё не смотрели.
    pub fn material(&self) -> Option<SpeechMaterial> {
        self.known().material
    }

    /// Правила пауз из настроек.
    pub(super) fn rules(&self) -> Option<GapRules> {
        self.known().rules
    }

    /// Файлы, которых не было на месте, когда слушали.
    pub(super) fn lost(&self) -> Arc<HashSet<MediaId>> {
        Arc::clone(&self.known().lost)
    }

    /// Готовый текст кому-то понадобился: на диск за ним сходит служба.
    pub fn is_needed(&self) {
        if !std::mem::replace(&mut self.known().is_read, true) {
            self.0.services.ask_again();
        }
    }

    /// Файлы монтажа пропали или вернулись: слушать, может быть, надо уже другое.
    pub fn files_have_changed(&self) {
        self.known().files += 1;
        self.0.services.ask_again();
    }

    /// Начинает разговор о проекте и решает, есть ли что делать.
    pub(super) fn follow(
        &self,
        project: ProjectTurn,
        view: View,
        (can_listen, rules): (bool, GapRules),
    ) -> Option<Run> {
        let mut known = self.known();
        self.turn_to(&mut known, project);
        known.rules = Some(rules);
        known.choose(&view.listener.model);
        // Файлов модели не стало: пусть об этом скажет тот, кто попросит снова.
        if !can_listen {
            known.listeners.clear();
        }
        // Кто лишился права, тот больше не слушатель, и вернувшееся право его не возвращает. Остальным это новый заход: прежний мог
        // стоять на его праве и быть остановлен вместе с ним.
        let asked_before = known.listeners.len();
        known.listeners.retain(Asker::stands);
        if known.listeners.len() != asked_before {
            known.run += 1;
        }
        let on_behalf = Asker::among(&known.listeners);
        let reach = match (!known.listeners.is_empty(), known.is_read) {
            (true, _) => Reach::Everything,
            (false, true) => Reach::Stored,
            (false, false) => {
                known.asked = None;
                return None;
            }
        };
        known.wants(view, reach);
        if known.refusal.is_some() || known.in_hands > 0 || known.is_settled() {
            return None;
        }
        Some(Run {
            number: known.run,
            on_behalf,
        })
    }

    fn turn_to(&self, known: &mut Known, project: ProjectTurn) {
        if known.project == Some(project) {
            return;
        }
        self.0.ear.stop();
        *known = Known {
            project: Some(project),
            run: known.run + 1,
            in_hands: known.in_hands,
            ..Known::default()
        };
    }

    /// Просят слушать всё. Просьба жива, пока жив ответ, а слушают и дальше, пока держится разрешение `asker`.
    pub(super) fn begin(&self, project: ProjectTurn, view: View, asker: Asker) -> InHands<'_> {
        let mut known = self.known();
        self.turn_to(&mut known, project);
        known.choose(&view.listener.model);
        known.listeners.retain(Asker::stands);
        known.listeners.push(asker.clone());
        known.refusal = None;
        // Просьба — это всегда и новая попытка, даже если просят о том же.
        known.settled = None;
        known.wants(view, Reach::Everything);
        known.in_hands += 1;
        drop(known);
        // Пока просьба ждала очереди, монтаж мог уйти вперёд: службу спросят, что в нём сейчас.
        self.0.services.ask_again();
        InHands {
            speech: self,
            project,
            asker,
        }
    }

    /// Слушать новое больше не надо тому, кого называет `whose`. Остались другие — слушают дальше для них. Расслышанное и скачанное
    /// остаётся.
    pub(super) fn stop(&self, project: ProjectTurn, whose: Whose) {
        let mut known = self.known();
        if known.project != Some(project) {
            return;
        }
        match whose {
            Whose::Everyone => known.listeners.clear(),
            Whose::Client(client) => known.listeners.retain(|own| !own.is_of(client)),
        }
        self.quiet_if_unasked(known);
    }

    /// Больше слушать некому: дальше берут только то, что лежит на диске.
    fn quiet_if_unasked(&self, mut known: MutexGuard<'_, Known>) {
        if !known.listeners.is_empty() {
            return;
        }
        known.refusal = None;
        let is_read = known.is_read;
        known.asked = known.asked.take().filter(|_| is_read);
        if let Some(asked) = &mut known.asked {
            asked.reach = Reach::Stored;
        }
        drop(known);
        self.0.services.ask_again();
    }

    /// Заход кончился ничем. `why` — почему, а без причины его остановили: человек — и дальше слушать никто не просит, отзыв права — и
    /// тогда слушают дальше только для остальных. Заход, который отозвали ради следующего, ни о чём не говорит.
    pub(super) fn gives_up(&self, project: ProjectTurn, run: &Run, why: Option<&Refusal>) {
        let mut known = self.known();
        if known.project != Some(project) || known.run != run.number {
            return;
        }
        known.run += 1;
        known.refusal = why.cloned();
        if why.is_none() {
            let is_revoked = run.on_behalf.as_ref().is_some_and(Warrant::is_void);
            if is_revoked {
                known.listeners.retain(Asker::stands);
            } else {
                known.listeners.clear();
            }
        }
    }

    /// Чего хотят, если с прошлого раза захотели другого.
    pub(super) fn news(&self, seen: Option<&Asked>) -> Option<Asked> {
        let known = self.known();
        let asked = known.asked.as_ref()?;
        let is_new = seen.is_none_or(|seen| !seen.is_same(asked));
        is_new.then(|| asked.clone())
    }

    pub(super) fn learns(&self, material: SpeechMaterial, lost: HashSet<MediaId>) {
        let mut known = self.known();
        known.material = Some(material);
        known.lost = Arc::new(lost);
    }

    /// Больше узнать нечего. Решают это под тем же замком, под которым просят о другом: иначе просьба, пришедшая в этот миг, пропала бы.
    pub(super) fn settle(&self, seen: &Asked, why: Option<Refusal>) -> Settled {
        let mut known = self.known();
        if known.project != seen.project() {
            // Открыли другой проект: о нём этот ответ ничего не говорит, а ядро его всё равно не примет.
            return Settled::Done;
        }
        let is_news = known.asked.as_ref();
        if is_news.is_some_and(|asked| !seen.is_same(asked)) {
            return Settled::ThereIsNews;
        }
        known.settled = Some(seen.clone());
        known.run += 1;
        known.refusal.clone_from(&why);
        why.map_or(Settled::Done, Settled::Failed)
    }
}

impl Known {
    fn choose(&mut self, model: &str) {
        let is_other = self.model.as_deref().is_some_and(|known| known != model);
        if is_other {
            self.listeners.clear();
            self.refusal = None;
        }
        if is_other || self.model.is_none() {
            self.model = Some(model.to_owned());
        }
    }

    fn wants(&mut self, view: View, reach: Reach) {
        let view = Arc::new(View {
            files: self.files,
            ..view
        });
        let asked = Asked { view, reach };
        let is_same = self.asked.as_ref().is_some_and(|own| own.is_same(&asked));
        if !is_same {
            self.asked = Some(asked);
        }
    }

    fn is_settled(&self) -> bool {
        let both = self.settled.as_ref().zip(self.asked.as_ref());
        both.is_some_and(|(settled, asked)| settled.is_same(asked))
    }
}

/// Просьба слушать, которую исполняют прямо сейчас.
pub(super) struct InHands<'a> {
    speech: &'a Speech,
    project: ProjectTurn,
    /// Чья она: по ней и слушают дальше.
    asker: Asker,
}

impl InHands<'_> {
    /// Велели ли перестать, пока её исполняют.
    pub fn is_called_off(&self) -> bool {
        let known = self.speech.known();
        !known.listeners.iter().any(|own| own.is_same(&self.asker))
    }

    /// Просьбу отменили. Что просили до неё и после, остаётся.
    pub fn gives_way(self) {
        let mut known = self.speech.known();
        if known.project != Some(self.project) {
            return;
        }
        known.listeners.retain(|own| !own.is_same(&self.asker));
        self.speech.quiet_if_unasked(known);
    }

    /// Не вышло. В другом проекте о здешней неудаче не говорят.
    pub fn has_failed(self, why: &Refusal) {
        let mut known = self.speech.known();
        if known.project == Some(self.project) {
            known.refusal = Some(why.clone());
        }
    }
}

impl Drop for InHands<'_> {
    fn drop(&mut self) {
        let mut known = self.speech.known();
        known.in_hands = known.in_hands.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::speech::fake::FakeSpeech,
        model::project::Project,
        session::{ClientSettings, works::Afresh},
    };
    use kernel::{Host, Opened};
    use protocol::RefusalCode;

    fn view(host: &Host) -> View {
        let shown = host.frozen(host.project_turn(), VariantId::MAIN).unwrap();
        let listener = Listener {
            model: "tiny".into(),
            files: PathBuf::new(),
            words: None,
            shelf: PathBuf::new(),
        };
        View::new(vec![shown], 0, listener)
    }

    /// Работа прежнего проекта кончилась уже при новом. Ни её неудача, ни её «всё известно» к новому не относятся.
    #[test]
    fn a_late_answer_does_not_touch_another_project() {
        let film = Project::new(Default::default());
        let settings = ClientSettings::default();
        let host = crate::session::open(film.clone(), &settings, Default::default()).unwrap();
        let ear = Arc::new(FakeSpeech::default());
        let speech = Speech::new(ear, PathBuf::new(), Afresh::default());
        let in_hands = speech.begin(host.project_turn(), view(&host), Asker::Owner);
        let former = speech.news(None).unwrap();

        host.open(Opened::new(film)).unwrap();
        let rules = crate::session::works::fake::settings().now().media.gaps;
        speech.is_needed();
        let run = speech.follow(host.project_turn(), view(&host), (true, rules));
        assert!(
            run.is_none(),
            "готового в новом проекте ещё никто не просил"
        );
        speech.is_needed();
        let refusal = Refusal::new(RefusalCode::Failed);
        assert!(matches!(
            speech.settle(&former, Some(refusal.clone())),
            Settled::Done
        ));
        in_hands.has_failed(&refusal);
        assert!(speech.refusal().is_none());
        assert!(!speech.listens());
        let run = speech.follow(host.project_turn(), view(&host), (true, rules));
        assert!(run.is_some(), "за готовым нового проекта идут");
    }
}
