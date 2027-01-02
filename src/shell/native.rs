//! Bounded ApplicationHandler из pinned app_shell: startup, resize, compose, submit.
//! egui-winit переводит ввод один раз; app разрешает close лишь после save/drain.
use super::closing::{ClosingDeed, ClosingWatch};
use super::desktop_theme::DesktopTheme;
use super::wayland_drop::{DroppedPath, WaylandDrop};
use super::wheel::WheelGesture;
use super::{
    WindowSettings,
    frame_policy::{DropAction, DroppedFramePolicy},
    gpu::{DrawOutcome, Renderer, UiFrame},
};
use crate::{
    app::{Closing, EditorApp, Farewell, SightWatch},
    ending::Stop,
    gpu_textures::GpuSession,
    shelves::ShelvesHome,
    workspace::SettingsHome,
};

/// Дошёл ли кадр до видеокарты.
enum NativeFrameOutcome {
    Submitted,
    Skipped,
}

#[cfg(all(test, target_os = "linux"))]
#[path = "gpu_tests.rs"]
mod gpu_tests;
use anyhow::{Context, Result};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    platform::run_on_demand::EventLoopExtRunOnDemand,
    window::{UserAttentionType, Window, WindowId},
};

/// Просьба к циклу окна из другого потока.
#[derive(Clone, Copy, Debug)]
enum Call {
    /// Перерисовать окно к этому моменту: приходит от egui и из рабочих потоков движка.
    RepaintAt(Instant),
    /// Система просит закончить. Кадра для этого не ждут: свёрнутому окну его могут и не дать.
    EndOfWork,
}

/// Редактору нужна видеокарта, а она появляется только вместе с окном.
type BuildEditor = Box<dyn FnOnce(GpuSession) -> Result<EditorApp>>;

/// Ошибка сохраняется до возврата из цикла: callback не может вернуть Result наружу.
struct NativeHost {
    /// Заполнен до появления окна, затем превращается в `editor`.
    build_editor: Option<BuildEditor>,
    editor: Option<EditorApp>,
    repaint: EventLoopProxy<Call>,
    settings: WindowSettings,
    runtime: Option<WindowRuntime>,
    failure: Option<anyhow::Error>,
    /// Настройки и полки редактора: последний раз их пишут, когда окна уже нет.
    editor_homes: Option<(SettingsHome, ShelvesHome)>,
}

/// Все объекты одной GPU-сессии живут вместе; повторный resumed их не создаёт.
struct WindowRuntime {
    // Clipboard использует borrowed Wayland display: уничтожается раньше окна/GPU.
    input: egui_winit::State,
    context: egui::Context,
    renderer: Renderer,
    window: Arc<Window>,
    repaint_at: Option<Instant>,
    /// Сказано ли в заголовке, что микрофон открыт.
    title_tells_of_microphone: bool,
    /// Файлы из файлового менеджера на Wayland; на X11 их приносит сам winit.
    file_drop: Option<WaylandDrop>,
    desktop_theme: DesktopTheme,
    /// Решает, ждать событие окна, повторять кадр или считать отказ фатальным.
    drop_policy: DroppedFramePolicy,
    /// Закрывает прокрутку, о конце которой система не сообщила.
    wheel: WheelGesture,
    closing: ClosingWatch,
    /// Позвали ли человека и откликнулся ли он: на X11 зов сам не гаснет.
    awaits_person: bool,
    /// Когда посмотреть, как идёт закрытие.
    closing_looks_at: Option<Instant>,
    /// Увидел ли человек подпись, без которой микрофон не включают.
    sight: SightWatch<gpu::PresentTicket>,
}

pub(crate) fn run(
    build_editor: impl FnOnce(GpuSession) -> Result<EditorApp> + 'static,
    settings: WindowSettings,
) -> Result<()> {
    let mut event_loop = EventLoop::with_user_event()
        .build()
        .context("Не удалось создать Linux event loop")?;
    let mut host = NativeHost {
        build_editor: Some(Box::new(build_editor)),
        editor: None,
        repaint: event_loop.create_proxy(),
        settings,
        runtime: None,
        failure: None,
        editor_homes: None,
    };
    // Цикл остаётся нашим и после возврата: при ошибке соединения winit не зовёт `exiting`,
    // а окно, буфер обмена и бросок файлов обязаны исчезнуть раньше соединения с дисплеем.
    let outcome = event_loop
        .run_app_on_demand(&mut host)
        .context("Linux event loop завершился с ошибкой");
    let failure = host.failure.take();
    // Рабочий стол закрылся раньше нас: спросить уже некого, а работу сберечь можно.
    host.end_editor();
    let editor_homes = host.editor_homes.take();
    drop(host);
    drop(event_loop);
    // Диск, который не отвечает, и файл, который держит другая программа, окна на экране не удерживают.
    if let Some((settings, shelves)) = editor_homes {
        settings.write_last(&|| false);
        shelves.finish(&|| false);
    }
    outcome?;
    failure.map_or(Ok(()), Err)
}

impl WindowRuntime {
    fn new(
        event_loop: &ActiveEventLoop,
        settings: &WindowSettings,
        repaint: EventLoopProxy<Call>,
    ) -> Result<Self> {
        let window = Arc::new(
            event_loop
                .create_window(settings.attributes())
                .context("Не удалось создать native окно Fasticreator")?,
        );
        // Единственное создание device/queue; UI и будущий video используют эту пару.
        let renderer =
            Renderer::new(window.clone()).context("Не удалось запустить shared GPU renderer")?;
        let context = egui::Context::default();
        crate::theme::fonts::install(&context);
        // Без этого спящее окно не узнало бы, что рабочий поток приготовил кадр.
        context.set_request_repaint_callback(move |request| {
            if let Some(at) = Instant::now().checked_add(request.delay) {
                // Цикла событий уже нет только при закрытии: перерисовывать нечего.
                let _ = repaint.send_event(Call::RepaintAt(at));
            }
        });
        let input = egui_winit::State::new(
            context.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(renderer.max_texture_side()),
        );
        window.request_redraw();
        let wake_context = context.clone();
        let file_drop =
            WaylandDrop::listen(&window, Arc::new(move || wake_context.request_repaint()));
        let wake_context = context.clone();
        let desktop_theme = DesktopTheme::listen(Arc::new(move || wake_context.request_repaint()));
        Ok(Self {
            file_drop,
            desktop_theme,
            window,
            renderer,
            context,
            input,
            repaint_at: None,
            title_tells_of_microphone: false,
            drop_policy: DroppedFramePolicy::new(
                settings.surface_retry_delay,
                settings.max_consecutive_surface_failures,
            ),
            wheel: WheelGesture::new(settings.wheel_quiet_time),
            closing: ClosingWatch::default(),
            awaits_person: false,
            closing_looks_at: None,
            sight: SightWatch::default(),
        })
    }

    /// Доступ движка к видеокарте окна.
    fn gpu_session(&self) -> GpuSession {
        let context = self.context.clone();
        GpuSession {
            gpu: self.renderer.gpu(),
            textures: self.renderer.textures(),
            wake: Arc::new(move || context.request_repaint()),
        }
    }

    /// Знак об открытом микрофоне в заголовке. Кадра он не ждёт: свёрнутому окну их не дают, а соврал бы знак именно там.
    fn follow_microphone(&mut self, editor: &EditorApp) {
        let is_open = editor.is_microphone_open();
        if self.title_tells_of_microphone != is_open {
            self.title_tells_of_microphone = is_open;
            self.window.set_title(&editor.window_title());
        }
    }

    /// Передаёт egui файлы, которые держат над окном или уже бросили.
    fn follow_desktop_theme(&mut self) {
        if let Some(theme) = self.desktop_theme.take_change() {
            // egui помнит это значение между кадрами, редактор читает его как `system_theme`.
            self.input.egui_input_mut().system_theme = Some(theme);
            self.window.request_redraw();
        }
    }

    fn follow_file_drop(&mut self) {
        let Some(listener) = &mut self.file_drop else {
            return;
        };
        let news = match listener.poll() {
            Ok(news) => news,
            Err(error) => {
                // Соединение сломано: о самом окне об этом сообщит winit.
                eprintln!("Перетаскивание файлов прервано: {error:#}");
                self.file_drop = None;
                return;
            }
        };
        let input = self.input.egui_input_mut();
        if input.hovered_files.is_empty() == news.hovering || !news.files.is_empty() {
            self.window.request_redraw();
        }
        input.hovered_files.clear();
        if news.hovering {
            // Имена файлов источник называет только после броска.
            input.hovered_files.push(egui::HoveredFile::default());
        }
        for file in news.files {
            input.dropped_files.push(Arc::new(DroppedPath(file)));
        }
    }

    /// Сообщает egui о конце прокрутки, если колесо затихло молча.
    fn close_quiet_wheel(&mut self) {
        if let Some(end) = self.wheel.take_end(Instant::now()) {
            self.input.egui_input_mut().events.push(end);
            self.window.request_redraw();
        }
    }

    /// Ближайший момент, когда циклу событий пора проснуться самому.
    fn next_wake(&self) -> Option<Instant> {
        let wakes = [
            self.repaint_at,
            self.wheel.closes_at(),
            self.closing_looks_at,
        ];
        wakes.into_iter().flatten().min()
    }

    /// Показывает окно человеку: у него спрашивают то, чего без него не решить.
    ///
    /// Развернуть само себя окно на Wayland не вправе: этого нет в протоколе. Там остаётся позвать человека, и панель задач выделяет окно, пока его не откроют.
    fn call_the_person(&mut self) {
        if !self.window.has_focus() {
            self.window.set_minimized(false);
            self.window.focus_window();
            self.window
                .request_user_attention(Some(UserAttentionType::Critical));
            self.awaits_person = true;
        }
        self.repaint_by(Instant::now());
    }

    /// Что делать с просьбой закрыть окно. `true` — пора выходить.
    fn follow_closing(&mut self, editor: &EditorApp, closing: Closing) -> bool {
        let again = editor.looks_at_closing_in(closing);
        self.closing_looks_at = again.and_then(|pace| Instant::now().checked_add(pace));
        match self.closing.follow(closing) {
            ClosingDeed::Nothing => false,
            ClosingDeed::CallThePerson => {
                self.call_the_person();
                false
            }
            ClosingDeed::Exit => true,
        }
    }

    /// Оставляет ближайший из сроков перерисовки.
    fn repaint_by(&mut self, at: Instant) {
        self.repaint_at = Some(self.repaint_at.map_or(at, |planned| planned.min(at)));
    }

    fn draw(
        &mut self,
        editor: &mut EditorApp,
        event_loop: &ActiveEventLoop,
    ) -> Result<NativeFrameOutcome> {
        let size = self.window.inner_size();
        // Minimized surface не acquire/submit; не потребляем atlas deltas без кадра.
        if size.width == 0 || size.height == 0 {
            return Ok(NativeFrameOutcome::Skipped);
        }
        if let Some(reason) = self.renderer.device_lost() {
            anyhow::bail!("GPU device lost: {reason}");
        }
        // Окну дали ещё один кадр: значит, прошлый дошёл до экрана.
        let renderer = &self.renderer;
        if let Some(sign) = self.sight.next_frame(|frame| renderer.fate(frame)) {
            editor.sign_is_seen(sign);
        }
        let mut input = self.input.take_egui_input(&self.window);
        input.events = self.wheel.whole(input.events);
        if self.wheel.awaits_frame() {
            self.window.request_redraw();
        }
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        egui_winit::update_viewport_info(
            viewport,
            &self.context,
            &self.window,
            false, /* is_init: окно уже создано */
        );
        let output = self.context.run_ui(input, |ui| editor.compose(ui));
        self.input.handle_platform_output_with_event_loop(
            &self.window,
            event_loop,
            output.platform_output,
        );
        let mut repaint_delay = Duration::MAX;
        if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT) {
            repaint_delay = viewport.repaint_delay;
            // Одной команды мало: egui умеет присылать Close и сам. Решает редактор, который
            // уже спросил о несохранённых правках.
            if editor.close_is_confirmed()
                && viewport
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, egui::ViewportCommand::Close))
            {
                event_loop.exit();
            }
            let commands = viewport
                .commands
                .iter()
                .filter(|cmd| {
                    !matches!(
                        cmd,
                        egui::ViewportCommand::Close | egui::ViewportCommand::CancelClose
                    )
                })
                .cloned();
            let info = self
                .input
                .egui_input_mut()
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default();
            let mut actions = Vec::new();
            egui_winit::process_viewport_commands(
                &self.context,
                info,
                commands,
                &self.window,
                &mut actions,
            );
            self.apply_viewport_actions(actions);
        }
        let paint_jobs = self
            .context
            .tessellate(output.shapes, output.pixels_per_point);
        let outcome = self.renderer.draw(
            &self.window,
            UiFrame {
                paint_jobs,
                textures_delta: output.textures_delta,
                size_in_pixels: [size.width, size.height],
                pixels_per_point: output.pixels_per_point,
                carries: editor.take_frame_to_carry(),
            },
        )?;
        let frame_outcome = match outcome {
            DrawOutcome::Queued => {
                editor.frame_is_queued();
                if let Some(frame) = self.renderer.accepted() {
                    let sign = editor.unseen_sign(&self.context);
                    self.sight.accepted(frame, sign);
                }
                self.drop_policy.on_submitted();
                editor.window_reached_screen();
                NativeFrameOutcome::Submitted
            }
            DrawOutcome::Dropped(reason) => {
                let decision = self.drop_policy.on_dropped(reason);
                // Причину сообщаем один раз за серию: повтор каждые 16 мс засорял бы stderr.
                if decision.should_report {
                    eprintln!("Native frame was not accepted: {reason:?}");
                }
                match decision.action {
                    // Окно скрыто/свёрнуто: таймер не нужен, redraw придёт от события окна.
                    DropAction::WaitForWindowEvent => {}
                    // Basic recovery; полная idle/wake policy принадлежит S27.
                    DropAction::RetryAfter(delay) => repaint_delay = repaint_delay.min(delay),
                    DropAction::Fatal {
                        reason,
                        consecutive_failures,
                    } => anyhow::bail!(
                        "GPU surface не восстановилась: {consecutive_failures} кадров подряд пропущено, последняя причина {reason:?}"
                    ),
                }
                NativeFrameOutcome::Skipped
            }
        };
        self.repaint_at = Instant::now().checked_add(repaint_delay);
        Ok(frame_outcome)
    }

    /// Clipboard viewport actions возвращаются во ввод следующего кадра:
    /// TextEdit и editor сами решают, кто имеет фокус и кому принадлежит событие.
    /// Shell не вызывает монтажные команды и не дублирует keyboard translator.
    fn apply_viewport_actions(&mut self, actions: Vec<egui_winit::ActionRequested>) {
        let previous = self.input.egui_input().events.len();
        for action in actions {
            match action {
                egui_winit::ActionRequested::Cut => {
                    self.input.egui_input_mut().events.push(egui::Event::Cut);
                }
                egui_winit::ActionRequested::Copy => {
                    self.input.egui_input_mut().events.push(egui::Event::Copy);
                }
                egui_winit::ActionRequested::Paste => {
                    if let Some(contents) = self.input.clipboard_text() {
                        let contents = contents.replace("\r\n", "\n");
                        if !contents.is_empty() {
                            self.input
                                .egui_input_mut()
                                .events
                                .push(egui::Event::Paste(contents));
                        }
                    }
                }
                egui_winit::ActionRequested::Screenshot(_) => {
                    // Editor не запрашивает screenshots. Не выдаём отсутствие readback
                    // контракта за исполненный native action или пустой снимок.
                    eprintln!(
                        "Native viewport screenshot unsupported: GPU readback is not configured"
                    );
                }
            }
        }
        if self.input.egui_input().events.len() > previous {
            self.window.request_redraw();
        }
    }
}

impl NativeHost {
    /// Прощается с редактором раньше, чем его разрушат. Человек закрыл его сам — здесь делать уже нечего.
    fn end_editor(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.end_without_a_window();
        }
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let runtime = WindowRuntime::new(event_loop, &self.settings, self.repaint.clone())?;
        if let Some(build_editor) = self.build_editor.take() {
            let mut editor = build_editor(runtime.gpu_session())?;
            editor.show_dialogs_over(runtime.window.clone());
            // Слушают с этого мига, а не раньше: терять ещё нечего, а запуск, который завис, должен умирать по первой просьбе.
            let calls = self.repaint.clone();
            let ask = move || {
                // Цикла событий уже нет — окно закрывается само.
                let _ = calls.send_event(Call::EndOfWork);
            };
            let listens = Stop::on_signals().and_then(|stop| editor.end_with_the_system(stop, ask));
            if let Err(error) = listens {
                // Работать это не мешает: автосохранение идёт своим чередом.
                eprintln!("The editor will not hear the system asking it to end: {error}");
            }
            self.editor_homes = Some((editor.settings_home(), editor.shelves_home()));
            self.editor = Some(editor);
        }
        self.runtime = Some(runtime);
        Ok(())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        self.failure = Some(error);
        event_loop.exit();
    }
}

/// После этого события рука до окна не дотянется: его ушли в другое или убрали с экрана. Сворачивание на Wayland видно только по потере фокуса.
const fn takes_hand_away(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::Focused(false) | WindowEvent::Occluded(true)
    )
}

impl ApplicationHandler<Call> for NativeHost {
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Обычный выход: всё, что живёт на соединении окна, закрываем здесь. Выход по ошибке
        // соединения сюда не заходит — его порядок закрытия держит `run`.
        self.end_editor();
        // Редактор держит потоки движка и текстуры: закрываем его раньше видеокарты.
        drop(self.editor.take());
        if let Some(runtime) = self.runtime.take() {
            if let Err(error) = runtime
                .renderer
                .wait_for_gpu_idle(self.settings.gpu_drain_timeout)
            {
                let cleanup_error = anyhow::anyhow!("Native GPU shutdown: {error}");
                self.failure = Some(match self.failure.take() {
                    Some(original) => original.context(cleanup_error),
                    None => cleanup_error,
                });
            }
            drop(runtime);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.runtime.is_some() || self.failure.is_some() {
            return;
        }
        if let Err(error) = self.start(event_loop) {
            self.fail(event_loop, error);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, call: Call) {
        match call {
            Call::RepaintAt(at) => {
                if let Some(runtime) = &mut self.runtime {
                    runtime.repaint_by(at);
                }
            }
            Call::EndOfWork => {
                let farewell = self.editor.as_mut().map(EditorApp::end_by_system);
                match (farewell, &mut self.runtime) {
                    (Some(Farewell::PersonDecides), Some(runtime)) => runtime.call_the_person(),
                    _ => event_loop.exit(),
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(runtime) = &mut self.runtime else {
            return;
        };
        if runtime.window.id() != window_id {
            return;
        }
        let response = runtime.input.on_window_event(&runtime.window, &event);
        // У свёрнутого окна кадров нет, и панель отпускания кнопки уже не увидит: перетаскивание кончают по самому событию.
        if takes_hand_away(&event)
            && let Some(editor) = &mut self.editor
        {
            editor.finish_abandoned_drag();
        }
        if let WindowEvent::MouseWheel { phase, .. } = &event {
            runtime.wheel.on_wheel(*phase, Instant::now());
        }
        match event {
            // Решает редактор, и кадра он не ждёт: свёрнутому окну его не дадут.
            WindowEvent::CloseRequested => match &mut self.editor {
                Some(editor) => {
                    let closing = editor.close_is_asked();
                    runtime.closing.is_asked_again();
                    if runtime.follow_closing(editor, closing) {
                        event_loop.exit();
                    }
                    runtime.window.request_redraw();
                }
                // Редактор так и не появился: беречь нечего.
                None => event_loop.exit(),
            },
            WindowEvent::Focused(true) => {
                if std::mem::take(&mut runtime.awaits_person) {
                    runtime.window.request_user_attention(None);
                }
                if response.repaint {
                    runtime.window.request_redraw();
                }
            }
            // Окно снова видно: пропущенные кадры ждали именно этого.
            WindowEvent::Occluded(false) => runtime.window.request_redraw(),
            WindowEvent::Resized(size) => {
                let resized = runtime.renderer.resize(size.width, size.height);
                runtime.window.request_redraw();
                if let Err(error) = resized {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(editor) = &mut self.editor
                    && let Err(error) = runtime.draw(editor, event_loop)
                {
                    self.fail(event_loop, error);
                }
            }
            _ if response.repaint => runtime.window.request_redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(runtime) = &mut self.runtime else {
            return;
        };
        runtime.follow_file_drop();
        runtime.follow_desktop_theme();
        runtime.close_quiet_wheel();
        if let Some(editor) = &mut self.editor {
            runtime.follow_microphone(editor);
            let closing = editor.follow_closing();
            if runtime.follow_closing(editor, closing) {
                event_loop.exit();
            }
        }
        if runtime
            .repaint_at
            .take_if(|deadline| *deadline <= Instant::now())
            .is_some()
        {
            runtime.window.request_redraw();
        }
        event_loop.set_control_flow(
            runtime
                .next_wake()
                .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{WindowEvent, takes_hand_away};

    #[test]
    fn losing_the_window_ends_a_drag_and_coming_back_does_not() {
        assert!(takes_hand_away(&WindowEvent::Focused(false)));
        assert!(takes_hand_away(&WindowEvent::Occluded(true)));
        assert!(!takes_hand_away(&WindowEvent::Focused(true)));
        assert!(!takes_hand_away(&WindowEvent::Occluded(false)));
        assert!(!takes_hand_away(&WindowEvent::CloseRequested));
    }
}
