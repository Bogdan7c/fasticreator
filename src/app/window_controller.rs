//! Окно как клиент документа: правит его и читает из того места, куда человек смотрит.
//!
//! Документ принадлежит сессии ядра, взгляд — окну ([`ClientView`]). Здесь они встречаются: каждая команда уходит с открытым
//! местом, а панели и плеер получают готовое чтение этого же места. Перейти в другой монтаж, вид или формат — значит
//! перечитать документ, а не изменить его.
//!
//! У сессии окно берёт снимок ([`View`]) и до следующей перемены читает только его: под замок ради каждой надписи не ходят.
//! Чужую правку оно видит, когда её увидит ([`WindowController::catch_up`]).
//!
//! Показывает окно одну ветку проекта. Что с ветками можно сделать, лежит в [`variants`], а как просят службы — в [`works`].

/// Ветки глазами окна.
#[path = "window_variants.rs"]
mod variants;
/// Просьбы окна к службам.
#[path = "wanted_works.rs"]
mod wanted_works;
#[path = "window_works.rs"]
mod works;
pub(super) use variants::NotShown;
pub(super) use wanted_works::CutShort;
use wanted_works::WantedWorks;
pub(super) use works::DoneWork;

use crate::editor::{
    AutosaveScope, Batch, CommandOutcome, DocumentRevision, EditorCommand, GestureOutcome,
    HistoryOutcome, SaveState,
};
use crate::model::{
    knowledge::{Knowledge, KnownProject},
    project::{Place, PlaceGone, Project, SequenceId},
    readings::Readings,
    window_view::{PreviewQuality, WindowView},
};
use crate::session::project::{
    Destination, Leaving, Look, Next, NextSave, NotBegun, ProjectHome, Saving, Where,
};
use crate::session::works::{Clerk, PriorEdit};
use crate::state::client_view::{ClientView, Seat};
use kernel::{Cause, Ear, Host, Link, Package, Parting, Refused, Session, View, Waker};
use protocol::{EventBody, Job, Refusal, RefusalCode, Variant, VariantId};
use std::{
    cell::RefCell,
    sync::Arc,
    time::{Instant, SystemTime},
};

/// Сколько новостей брать за раз. Окну важно лишь, что они были: очередь опустошается вся, а пачка держит её короткой.
const NEWS_AT_ONCE: usize = 256;

/// Какой документ сейчас виден в окне. Меняется от правки, от каждого кадра жеста и от перехода в другое место.
///
/// С версией документа не связана: ту двигают только подтверждённые правки, и отвечает она на другой вопрос.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct SeenVersion(u64);

impl SeenVersion {
    pub(super) const fn number(self) -> u64 {
        self.0
    }
}

/// Почему окно никуда не перешло.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MoveError {
    /// Сначала надо закончить перетаскивание: рука ведёт клип открытого монтажа.
    GestureOpen,
    Gone(PlaceGone),
}

/// Почему оттуда больше не прочитать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SeatGone {
    /// Ветку убрали.
    Variant,
    Place(PlaceGone),
}

pub struct WindowController {
    /// Полная власть над сессией: открыть проект, начать запись, принять ответы служб.
    host: Host,
    session: Session,
    /// Связь владельца: от его имени окно правит.
    link: Link,
    ear: Ear,
    /// Документ и всё, что о нём известно, на миг последнего взгляда.
    sight: View,
    view: ClientView,
    readings: Readings,
    /// Чтения мест, которых сейчас на экране нет: показанному место в памяти они не занимают.
    elsewhere: RefCell<Readings>,
    /// Документ с открытым жестом, каким он виден с места окна.
    seen: Arc<Project>,
    /// То же без кадра предпросмотра: от этого считают перетаскивание.
    before_preview: Arc<Project>,
    version: SeenVersion,
    /// На экране недотянутое: рука ведёт вещь, и подтверждённый документ с увиденным расходится.
    hand_is_ahead: bool,
    /// Файл проекта. Место у него одно на программу, и меняется оно вместе с документом.
    home: ProjectHome,
    /// Ветки проекта, главная первой, на миг последней новости.
    variants: Vec<Variant>,
    /// Работы, о конце которых ядро уже сказало, а окно ещё не смотрело. Столы получают из них только готовое: [`Self::take_done_works`].
    ended_works: Vec<Job>,
    /// Составляет просьбы к службам: ждать ответа окну нельзя.
    clerk: Clerk,
    /// Что из них ещё не кончилось.
    wanted: WantedWorks,
    /// Сколько раз окно просило остановить работу: по этому стенд видит отмену, отложенную до следующего кадра.
    #[cfg(test)]
    stops: std::cell::Cell<u64>,
    /// Последняя правка самого окна и версия, которой она кончилась.
    last_edit: Option<(DocumentRevision, PriorEdit)>,
}

/// Версия документа, которую не спутать ни с такой же в другой ветке, ни с такой же в другом проекте.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ShownVersion {
    project: kernel::ProjectTurn,
    variant: VariantId,
    revision: DocumentRevision,
}

impl WindowController {
    /// Подключает окно к сессии.
    pub fn new(host: Host, home: ProjectHome) -> anyhow::Result<Self> {
        let session = host.session();
        let joined = crate::session::connect_window(&session)?;
        let sight = session.view(joined.link);
        let sight = sight.map_err(|refusal| anyhow::anyhow!("{:?}", refusal.reason))?;
        let nothing = Arc::new(sight.shown.clone());
        let clerk = Clerk::new(session.clone(), joined.link, joined.ear.waker());
        let mut controller = Self {
            host,
            session,
            link: joined.link,
            ear: joined.ear,
            sight,
            view: ClientView::default(),
            readings: Readings::default(),
            elsewhere: RefCell::default(),
            seen: Arc::clone(&nothing),
            before_preview: nothing,
            version: SeenVersion::default(),
            hand_is_ahead: false,
            home,
            variants: Vec::new(),
            ended_works: Vec::new(),
            clerk,
            wanted: WantedWorks::default(),
            #[cfg(test)]
            stops: std::cell::Cell::default(),
            last_edit: None,
        };
        controller.look_at_variants();
        controller.tell_the_look();
        controller.read_again();
        Ok(controller)
    }

    #[cfg(test)]
    pub fn of(document: Project) -> Self {
        let host = crate::session::open(document, &Default::default(), Default::default());
        Self::new(host.unwrap(), ProjectHome::default()).unwrap()
    }

    pub(super) const fn host(&self) -> &Host {
        &self.host
    }

    /// Подпись человека за этим окном под тем, что меняют мимо документа, — настройками и полками: клиент окна и новое
    /// имя операции, как у чужой программы.
    pub(super) fn sign(&self) -> Cause {
        let client = self.link.client();
        match works::new_operation() {
            Ok(operation) => Cause::operation(client, operation),
            Err(why) => {
                eprintln!("Операцию окна назвать нечем: {why}");
                Cause::client(client)
            }
        }
    }

    pub(super) const fn home(&self) -> &ProjectHome {
        &self.home
    }

    /// Что окно видело, когда смотрело на проект в последний раз.
    pub(super) const fn sight(&self) -> &kernel::View {
        &self.sight
    }

    /// Связь окна для потока, который сравнивает ветки: читает и примеряет он от того же лица, но кадра не держит.
    pub(super) fn line_for_reading(&self) -> (Session, Link) {
        (self.session.clone(), self.link)
    }

    /// Будит это окно из чужого потока.
    pub(super) fn waker(&self) -> Waker {
        self.ear.waker()
    }

    /// Новое ухо на те же новости: им ждут в стороне от окна.
    pub(super) fn another_ear(&self) -> Result<Ear, Refusal> {
        self.session.ear(self.link)
    }

    /// Не изменилось ли что-нибудь без окна: правка другого клиента, сохранение, ответ ядру.
    /// Отвечает, видно ли это на экране.
    pub(super) fn catch_up(&mut self) -> bool {
        if !self.ear.has_news() {
            return false;
        }
        let mut has_missed = false;
        loop {
            match self.session.read_events(self.link, NEWS_AT_ONCE) {
                Ok(batch) => {
                    has_missed |= batch.gap.is_some();
                    let is_last = batch.events.len() < NEWS_AT_ONCE;
                    for event in batch.events {
                        if let EventBody::Job { job } = &event.body {
                            self.wanted.hear(job);
                            if job.state.is_over() {
                                self.ended_works.push(Job::clone(job));
                            }
                        }
                    }
                    if is_last {
                        break;
                    }
                }
                Err(refusal) => {
                    eprintln!("Новости ядра не прочитались: {:?}", refusal.reason);
                    break;
                }
            }
        }
        if has_missed {
            // Документ и так перечитают целиком, а о концах работ больше никто не скажет.
            self.recall_ended_works();
        }
        let before = self.version;
        self.look_at_variants();
        self.follow();
        self.version != before
    }

    pub fn knowledge(&self) -> &Knowledge {
        &self.sight.knowledge
    }

    /// Документ без жестов: то, что пойдёт в файл.
    pub fn confirmed_document(&self) -> &Project {
        &self.sight.confirmed
    }

    pub fn revision(&self) -> DocumentRevision {
        self.sight.revision
    }

    /// Что сейчас показано: проект, ветка и её версия. Прочитанное об одном к другому не относится.
    pub(super) const fn shown_version(&self) -> ShownVersion {
        ShownVersion {
            project: self.sight.project,
            variant: self.sight.variant,
            revision: self.sight.revision,
        }
    }

    /// Номер версии всей работы, какой окно видит её сейчас: по нему вопрос о потере замечает, что работа ушла вперёд.
    pub(super) const fn seen_work(&self) -> u64 {
        self.sight.work.0
    }

    /// До какого места дошла работа во всех ветках, каким его видел человек. Чужая программа могла тем временем уйти дальше.
    pub(super) const fn known_work(&self) -> Parting {
        Parting::losing(self.sight.project, self.sight.work)
    }

    pub fn can_undo(&self) -> bool {
        self.sight.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.sight.can_redo
    }

    pub fn gesture_active(&self) -> bool {
        self.sight.gesture.is_some()
    }

    #[cfg(test)]
    pub fn save_in_progress(&self) -> bool {
        self.sight.is_writing
    }

    #[cfg(test)]
    pub fn is_counting(&self) -> bool {
        self.sight.is_counting
    }

    pub fn saved_at(&self) -> Option<SystemTime> {
        self.sight.saved_at
    }

    #[cfg(test)]
    pub fn identity(&self) -> Option<crate::model::identity::ProjectIdentity> {
        self.sight.identity
    }

    /// Документ, каким он виден в окне: вместе с жестом, в открытом виде и формате.
    pub fn document(&self) -> &Project {
        &self.seen
    }

    /// Тот же документ, каким он хранится: с жестом, но без взгляда. На нём примеряют правки.
    pub fn stored_document(&self) -> &Project {
        &self.sight.shown
    }

    /// Документ вместе с посчитанным о нём: так его показывают.
    pub fn known(&self) -> KnownProject<'_> {
        KnownProject::new(self.document(), self.knowledge())
    }

    /// Документ, от которого считается перетаскивание: кадр предпросмотра в него не входит.
    pub fn document_before_preview(&self) -> &Project {
        &self.before_preview
    }

    /// Подтверждённое, каким его видно с места окна. Недотянутого рукой здесь нет: на полку кладут готовое.
    pub(super) fn confirmed_as_seen(&self) -> Arc<Project> {
        if !self.hand_is_ahead {
            return Arc::clone(&self.seen);
        }
        let (document, knowledge) = (&self.sight.confirmed, &self.sight.knowledge);
        let place = document.nearest_place(self.place());
        let read = self.elsewhere.borrow_mut().read(document, place, knowledge);
        // Ближайшее место есть всегда, поэтому запасной путь — документ как он хранится.
        read.unwrap_or_else(|_| Arc::new(document.clone()))
    }

    pub(super) const fn seen_version(&self) -> SeenVersion {
        self.version
    }

    pub const fn view(&self) -> &ClientView {
        &self.view
    }

    pub(super) const fn view_mut(&mut self) -> &mut ClientView {
        &mut self.view
    }

    pub const fn place(&self) -> Place {
        self.view.place()
    }

    /// Тот ли проект открыт, о котором просили. Пока просьба ждала окна, его могли заменить, а номера вещей у проектов совпадают.
    pub(super) fn check_project(&self, asked: kernel::ProjectTurn) -> Result<(), Refusal> {
        if self.sight.project == asked {
            return Ok(());
        }
        let refusal = Refusal::new(RefusalCode::Conflict);
        Err(refusal
            .because(kernel::reasons::PROJECT_REPLACED)
            .with("event", self.sight.event.0))
    }

    /// Откуда окно смотрит: ветка и место в ней.
    pub(super) const fn seat(&self) -> Seat {
        Seat {
            variant: self.sight.variant,
            place: self.place(),
        }
    }

    /// Документ, каким он виден с места `seat`. Служба отвечает не сразу, и её ответ относится к тому месту, откуда спросили,
    /// а не к тому, что открыли с тех пор.
    pub(super) fn read_from(&self, seat: Seat) -> Result<Arc<Project>, SeatGone> {
        if seat == self.seat() {
            return Ok(Arc::clone(&self.seen));
        }
        let elsewhere;
        let sight = if seat.variant == self.sight.variant {
            &self.sight
        } else {
            let read = self.session.view_in(self.link, seat.variant);
            elsewhere = read.map_err(|_| SeatGone::Variant)?;
            &elsewhere
        };
        let mut readings = self.elsewhere.borrow_mut();
        let read = readings.read(&sight.shown, seat.place, &sight.knowledge);
        read.map_err(SeatGone::Place)
    }

    /// То же, а если места там больше нет — из ближайшего к нему. Отказывает, только когда убрали саму ветку.
    pub(super) fn read_near(&self, seat: Seat) -> Result<Arc<Project>, SeatGone> {
        if seat.variant == self.sight.variant {
            return self.read_from(seat.at(self.sight.shown.nearest_place(seat.place)));
        }
        let sight = self.session.view_in(self.link, seat.variant);
        let sight = sight.map_err(|_| SeatGone::Variant)?;
        self.read_from(seat.at(sight.shown.nearest_place(seat.place)))
    }

    /// Берёт у сессии свежий снимок. Отказать владельцу она может, только если упала сама: окно остаётся с прежним.
    pub(super) fn look(&mut self) {
        match self.session.view(self.link) {
            Ok(sight) => self.sight = sight,
            Err(refusal) => eprintln!("Ядро не показало документ: {:?}", refusal.reason),
        }
        self.tell_the_look();
    }

    /// Взгляд в файл проекта ложится вместе с ним: автосохранению о новом говорят сразу, кадра окна оно не ждёт.
    fn tell_the_look(&self) {
        self.home.look_as(Look {
            window: self.view.kept(),
            variant: self.sight.variant,
        });
    }

    /// Перечитывает документ после любой его перемены. Если место убрали, окно оказывается в ближайшем к нему.
    fn read_again(&mut self) {
        let knowledge = &self.sight.knowledge;
        let mut read = |document: &Project, place: Place| {
            let place = document.nearest_place(place);
            let seen = self.readings.read(document, place, knowledge);
            // Ближайшее место есть всегда, поэтому запасной путь — документ как он хранится.
            seen.unwrap_or_else(|_| Arc::new(document.clone()))
        };
        let seen = read(&self.sight.shown, self.view.place());
        self.view.stand_at(seen.place());
        self.before_preview = read(&self.sight.base, self.view.place());
        self.seen = seen;
        self.hand_is_ahead =
            self.sight.gesture.is_some() && self.sight.shown != self.sight.confirmed;
    }

    /// То же после того, что меняет увиденное.
    fn follow(&mut self) {
        self.look();
        let before = Arc::clone(&self.seen);
        self.read_again();
        if !self.seen.is_same(&before) {
            self.version.0 += 1;
        }
    }

    /// Переходит в другое место. Документ, его версия, история и сохранность остаются прежними.
    pub(super) fn go_to(&mut self, place: Place) -> Result<(), MoveError> {
        if self.gesture_active() {
            return Err(MoveError::GestureOpen);
        }
        let shown = &self.sight.shown;
        shown.check_place(place).map_err(MoveError::Gone)?;
        self.finish_typing();
        self.view.stand_at(place);
        self.follow();
        Ok(())
    }

    /// Дорога в окне догоняет открытое место. Отдаёт монтаж, из которого ушли, если он сменился.
    pub(super) fn catch_up_with_view(&mut self) -> Option<SequenceId> {
        self.view.catch_up(&self.seen)
    }

    /// Применяет команду там, куда смотрит окно.
    #[cfg(test)]
    pub fn apply(&mut self, command: EditorCommand) -> Result<CommandOutcome, Refused> {
        self.apply_at(self.seat(), command)
    }

    /// Применяет команду на месте `seat`: ответ службы пришёл, а человек уже открыл другое.
    pub(super) fn apply_at(
        &mut self,
        seat: Seat,
        command: EditorCommand,
    ) -> Result<CommandOutcome, Refused> {
        if seat.variant != self.sight.variant {
            // Руки в другой ветке нет, и правка там сама по себе.
            return self.apply_beside_gesture(seat, command);
        }
        #[cfg(test)]
        let written = super::reached::written(&command);
        let outcome = self.session.apply(self.link, seat.place, command);
        #[cfg(test)]
        super::reached::note_edit(written, &outcome);
        self.follow();
        self.remember_edit(&outcome);
        outcome
    }

    /// Правка не от той руки, что держит жест: файл разобрался, служба ответила. `seat` — откуда её просили.
    pub(super) fn apply_beside_gesture(
        &mut self,
        seat: Seat,
        command: EditorCommand,
    ) -> Result<CommandOutcome, Refused> {
        let package = Package::at(seat.place).in_variant(seat.variant);
        self.run(&package, &command)
    }

    /// Дописывает правку, сделанную на месте `seat` к версии `since`.
    pub(super) fn complete(
        &mut self,
        since: DocumentRevision,
        seat: Seat,
        command: EditorCommand,
    ) -> Result<CommandOutcome, Refused> {
        let package = Package::at(seat.place).in_variant(seat.variant);
        self.run(&package.completing(since), &command)
    }

    fn run(
        &mut self,
        package: &Package,
        command: &EditorCommand,
    ) -> Result<CommandOutcome, Refused> {
        let taking = |batch: &mut Batch| batch.take(command.clone()).map(drop);
        let done = self.session.run(self.link, package, taking);
        self.follow();
        let outcome = done.map(|(outcome, ())| outcome);
        #[cfg(test)]
        super::reached::note_edit(super::reached::written(command), &outcome);
        self.remember_edit(&outcome);
        outcome
    }

    fn remember_edit(&mut self, done: &Result<CommandOutcome, Refused>) {
        if let Ok(outcome) = done
            && let Some(edit) = PriorEdit::of(outcome)
        {
            self.last_edit = Some((outcome.revision(), edit));
        }
    }

    /// Правка окна, которой кончилась версия `since`: служба допишет к ней свой итог, и отменятся они вместе. `None` — после неё правили ещё, и у итога будет своя
    /// отмена.
    pub(super) fn own_edit(&self, since: DocumentRevision) -> Option<PriorEdit> {
        let (revision, edit) = self.last_edit?;
        (revision == since).then_some(edit)
    }

    /// Кадр под рукой. Руки нет — это обычная команда: число в поле набирают без нажатия.
    pub(super) fn preview(&mut self, command: EditorCommand) -> Result<CommandOutcome, Refused> {
        if !self.gesture_active() {
            return self.apply_at(self.seat(), command);
        }
        let taking = |batch: &mut Batch| batch.take(command.clone()).map(drop);
        let frame = self.session.preview(self.link, taking);
        #[cfg(test)]
        super::reached::note_frame(super::reached::written(&command), &frame);
        self.follow();
        frame.map(|frame| frame.outcome)
    }

    /// Под рукой некуда встать. Руки нет — и показывать нечего.
    pub(super) fn preview_nothing(&mut self) -> Result<(), Refused> {
        if !self.gesture_active() {
            return Ok(());
        }
        let frame = self.session.preview_nothing(self.link);
        self.follow();
        frame.map(drop)
    }

    pub(super) fn begin_gesture(&mut self) -> Result<(), Refusal> {
        let begun = self.session.begin_gesture(self.link, self.place());
        self.look();
        begun.map(drop)
    }

    pub(super) fn commit_gesture(&mut self) -> Result<GestureOutcome, Refusal> {
        let outcome = self.session.commit_gesture(self.link);
        self.follow();
        outcome
    }

    pub(super) fn cancel_gesture(&mut self) -> Result<GestureOutcome, Refusal> {
        let outcome = self.session.cancel_gesture(self.link);
        self.follow();
        outcome
    }

    pub(super) fn finish_typing(&mut self) {
        if let Err(refusal) = self.session.finish_typing(self.link) {
            eprintln!("Набор текста не закончен: {:?}", refusal.reason);
        }
    }

    pub(super) fn undo(&mut self) -> Result<HistoryOutcome, Refusal> {
        let outcome = self.session.undo(self.link);
        self.go_after(&outcome);
        outcome
    }

    pub(super) fn redo(&mut self) -> Result<HistoryOutcome, Refusal> {
        let outcome = self.session.redo(self.link);
        self.go_after(&outcome);
        outcome
    }

    /// Шаг истории приводит окно туда, где правку делали.
    fn go_after(&mut self, outcome: &Result<HistoryOutcome, Refusal>) {
        if let Ok(HistoryOutcome::Restored(step)) = outcome {
            self.view.stand_at(step.place());
        }
        self.follow();
    }

    /// Принимает ответы служб. Документ от них не меняется, а увиденное может: клип услышал песню, стрелка в другом
    /// формате нашла свой предмет на выправленном кадре.
    pub(super) fn learn(&mut self, knowledge: Knowledge) {
        // Ответы о прежнем проекте сессия отбросит сама: снимок помнит, о котором они.
        self.host.learn(&self.sight.learned(knowledge));
        self.follow();
    }

    /// Открывает другой проект, если в нынешнем не потеряется больше разрешённого. Смотреть на него начинают с начала, а
    /// остальное — как помнит его файл. Отказали — в окне всё по-прежнему.
    pub(super) fn replace_project(&mut self, next: Next, leaving: Leaving) -> Result<(), Refusal> {
        let view = match &next {
            Next::File(file) => file.view,
            Next::New(_) => WindowView::USUAL,
        };
        #[cfg(test)]
        let name = match &next {
            Next::File(_) => "project.open",
            Next::New(_) => "project.new",
        };
        let replaced = self.home.replace(&self.host, next, leaving);
        #[cfg(test)]
        super::reached::note_about(name, [], super::reached::End::of(&replaced));
        replaced?;
        self.view = ClientView::default();
        self.view.draw_in(view.preview_quality);
        self.look_at_variants();
        self.follow();
        Ok(())
    }

    /// Сохранность, какой её видит человек. Сам документ судит по подтверждённому, а недотянутого в файле нет: окно этого не
    /// скрывает и перед закрытием спрашивает.
    pub fn save_state(&self) -> SaveState {
        match self.sight.file {
            SaveState::Saved | SaveState::NeverSaved if self.hand_is_ahead => SaveState::Dirty,
            state => state,
        }
    }

    /// Качество просмотра. В документе его нет.
    pub(super) fn draw_in(&mut self, quality: PreviewQuality) {
        self.view.draw_in(quality);
        self.tell_the_look();
    }

    pub(super) fn begin_save(&mut self, to: Destination) -> Result<Saving, NotBegun> {
        let (view, cause) = (self.view.kept(), Cause::client(self.link.client()));
        #[cfg(test)]
        let name = match &to {
            Destination::OwnFile => "project.save",
            _ => "project.save_as",
        };
        // Человек просит о том проекте, который видит.
        let about = self.sight.project;
        let saving = self
            .home
            .begin_save(&self.host, to, about, Some(view), cause);
        #[cfg(test)]
        super::reached::note_about(name, [], super::reached::End::of(&saving));
        let saving = saving?;
        self.look();
        Ok(saving)
    }

    /// То же, а начнётся она, когда кончится нынешняя: о проекте и со взглядом, какие у человека сейчас.
    pub(super) fn save_next(&self, to: Where) -> NextSave {
        #[cfg(test)]
        super::reached::note(match &to {
            Where::Home => "project.save",
            Where::Chosen(_) => "project.save_as",
        });
        NextSave {
            to,
            about: self.sight.project,
            view: self.view.kept(),
            cause: Cause::client(self.link.client()),
            asked_at: Instant::now(),
        }
    }

    /// То же без просьбы человека.
    pub(super) fn begin_autosave(&mut self, scope: AutosaveScope) -> Option<Saving> {
        let saving = self.home.begin_autosave(&self.host, scope);
        self.look();
        saving
    }
}
