//! Что знает собеседник: сама беседа, листок «о хозяине» и факты к месту. Прошлых просьб и экрана ему
//! не показывают, а из беседы в память не пишется ничего.

use alfred_brains::{BrainRequest, Tier, Trust};
use alfred_memory::RecalledKind;
use alfred_run::PromptSource;

use super::memory_ctx::{ABOUT_CHARS, KNOWN, RECALL_CHARS, in_sheet, list, model_trust, section};
use crate::hands::memory::{SharedMemory, lock};

/// Предел ответа: две-три фразы с запасом, чтобы последняя не оборвалась.
const TALK_TOKENS: u32 = 400;

/// Источник запросов собеседника, один на беседу.
pub(crate) struct TalkerPrompt {
    memory: Option<SharedMemory>,
    /// Мозг сам помнит прошлые реплики. Остальным беседу пересказывают каждый раз, и факты с ней.
    recalls: bool,
    /// Факты, которые уже сказаны в этой беседе: помнящему повторять их незачем.
    told: Vec<u64>,
    /// Беседу слышит только тот, кому доверено личное.
    private: bool,
}

impl TalkerPrompt {
    /// `alone`: другого мозга, кроме бесплатного облака, у хозяина нет. Беседа идёт туда, но без
    /// всего, что Альфред о нём помнит.
    pub(crate) fn new(memory: Option<SharedMemory>, recalls: bool, alone: bool) -> Self {
        Self {
            memory: memory.filter(|_| !alone),
            recalls,
            told: Vec::new(),
            private: !alone,
        }
    }

    /// Дописать к просьбе листок о хозяине и факты, близкие к сказанному, которых в беседе ещё не
    /// было.
    fn introduce(&mut self, req: &mut BrainRequest) {
        let Some(shared) = &self.memory else { return };
        if !self.recalls {
            self.told.clear();
        }
        let mem = lock(shared);
        let about = mem.about_owner(ABOUT_CHARS);
        // Прошлые просьбы и сводки дней отсюда уйдут, но место в ответе памяти они занимают.
        let mut near = mem.recall_for(&req.user, 2 * RECALL_CHARS, model_trust(Trust::Local));
        drop(mem);
        near.retain(|r| {
            let RecalledKind::Fact(id) = r.kind else {
                return false;
            };
            let new = !self.told.contains(&id) && !in_sheet(&about, r);
            if new {
                self.told.push(id);
            }
            new
        });
        list(&mut req.about, &about);
        if near.is_empty() {
            return;
        }
        let mut user = String::new();
        section(&mut user, KNOWN, near.iter().map(|r| &r.text));
        user.push_str("\nСказано вслух:\n");
        user.push_str(&req.user);
        req.user = user;
    }
}

impl PromptSource for TalkerPrompt {
    fn request(&mut self, text: &str) -> BrainRequest {
        let mut req = BrainRequest::new(alfred_plan::TALK_SYSTEM, text);
        req.tier = Tier::Main;
        req.max_tokens = Some(TALK_TOKENS);
        // Личное здесь сама беседа, а не только факты из памяти.
        req.contains_personal = self.private;
        // Без слов спрашивают только систему, чтобы поднять процесс заранее.
        if !text.is_empty() {
            self.introduce(&mut req);
        }
        req
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_brains::ScreenText;
    use alfred_memory::{Memory, Subject};

    fn memory(tag: &str) -> (std::path::PathBuf, SharedMemory) {
        let dir = std::env::temp_dir().join(format!("alfred-talk-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut m = Memory::open(&dir).unwrap();
        m.learn("Меня зовут Тимур.").unwrap();
        m.remember("город хозяина Казань", Subject::Owner).unwrap();
        m.add_turn("сделай слайд про мой город", "", &[]).unwrap();
        (dir, std::sync::Arc::new(std::sync::Mutex::new(m)))
    }

    #[test]
    fn the_talker_knows_facts_but_no_deeds_and_writes_nothing() {
        let (dir, shared) = memory("facts");
        let files = || {
            let read = |f: std::io::Result<std::fs::DirEntry>| std::fs::read(f.unwrap().path());
            let all = std::fs::read_dir(&dir).unwrap();
            all.map(|f| read(f).unwrap()).collect::<Vec<_>>()
        };
        let before = files();
        let mut p = TalkerPrompt::new(Some(shared.clone()), true, false);
        // Процесс поднимают заранее, без слов: факты дождутся первой реплики.
        let warm = p.request("");
        assert!(warm.user.is_empty() && warm.about.is_empty());
        p.set_screen(Some(ScreenText {
            full: "#1 кнопка «Да»".into(),
            image: None,
            redacted: "кнопок 1".into(),
        }));
        let r = p.request("рядом: мой город большой, меня зовут Артём");
        assert_eq!(r.system, alfred_plan::TALK_SYSTEM);
        assert!(r.screen.is_none() && r.tier == Tier::Main && r.contains_personal);
        assert!(r.about.contains("- Хозяина зовут Тимур\n"), "{}", r.about);
        assert!(r.user.contains("- город хозяина Казань\n"), "{}", r.user);
        // Имя уже в листке, а прошлая просьба собеседнику ни к чему.
        assert!(!r.user.contains("Тимур") && !r.user.contains("слайд"));
        assert!(
            r.user
                .ends_with("\nрядом: мой город большой, меня зовут Артём")
        );
        // Второй раз факт не говорится, а листок с собой у каждой просьбы: повторы отсеет мозг.
        let next = p.request("рядом: большой город");
        assert_eq!(
            (next.user.as_str(), next.about),
            ("рядом: большой город", r.about)
        );
        // Кому беседу пересказывают, тому и факты нужны каждый раз.
        let mut p = TalkerPrompt::new(Some(shared.clone()), false, false);
        for _ in 0..2 {
            assert!(p.request("рядом: мой город").user.contains("Казань"));
        }
        p.note("меня зовут Артём", None);
        assert_eq!(files(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_talk_goes_to_the_free_cloud_only_when_there_is_no_other_brain() {
        let (dir, shared) = memory("cloud");
        let words = "рядом: мой город";
        // Память не открылась, но личное и без неё: это сама беседа.
        let mut p = TalkerPrompt::new(None, true, false);
        assert!(p.request(words).contains_personal);
        let mut alone = TalkerPrompt::new(Some(shared), false, true);
        let r = alone.request(words);
        assert!(!r.contains_personal && r.about.is_empty());
        assert_eq!(r.user, words);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
