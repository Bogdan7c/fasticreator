//! Окно, которое рисует кадр, только когда его попросили, — как настоящее, но без экрана. И то же окно, свёрнутое: кадров у него нет совсем.
//!
//! Обычная проверка гоняет кадры сама и поэтому не видит ни опроса, ни забытой побудки. Здесь видно и то и другое: окно, которое опрашивает, не заснёт, а которое не
//! разбудили — не проснётся.
use super::{
    Closing, EditorApp,
    tests::{raw_input, run_frame_output},
};
use egui::{Context, FullOutput, ViewportId};
use media_engine::playback::Wake;
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

/// Окно молчит столько — значит, спит. Опрос по сроку кадра за это время успел бы десяток раз.
const SILENCE: Duration = Duration::from_millis(300);
/// Дольше этого ни засыпать, ни просыпаться не ждут.
const PATIENCE: Duration = Duration::from_secs(20);

/// Кадры, о которых просят.
pub(super) struct OnDemand {
    context: Context,
    /// К каким мигам просили кадр.
    asked: Receiver<Option<Instant>>,
    paint_at: Option<Instant>,
    began: Instant,
    /// Сколько это окно прожило до того, как за него взялись здесь.
    lived: f64,
}

impl OnDemand {
    /// Дальше кадры этого окна рисуют только здесь. Первый ему дают сразу: так кончается и движение руки.
    pub fn of(context: &Context, app: &mut EditorApp, lived: f64) -> Self {
        let (ask, asked) = channel();
        context.set_request_repaint_callback(move |wanted| {
            // Окна уже нет — и рисовать некому.
            let _ = ask.send(Instant::now().checked_add(wanted.delay));
        });
        let woken = context.clone();
        let wake: Wake = Arc::new(move || woken.request_repaint());
        app.is_woken_by(&wake).unwrap();
        let began = Instant::now();
        Self {
            context: context.clone(),
            asked,
            paint_at: Some(began),
            began,
            lived,
        }
    }

    /// Следующий кадр. Не попросили о нём — окно проспало то, чего от него ждут.
    pub fn next(&mut self, app: &mut EditorApp, what: &str) -> FullOutput {
        let Some(frame) = self.within(app, PATIENCE) else {
            panic!("окно проспало: {what}. {}", stands_still(app));
        };
        frame
    }

    /// Ждёт, пока окно перестанет просить кадры, и отдаёт последний. Не перестало — оно опрашивает.
    pub fn rest(&mut self, app: &mut EditorApp) -> Option<FullOutput> {
        let until = Instant::now() + PATIENCE;
        let mut last = None;
        while let Some(frame) = self.within(app, SILENCE) {
            last = Some(frame);
            let causes = self.context.repaint_causes();
            assert!(Instant::now() < until, "окно не спит: {causes:?}");
        }
        last
    }

    /// Рисует кадр, когда о нём попросят. `None` — за это время не просили.
    fn within(&mut self, app: &mut EditorApp, patience: Duration) -> Option<FullOutput> {
        let until = Instant::now() + patience;
        loop {
            while let Ok(at) = self.asked.try_recv() {
                self.paint_by(at);
            }
            let now = Instant::now();
            if self.paint_at.is_some_and(|at| at <= now) {
                return Some(self.paint(app));
            }
            if now >= until {
                return None;
            }
            let wakes_at = self.paint_at.map_or(until, |at| at.min(until));
            if let Ok(at) = self.asked.recv_timeout(wakes_at - now) {
                self.paint_by(at);
            }
        }
    }

    /// Оставляет ближайший из сроков.
    fn paint_by(&mut self, at: Option<Instant>) {
        self.paint_at = self.paint_at.into_iter().chain(at).min();
    }

    fn paint(&mut self, app: &mut EditorApp) -> FullOutput {
        self.paint_at = None;
        let now = self.lived + self.began.elapsed().as_secs_f64();
        let output = run_frame_output(&self.context, app, raw_input(Vec::new(), now));
        let again = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        self.paint_by(Instant::now().checked_add(again));
        output
    }
}

/// На чём всё остановилось: чего ждут и у кого.
fn stands_still(app: &EditorApp) -> String {
    let save = &app.save;
    format!(
        "Закрытие: {:?}, спрашивают: {:?}, пишут: {}, ждут: {}, открыт диалог: {}, проект: {:?}, сказано: {:?}",
        app.close,
        save.question(),
        save.is_writing(),
        save.is_waiting(),
        save.dialog_open(),
        app.controller.save_state(),
        app.state.last_notice,
    )
}

pub(super) struct Sleeper {
    pub app: EditorApp,
    /// Что на экране: последний кадр.
    pub shown: FullOutput,
    frames: OnDemand,
}

impl Sleeper {
    pub fn with(mut app: EditorApp) -> Self {
        let mut frames = OnDemand::of(&Context::default(), &mut app, 0.0);
        let shown = frames.next(&mut app, "первого кадра");
        Self { app, shown, frames }
    }

    /// Ждёт, пока окно уснёт.
    pub fn falls_asleep(&mut self) {
        if let Some(last) = self.frames.rest(&mut self.app) {
            self.shown = last;
        }
    }

    /// Ждёт, пока в окне станет так. Кадр при этом рисуют, только когда о нём просят.
    pub fn wakes_up_to(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        while !is_so(self) {
            self.shown = self.frames.next(&mut self.app, what);
        }
    }
}

/// Чем будят цикл событий свёрнутого окна. Пока не позвали и не вышел срок, который назвало само окно, он спит: смотреть чаще ему незачем.
pub(super) struct Calls {
    heard: Receiver<()>,
    bell: Wake,
}

impl Calls {
    pub fn to(app: &mut EditorApp) -> Self {
        let (call, calls) = channel();
        let wake: Wake = Arc::new(move || {
            // Проверка кончилась раньше окна.
            let _ = call.send(());
        });
        app.is_woken_by(&wake).unwrap();
        Self {
            heard: calls,
            bell: wake,
        }
    }

    /// Тот же звонок для того, кого окно берёт уже после.
    pub fn bell(&self) -> Wake {
        Arc::clone(&self.bell)
    }

    /// Ведёт начатое закрытие без единого кадра, пока оно не дойдёт до `wanted`.
    pub fn close_up_to(&self, app: &mut EditorApp, wanted: Closing) {
        let _ = self.close_until(app, |closing| closing == wanted);
    }

    /// То же, пока закрытие не станет таким, какого ждут.
    pub fn close_until(&self, app: &mut EditorApp, is_it: impl Fn(Closing) -> bool) -> Closing {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let closing = app.follow_closing();
            if is_it(closing) {
                return closing;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "закрытие стоит: {closing:?}");
            let sleeps = app.looks_at_closing_in(closing);
            // Не позвали — разбудил срок.
            let _ = self
                .heard
                .recv_timeout(sleeps.map_or(left, |own| own.min(left)));
        }
    }
}
