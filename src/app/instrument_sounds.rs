//! Движения под звук инструментов: чего они ещё не слышали, то просят послушать, а услышанное отдают документу.
use super::EditorApp;
use crate::model::{ear::SoundKey, project::PlayedKey};

impl EditorApp {
    pub(super) fn follow_instrument_sounds(&mut self) {
        self.made_sounds.follow();
        let unheard = self.unheard_sounds().into_iter();
        let unheard = unheard.filter_map(|sound| match sound {
            SoundKey::Played(key) => Some(key),
            // Файлы слушает медиасервис.
            SoundKey::File(_) => None,
        });
        let unheard: Vec<PlayedKey> = unheard.collect();
        let known = self.controller.knowledge();
        let mut heard = known.heard().clone();
        for key in &unheard {
            if let Some(sound) = self.made_sounds.sound(*key) {
                heard = heard.with(*key, sound.map(|sound| sound.spectrum.clone()));
            }
        }
        // Без нового ответа документ не тревожат: с каждым набором пересчитывают всё, что стоит на услышанном.
        if heard != *known.heard() {
            self.controller.learn(known.with_heard(heard));
        }
        self.made_sounds.want(self.controller.document(), &unheard);
    }
}
