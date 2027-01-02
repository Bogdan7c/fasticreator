//! Что уже расслышано, чего хотят дальше и почему не вышло. Память одна у службы, окна и чтений.
//!
//! Сам по себе редактор ничего не слушает. Пока об этом не попросили, берут только то, что уже лежит на диске, и то когда текст кому-то нужен. После просьбы текст догоняет
//! монтаж сам: до остановки, до другой модели или до другого проекта.
use crate::session::works::asker::{Asker, Whose};
use crate::session::works::of_project::{OfProject, Turned};
use crate::{
    engine::speech::{SpeechListening, SpeechMaterial, speech_print},
    model::ids::MediaId,
    session::works::{Afresh, craft::RequestNumber},
    spoken::gaps::GapRules,
};
use kernel::{Frozen, ProjectTurn, Warrant};
use media_engine::{
    SeenFile,
    transcript::{
        HeardSpeech, Listener, ListeningTurn, Reach, SpeechNeed, SpeechProgress, Transcripts,
    },
};
use protocol::{ClientId, Refusal, RefusalCode, VariantId};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Чьё это слово: какого проекта и какой по счёту просьбы. Номер растёт на всю программу и выдан, когда просьбу приняли, поэтому видно, что сказали раньше: слушать или перестать. По нему и решают,
/// вправе ли работа ещё что-нибудь здесь менять, — а она бывает и из прежнего проекта, и из тех, что давно велели бросить.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Talk {
    project: ProjectTurn,
    number: RequestNumber,
}

impl Talk {
    /// Слово того, кто просит.
    pub(super) const fn of(project: ProjectTurn, number: RequestNumber) -> Self {
        Self { project, number }
    }

    /// Слово самой службы: берётся она за дело сейчас.
    fn begin(project: ProjectTurn) -> Self {
        Self::of(project, RequestNumber::next())
    }
}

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
    fn is_same(&self, other: &Self) -> bool {
        self.reach == other.reach
            && (Arc::ptr_eq(&self.view, &other.view) || self.view.is_same(&other.view))
    }
}

#[derive(Default)]
struct Known {
    project: OfProject,
    /// Кто велел слушать то, чего на диске нет. Ни одного действующего — новое не слушают.
    listeners: Vec<Listening>,
    /// Нужен ли кому-то готовый текст. Однажды понадобился — догоняет монтаж, пока открыт проект.
    is_read: bool,
    /// Какой моделью. Выбрали другую — о ней ещё не просили.
    model: Option<String>,
    /// Слово, с которым служба берётся за дело сама: по нему работу узнают и помнят. Новое — вместе с решением, что всё известно, и когда велели перестать.
    ahead: Option<Talk>,
    /// Все слова не позже этого велели забыть.
    stopped: RequestNumber,
    /// То же для слов одной программы: своё слушание она прекращает, чужого не касаясь.
    stopped_by: HashMap<ClientId, RequestNumber>,
    /// Слова, чей хозяин больше не слушатель: отменил просьбу, остановил своё или лишился права.
    withdrawn: HashSet<RequestNumber>,
    /// Чего хотят сейчас. `None` — ничего.
    asked: Option<Asked>,
    /// Для чего всё уже известно.
    settled: Option<Asked>,
    refusal: Option<Refusal>,
    /// Просьбы слушать, которые сейчас исполняют в этом проекте. Пока такая идёт, сама служба за то же самое не берётся.
    in_hands: HashSet<RequestNumber>,
    files: u64,
    material: Option<SpeechMaterial>,
    /// Каких файлов не было на месте. У каждой ветки свои: в одной файл потеряли, а в другой уже нашли.
    lost: HashMap<VariantId, Arc<HashSet<MediaId>>>,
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

/// Одна исполненная или исполняемая просьба слушать.
struct Listening {
    /// Номер её слова.
    number: RequestNumber,
    asker: Asker,
}

/// Заход службы.
pub(super) struct Run {
    /// Слово, с которым берутся за дело: по нему работу узнают и помнят.
    pub talk: Talk,
    /// На чьём праве слушают. `None` — это дело самого редактора и хозяина окна.
    pub on_behalf: Option<Warrant>,
}

/// Чем кончился заход.
pub(super) enum Settled {
    /// Пока слушали, захотели другого.
    ThereIsNews,
    /// Слово уже не в силе.
    CalledOff,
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

    /// Как идёт дело. `None` — ничего и не просили.
    pub fn progress(&self) -> Option<SpeechProgress> {
        self.0.ear.progress()
    }

    /// Велено ли слушать новое: текст догоняет монтаж сам.
    pub fn listens(&self) -> bool {
        let known = self.known();
        known.listeners.iter().any(|own| own.asker.stands())
    }

    /// Почему не вышло. Пока не попросят снова, за дело больше не берутся: иначе каждая правка заставляла бы видеокарту браться за то, что ей не по силам.
    pub fn refusal(&self) -> Option<Refusal> {
        self.known().refusal.clone()
    }

    /// Идёт ли дело: есть чего хотеть, и ещё не всё известно.
    pub fn is_working(&self) -> bool {
        let known = self.known();
        !known.in_hands.is_empty()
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

    /// Что расслышано и всё ли это для такой версии ветки. Готовое для прежней версии о новой не говорит: то, чего в ней ещё не слушали, выглядело бы тишиной. `print` — примета
    /// монтажа ([`speech_print`]), `heard` — сколько известно о громкости.
    pub fn look(
        &self,
        project: ProjectTurn,
        (variant, print): (VariantId, u64),
        heard: u64,
    ) -> SpeechLook {
        // Под одним замком: кто за делом, для чего уже всё известно и сам текст.
        let known = self.known();
        let HeardSpeech {
            transcripts,
            progress,
        } = self.0.ear.heard();
        let settled = known.settled.as_ref().map(|settled| &settled.view);
        // Файл пропал, вернулся или сменился — прежнее «всё» к нему не относится с этого самого мига, а не с того, когда за дело возьмётся служба.
        let is_known = |view: &Arc<View>| {
            view.heard == heard
                && view.files == known.files
                && view.prints.contains(&(variant, print))
        };
        let is_whole = known.project.is(project)
            && settled.is_some_and(is_known)
            && progress == Some(SpeechProgress::Ready);
        SpeechLook {
            transcripts,
            lost: known.lost.get(&variant).cloned().unwrap_or_default(),
            is_whole,
        }
    }

    /// Правила пауз из настроек.
    pub(super) fn rules(&self) -> Option<GapRules> {
        self.known().rules
    }

    /// Не было ли каких-то файлов на месте, когда слушали.
    #[cfg(test)]
    pub(in crate::session) fn has_lost_files(&self) -> bool {
        self.known().lost.values().any(|lost| !lost.is_empty())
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

    /// Начинает разговор о проекте и решает, есть ли что делать. Ответ — слово, с которым за дело берутся, и на чьём оно праве.
    pub(super) fn follow(
        &self,
        project: ProjectTurn,
        view: View,
        (can_listen, rules): (bool, GapRules),
    ) -> Option<Run> {
        let mut known = self.known();
        self.turn_to(&mut known, project);
        if !known.project.is(project) {
            // Взгляд на прежний проект опоздал: новый уже открыт.
            return None;
        }
        known.rules = Some(rules);
        known.choose(&view.listener.model);
        // Файлов модели не стало: пусть об этом скажет тот, кто попросит снова.
        if !can_listen {
            known.listeners.clear();
        }
        // Кто лишился права, тот больше не слушатель, и вернувшееся право его не возвращает. Остальным это новый заход: прежний мог
        // стоять на его праве и быть остановлен вместе с ним.
        known.withdraw(|own| !own.asker.stands());
        let reach = match (!known.listeners.is_empty(), known.is_read) {
            (true, _) => Reach::Everything,
            (false, true) => Reach::Stored,
            (false, false) => {
                known.asked = None;
                return None;
            }
        };
        known.wants(view, reach);
        if known.refusal.is_some() || !known.in_hands.is_empty() || known.is_settled() {
            return None;
        }
        let talk = *known.ahead.get_or_insert_with(|| Talk::begin(project));
        Some(Run {
            talk,
            on_behalf: known.on_behalf(),
        })
    }

    /// Открыт этот проект: что слушали и что не вышло в прежнем, о нём ничего не говорит.
    pub(in crate::session::services::media) fn opens(&self, project: ProjectTurn) {
        self.turn_to(&mut self.known(), project);
    }

    /// Который проект открыт позже, решил хозяин, когда его открывал: разговор идёт за этим счётом и только вперёд. Опоздавший со своим прежним проектом не меняет ничего.
    fn turn_to(&self, known: &mut Known, project: ProjectTurn) {
        let mut turned_to = known.project;
        if matches!(turned_to.turn_to(project), Turned::Same | Turned::Late) {
            return;
        }
        self.0.ear.stop();
        *known = Known {
            project: turned_to,
            stopped: known.stopped,
            stopped_by: std::mem::take(&mut known.stopped_by),
            ..Known::default()
        };
    }

    /// Просят слушать всё. Просьба жива, пока жив ответ, а слушают и дальше, пока держится разрешение `asker`. `None` — пока она
    /// ждала очереди, велели перестать или открыли другой проект.
    pub(super) fn begin(&self, talk: Talk, view: View, asker: Asker) -> Option<InHands<'_>> {
        let mut known = self.known();
        self.turn_to(&mut known, talk.project);
        let of_its_own = asker
            .client()
            .and_then(|client| known.stopped_by.get(&client));
        if !known.obeys(talk) || of_its_own.is_some_and(|last| talk.number <= *last) {
            return None;
        }
        known.choose(&view.listener.model);
        known.withdraw(|own| !own.asker.stands());
        known.listeners.push(Listening {
            number: talk.number,
            asker,
        });
        known.refusal = None;
        // Просьба — это всегда и новая попытка, даже если просят о том же.
        known.settled = None;
        known.wants(view, Reach::Everything);
        known.in_hands.insert(talk.number);
        drop(known);
        // Пока просьба ждала очереди, монтаж мог уйти вперёд: службу спросят, что в нём сейчас.
        self.0.services.ask_again();
        Some(InHands { speech: self, talk })
    }

    /// Слушать новое больше не надо тому, кого называет `whose`, кто бы из них ни просил об этом раньше. Остались другие — слушают
    /// дальше для них. Расслышанное и скачанное остаётся.
    pub(super) fn stop(&self, talk: Talk, whose: Whose) {
        let mut known = self.known();
        // Слово остаётся в силе и для просьб, до которых очередь ещё не дошла.
        match whose {
            Whose::Everyone => known.stopped = known.stopped.max(talk.number),
            Whose::Client(client) => {
                let last = known.stopped_by.entry(client).or_insert(talk.number);
                *last = (*last).max(talk.number);
            }
        }
        if !known.project.is(talk.project) {
            return;
        }
        match whose {
            Whose::Everyone => known.listeners.clear(),
            Whose::Client(client) => {
                known.withdraw(|own| {
                    own.asker.client() == Some(client) && own.number <= talk.number
                });
            }
        }
        self.quiet_if_unasked(known);
    }

    /// Больше слушать некому: дальше берут только то, что лежит на диске.
    fn quiet_if_unasked(&self, mut known: MutexGuard<'_, Known>) {
        if !known.listeners.is_empty() {
            drop(known);
            self.0.services.ask_again();
            return;
        }
        known.refusal = None;
        known.ahead = None;
        let is_read = known.is_read;
        known.asked = known.asked.take().filter(|_| is_read);
        if let Some(asked) = &mut known.asked {
            asked.reach = Reach::Stored;
        }
        drop(known);
        self.0.services.ask_again();
    }

    /// Заход кончился ничем. `why` — почему, а без причины его остановили: человек — и дальше слушать никто не просит, отзыв права
    /// `on_behalf` — и тогда слушают дальше только для остальных. Заход, который отозвали ради следующего, ни о чём не говорит.
    pub(super) fn gives_up(&self, talk: Talk, on_behalf: Option<&Warrant>, why: Option<&Refusal>) {
        let mut known = self.known();
        if known.ahead != Some(talk) {
            return;
        }
        known.ahead = None;
        known.refusal = why.cloned();
        if why.is_none() {
            if on_behalf.is_some_and(Warrant::is_void) {
                known.withdraw(|own| !own.asker.stands());
            } else {
                known.listeners.clear();
            }
        }
    }

    /// За такой заход служба больше не возьмётся. Что сказала о нём сама работа, остаётся: после её слов захода здесь уже нет.
    pub(super) fn is_given_up(&self, is_own: impl Fn(Talk) -> bool, why: &Refusal) {
        let ahead = {
            let mut known = self.known();
            // Чьё право отозвали, за того и не слушают, а заход остальных — уже другой.
            known.withdraw(|own| !own.asker.stands());
            known.ahead.filter(|talk| is_own(*talk))
        };
        let why = (why.code != RefusalCode::Cancelled).then_some(why);
        if let Some(talk) = ahead {
            self.gives_up(talk, None, why);
        }
    }

    /// Вправе ли это слово ещё что-нибудь решать: проект тот же, и перестать с тех пор не велели.
    pub(super) fn is_in_force(&self, talk: Talk) -> bool {
        self.known().obeys(talk)
    }

    /// Чего хотят, если с прошлого раза захотели другого.
    pub(super) fn news(&self, talk: Talk, seen: Option<&Asked>) -> Option<Asked> {
        let known = self.known();
        let asked = known.asked.as_ref().filter(|_| known.obeys(talk))?;
        let is_new = seen.is_none_or(|seen| !seen.is_same(asked));
        is_new.then(|| asked.clone())
    }

    /// Отдаёт дело тому, кто пришёл с этим словом. Прежний, если он ещё где-то висит, его теряет. `None` — слово уже не в силе.
    pub(super) fn takes_over(&self, talk: Talk) -> Option<ListeningTurn> {
        let known = self.known();
        known.obeys(talk).then(|| self.0.ear.begin())
    }

    /// Говорит слуху, что ему слушать, и запоминает, что при этом увидели. `false` — слово уже не в силе или дело у другого, и ничего не изменилось: ни здесь, ни у слуха. Дальше
    /// тому, кто просил, делать нечего.
    #[must_use = "отказ — конец того, кто просил"]
    pub(super) fn orders(
        &self,
        (talk, turn): (Talk, ListeningTurn),
        asked: &Asked,
        order: SpeechOrder,
    ) -> bool {
        let mut known = self.known();
        // Под тем же замком, под которым меняют проект: иначе между вопросом и заказом его успели бы сменить.
        let listener = asked.view.listener.clone();
        let is_taken = known.obeys(talk)
            && self
                .0
                .ear
                .want(turn, listener, (order.needs, order.files), asked.reach);
        if is_taken {
            known.material = Some(order.material);
            known.lost = order.lost;
        }
        is_taken
    }

    /// Больше узнать нечего. Решают это под тем же замком, под которым просят о другом: иначе просьба, пришедшая в этот миг, пропала бы.
    pub(super) fn settle(&self, talk: Talk, seen: &Asked, why: Option<Refusal>) -> Settled {
        let mut known = self.known();
        if !known.obeys(talk) {
            // Открыли другой проект или велели перестать: о нынешнем этот ответ ничего не говорит.
            return Settled::CalledOff;
        }
        let is_news = known.asked.as_ref();
        if is_news.is_some_and(|asked| !seen.is_same(asked)) {
            return Settled::ThereIsNews;
        }
        known.settled = Some(seen.clone());
        known.ahead = None;
        known.refusal.clone_from(&why);
        why.map_or(Settled::Done, Settled::Failed)
    }
}

/// Речь глазами того, кто читает: всё здесь — одного и того же мига.
pub struct SpeechLook {
    pub transcripts: Transcripts,
    /// Файлы этой ветки, которых не было на месте, когда слушали.
    pub(super) lost: Arc<HashSet<MediaId>>,
    /// Расслышано ли всё, что звучит в той версии ветки, о которой спросили.
    pub is_whole: bool,
}

/// Что слушать и что увидели, пока это выясняли.
pub(super) struct SpeechOrder {
    pub needs: Vec<SpeechNeed>,
    /// Какими файлы лежали на месте.
    pub files: Vec<SeenFile>,
    /// Есть ли что слушать в показанной ветке.
    pub material: SpeechMaterial,
    /// Каких файлов какой ветки на месте не было.
    pub lost: HashMap<VariantId, Arc<HashSet<MediaId>>>,
}

impl Known {
    fn obeys(&self, talk: Talk) -> bool {
        self.project.is(talk.project)
            && talk.number > self.stopped
            && !self.withdrawn.contains(&talk.number)
    }

    /// Убирает слушателей, которых называет `gone`: их слова больше не в силе. Убрали кого-то — и заход службы берётся заново, на
    /// праве оставшихся.
    fn withdraw(&mut self, gone: impl Fn(&Listening) -> bool) {
        let before = self.listeners.len();
        let withdrawn = &mut self.withdrawn;
        self.listeners.retain(|own| {
            let is_gone = gone(own);
            if is_gone {
                withdrawn.insert(own.number);
            }
            !is_gone
        });
        if self.listeners.len() != before
            && let Some(ahead) = self.ahead.take()
        {
            self.withdrawn.insert(ahead.number);
        }
    }

    /// На чьём праве заводить продолжение.
    fn on_behalf(&self) -> Option<Warrant> {
        Asker::on_behalf(self.listeners.iter().map(|own| &own.asker))
    }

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
    talk: Talk,
}

impl InHands<'_> {
    /// Просьбу отменили. Что просили до неё и после, остаётся.
    pub fn gives_way(self) {
        let mut known = self.speech.known();
        if !known.project.is(self.talk.project) {
            return;
        }
        known.withdraw(|own| own.number == self.talk.number);
        self.speech.quiet_if_unasked(known);
    }

    /// Не вышло. Если с тех пор открыли другой проект или велели перестать, о здешней неудаче не говорят.
    pub fn has_failed(self, why: &Refusal) {
        let mut known = self.speech.known();
        if known.obeys(self.talk) {
            known.refusal = Some(why.clone());
        }
    }
}

impl Drop for InHands<'_> {
    fn drop(&mut self) {
        let mut known = self.speech.known();
        known.in_hands.remove(&self.talk.number);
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
        let speech = Speech::new(ear.clone(), PathBuf::new(), Afresh::default());
        let talk = Talk::begin(host.project_turn());
        let in_hands = speech.begin(talk, view(&host), Asker::Owner).unwrap();
        let former = speech.news(talk, None).unwrap();
        let turn = speech.takes_over(talk).unwrap();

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
            speech.settle(talk, &former, Some(refusal.clone())),
            Settled::CalledOff
        ));
        let order = SpeechOrder {
            needs: Vec::new(),
            files: Vec::new(),
            material: SpeechMaterial::OnlyMusic,
            lost: HashMap::new(),
        };
        assert!(speech.takes_over(talk).is_none());
        assert!(!speech.orders((talk, turn), &former, order));
        assert!(speech.material().is_none() && ear.state().wanted.is_empty());
        in_hands.has_failed(&refusal);
        assert!(speech.refusal().is_none());
        assert!(!speech.listens());
        let run = speech.follow(host.project_turn(), view(&host), (true, rules));
        assert!(run.is_some(), "за готовым нового проекта идут");
    }

    /// Файл с голосом вернулся на место или стал другим. С этого мига готовое — уже не вся речь: на месте ещё не расслышанного нашли бы паузу. Ждать, пока это заметит служба, нельзя.
    #[test]
    fn a_returned_file_unsettles_the_text_at_once() {
        let film = Project::new(Default::default());
        let settings = ClientSettings::default();
        let host = crate::session::open(film, &settings, Default::default()).unwrap();
        let ear = Arc::new(FakeSpeech::default());
        let speech = Speech::new(ear.clone(), PathBuf::new(), Afresh::default());
        let talk = Talk::begin(host.project_turn());
        let _in_hands = speech.begin(talk, view(&host), Asker::Owner).unwrap();
        let asked = speech.news(talk, None).unwrap();
        assert!(matches!(speech.settle(talk, &asked, None), Settled::Done));
        ear.state().progress = Some(SpeechProgress::Ready);
        let place = asked.view.prints[0];
        let is_whole = || speech.look(host.project_turn(), place, 0).is_whole;
        assert!(is_whole());
        speech.files_have_changed();
        assert!(!is_whole());
    }

    /// Просьба прежнего проекта висела на диске с файлами модели и дошла до дела уже при новом. Проект меняет только хозяин, а она уходит ни с чем.
    #[test]
    fn a_late_hand_does_not_bring_its_project_back() {
        let film = Project::new(Default::default());
        let settings = ClientSettings::default();
        let host = crate::session::open(film.clone(), &settings, Default::default()).unwrap();
        let speech = Speech::new(
            Arc::new(FakeSpeech::default()),
            PathBuf::new(),
            Afresh::default(),
        );
        let (late, its_view) = (Talk::begin(host.project_turn()), view(&host));
        host.open(Opened::new(film)).unwrap();
        let rules = crate::session::works::fake::settings().now().media.gaps;
        speech.is_needed();
        speech.follow(host.project_turn(), view(&host), (true, rules));
        let present = Talk::begin(host.project_turn());
        assert!(speech.begin(late, its_view, Asker::Owner).is_none());
        assert!(speech.is_in_force(present) && !speech.is_in_force(late));
    }
}
