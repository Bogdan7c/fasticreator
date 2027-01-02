//! Кто будит окно. Кадр рисуют, когда есть что показать, и ни за чем в окне не следят по часам: о перемене говорит тот, у кого она случилась.
use super::{EditorApp, Keeper, notices};
use media_engine::playback::Wake;

impl EditorApp {
    /// С этих пор о случившемся без него окно узнаёт через `wake`. Зовут его из чужих потоков.
    pub(super) fn is_woken_by(&mut self, wake: &Wake) -> anyhow::Result<()> {
        let call = || {
            let wake = wake.clone();
            move || wake()
        };
        self.door.wake_by(call());
        self.errands.wake_by(call());
        let (settings, shelves) = (call(), call());
        self.workspace.home().followed_by(move |_| settings());
        self.shelves.home().followed_by(move |_| shelves());
        self.black_box.captures().attach_window(call());
        self.black_box.wakes(wake.clone());
        let ear = self.controller.another_ear();
        let ear = ear.map_err(|refusal| anyhow::anyhow!(notices::core_refusal_text(&refusal)))?;
        let host = self.controller.host().clone();
        // Тому же звонку отвечают и писарь, и помощники, и чужие правки: слышит его ухо окна.
        self.keeper = Some(Keeper::start(host, ear, call())?);
        Ok(())
    }
}
