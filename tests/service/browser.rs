//! Настоящий браузер без окна. Профиль у него временный, а кроме этого компьютера ему не видно ничего.
use crate::service::{PATIENCE, wait};
use document::test_support::TempDir;
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

/// Так браузер называют на разных системах.
const NAMES: [&str; 5] = [
    "chromium",
    "chromium-browser",
    "google-chrome-stable",
    "google-chrome",
    "chrome",
];

/// Согласие не проверять страницу: молча проверка не пропускается никогда.
const WITHOUT_BROWSER: &str = "FASTICREATOR_WITHOUT_BROWSER";

/// Дольше закрытия браузера не ждут: проверка уже сказала своё.
const CLOSES_WITHIN: Duration = Duration::from_secs(10);

pub struct Browser {
    program: Child,
    socket: WebSocket<TcpStream>,
    asked: u64,
    _profile: TempDir,
}

/// `None` — человек сам сказал, что браузера нет.
pub fn open() -> Option<Browser> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&folders)
        .flat_map(|folder| NAMES.map(|name| folder.join(name)))
        .find(|path| path.is_file());
    let Some(path) = found else {
        assert!(
            std::env::var_os(WITHOUT_BROWSER).is_some(),
            "веб-стенд проверяет Chromium, а его нет; пропустить проверку: {WITHOUT_BROWSER}=1"
        );
        eprintln!("НЕ ПРОВЕРЕНО: веб-стенд, нет Chromium");
        return None;
    };
    Some(Browser::start(path))
}

impl Browser {
    fn start(path: PathBuf) -> Self {
        let profile = TempDir::new("browser");
        let mut command = Command::new(path);
        command
            .args(["--headless", "--remote-debugging-port=0", "--disable-gpu"])
            .args(["--no-first-run", "--no-default-browser-check"])
            .args(["--disable-background-networking", "--disable-sync"])
            .args(["--disable-component-update", "--disable-extensions"])
            .args(["--disable-default-apps", "--mute-audio"])
            // Любое имя, кроме этого компьютера, для браузера не существует.
            .arg("--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1")
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .env("HOME", profile.path())
            .env("XDG_CONFIG_HOME", profile.path())
            .env("XDG_CACHE_HOME", profile.path())
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let program = command.spawn().unwrap();
        // Порт и путь браузер записывает в свой профиль, когда готов слушать.
        let told = profile.file("DevToolsActivePort");
        let address = || {
            let told = fs::read_to_string(&told).ok()?;
            let (port, path) = told.trim().split_once('\n')?;
            Some((port.parse::<u16>().ok()?, path.to_owned()))
        };
        wait("браузер запустился", || {
            address().is_some()
        });
        let (port, path) = address().unwrap();
        let socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket.set_read_timeout(Some(PATIENCE)).unwrap();
        let url = format!("ws://127.0.0.1:{port}{path}");
        let (socket, _) = tungstenite::client(url, socket).unwrap();
        Self {
            program,
            socket,
            asked: 0,
            _profile: profile,
        }
    }

    fn ask(&mut self, session: Option<&str>, method: &str, params: Value) -> Value {
        self.asked += 1;
        let mut request = json!({ "id": self.asked, "method": method, "params": params });
        if let Some(session) = session {
            request["sessionId"] = session.into();
        }
        self.socket
            .send(Message::text(request.to_string()))
            .unwrap();
        loop {
            let Message::Text(text) = self.socket.read().unwrap() else {
                continue;
            };
            let mut answer: Value = serde_json::from_str(&text).unwrap();
            if answer["id"] == self.asked {
                assert_eq!(answer.get("error"), None, "{method}");
                return answer["result"].take();
            }
        }
    }

    /// Открывает страницу и ждёт, пока она соберётся.
    pub fn page(&mut self, url: &str) -> Page<'_> {
        let made = self.ask(None, "Target.createTarget", json!({ "url": url }));
        let target = json!({ "targetId": made["targetId"], "flatten": true });
        let attached = self.ask(None, "Target.attachToTarget", target);
        let session = attached["sessionId"].as_str().unwrap().to_owned();
        let mut page = Page {
            browser: self,
            session,
        };
        let ready = format!("location.href.startsWith({url:?}) && document.readyState");
        page.wait_for(&ready, "complete");
        page
    }
}

impl Drop for Browser {
    /// Просит закрыться самому: убитый оставил бы помощников, а они ещё пишут в профиль, который сейчас уберут.
    fn drop(&mut self) {
        let close = json!({ "id": 0, "method": "Browser.close" }).to_string();
        let is_asked = self.socket.send(Message::text(close)).is_ok();
        let until = Instant::now() + CLOSES_WITHIN;
        while is_asked && Instant::now() < until && matches!(self.program.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

pub struct Page<'a> {
    browser: &'a mut Browser,
    session: String,
}

impl Page<'_> {
    pub fn run(&mut self, script: &str) -> Value {
        let params = json!({ "expression": script, "returnByValue": true, "awaitPromise": true });
        let mut answer = self
            .browser
            .ask(Some(&self.session), "Runtime.evaluate", params);
        assert_eq!(answer.get("exceptionDetails"), None, "{script}");
        answer["result"]["value"].take()
    }

    pub fn fill(&mut self, field: &str, value: &str) {
        self.run(&format!(
            "document.getElementById({field:?}).value = {value:?}"
        ));
    }

    pub fn click(&mut self, button: &str) {
        self.run(&format!("document.getElementById({button:?}).click()"));
    }

    pub fn text(&mut self, id: &str) -> String {
        let text = self.run(&format!("document.getElementById({id:?}).textContent"));
        text.as_str().unwrap().to_owned()
    }

    pub fn wait_for(&mut self, script: &str, expected: &str) {
        let page = std::cell::RefCell::new(self);
        wait(&format!("{script} = {expected}"), || {
            page.borrow_mut().run(script) == expected
        });
    }

    /// Ждёт, пока в элементе появятся эти слова.
    pub fn wait_for_words(&mut self, id: &str, words: &str) {
        let until = Instant::now() + PATIENCE;
        loop {
            let seen = self.text(id);
            if seen.contains(words) {
                return;
            }
            assert!(
                Instant::now() < until,
                "не дождались «{words}» в {id}, там «{seen}»"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
