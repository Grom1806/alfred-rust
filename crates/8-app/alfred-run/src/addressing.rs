//! Кому сказано: обращение к Альфреду или телевизор, разговор рядом, его собственный голос.
//!
//! Без правила слух берёт всё. В живом голосе оно включено (`ALFRED_ADDRESSING=0` выключает):
//! - команда принимается, если в ней есть имя (узнаётся с запасом: «алфред», «альфрет», «alfred»)
//!   или если идёт окно разговора (≈10 с после ответа и после принятой команды);
//! - пока Альфред говорит или думает, чужая речь его не перебивает: нужно имя. Две секунды после просьбы
//!   хозяин может поправить её или договорить и так: «нет, лучше блокнот», «и напиши привет»;
//! - «не слушай» усыпляет, дальше принимается только фраза с именем («Альфред, слушай»);
//! - идёт беседа: фраза без имени это реплика собеседнику, рукам она не достаётся никогда;
//! - «стоп» срабатывает всегда и без имени (это решает `listen::is_stop`, до этого правила).
//!
//! Время считается по отсчётам звука, не по часам: замер без микрофона идёт быстрее реального.

/// Отсчётов звука в миллисекунде (16 кГц).
pub(crate) const PER_MS: u64 = 16;
/// Сколько звучит одна буква ответа, мс (грубая оценка длины реплики, с запасом).
const MS_PER_CHAR: u64 = 75;
/// Сколько фраз подряд без имени можно принять по окну разговора; потом нужно имя.
const MAX_NAMELESS: u8 = 3;
/// Предел фраз без имени вышел посреди разговора: молча оглохнуть нельзя.
const NAME_ME: &str = "Если это мне, назовите меня по имени.";

/// «Да» прозвучало поверх нашего голоса. Слова «да» здесь нет нарочно: его вернули бы колонки.
pub(crate) const ANSWER_AGAIN: &str = "Не расслышал ответ. Повторите, пожалуйста.";

/// Столько букв и меньше во всей фразе это обрывок чужой речи, если её никто не звал.
const SCRAP_LETTERS: usize = 3;
/// Короткие слова, которые и в одиночку что-то просят или отвечают.
const SHORT_WORDS: &[&str] = &[
    "да", "нет", "не", "ага", "угу", "ок", "кто", "что", "где", "как", "чем", "еще", "все", "так",
    "сон",
];

/// Настройки правила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddressingConfig {
    /// Окно разговора после ответа, мс.
    pub window_ms: u32,
}

impl Default for AddressingConfig {
    fn default() -> Self {
        Self { window_ms: 10_000 }
    }
}

/// Решение о фразе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phrase {
    Undecided,
    /// Наша по окну разговора: могла быть и чужая.
    Accepted,
    /// Реплика беседы: имени в ней пока нет.
    Talk,
    /// Позвали по имени: точно нам.
    Named,
    /// Позвали клавишей: точно нам, имени в словах нет.
    Called,
}

/// Как сейчас слушает Альфред.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Awake,
    /// «Не слушай»: слышно только имя.
    Asleep,
    /// С ним беседуют.
    Talk,
}

/// Итог проверки текста фразы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Check {
    /// Не нам: выбросить.
    Rejected,
    /// Нам, решено уже раньше.
    Accepted,
    /// Нам, это стало ясно сейчас (услышали имя или поправку).
    Newly,
    /// Хозяин договаривает просьбу поверх нашего ответа: слушаем, но себя не обрываем.
    GoesOn,
    /// Реплика беседы: собеседнику, а не рукам.
    Talk,
}

/// Что сказал хозяин про слух.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listen {
    Sleep,
    Wake,
}

/// Звучал ли наш голос, пока шла фраза.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Silence,
    /// Это мог быть он сам, из колонок.
    OwnVoice,
}

/// Состояние правила.
#[derive(Debug)]
pub(crate) struct Gate {
    cfg: Option<AddressingConfig>,
    mode: Mode,
    window_until: u64,
    /// До какой позиции, по оценке, звучит наш голос.
    speaking_until: u64,
    /// Где начали произносить последний кусок речи.
    spoke_at: u64,
    /// Конец окна по оценке длины речи: действует, пока плеер не назвал настоящий конец.
    guess_until: u64,
    /// Альфред задал вопрос «да или нет» и ждёт ответа.
    question: bool,
    phrase: Phrase,
    over: Over,
    /// Где фраза началась.
    phrase_at: u64,
    /// Принятых по окну фраз подряд без имени.
    nameless: u8,
    /// Фразу не пустил только предел [`MAX_NAMELESS`]: окно разговора ещё открыто.
    capped: bool,
    ack: Option<&'static str>,
    /// До какой позиции действует нажатая клавиша вызова.
    called_until: u64,
    /// Начатое до этой позиции продолжает только что принятую просьбу.
    follow_until: u64,
    /// Фраза начата сразу после просьбы, но поверх нашего ответа: чья она, скажут слова.
    resumes: bool,
}

impl Gate {
    pub(crate) const fn off() -> Self {
        Self {
            cfg: None,
            mode: Mode::Awake,
            window_until: 0,
            speaking_until: 0,
            spoke_at: 0,
            guess_until: 0,
            question: false,
            phrase: Phrase::Undecided,
            over: Over::Silence,
            phrase_at: 0,
            nameless: 0,
            capped: false,
            ack: None,
            called_until: 0,
            follow_until: 0,
            resumes: false,
        }
    }

    pub(crate) fn enable(&mut self, cfg: AddressingConfig) {
        self.cfg = Some(cfg);
    }

    /// Действует ли правило. В беседе и во сне имя нужно, даже если в остальное время оно выключено.
    pub(crate) const fn on(&self) -> bool {
        self.cfg.is_some() || !matches!(self.mode, Mode::Awake)
    }

    pub(crate) const fn asleep(&self) -> bool {
        matches!(self.mode, Mode::Asleep)
    }

    /// Идёт ли беседа.
    pub(crate) const fn talking(&self) -> bool {
        matches!(self.mode, Mode::Talk)
    }

    /// Беседа началась или кончилась. Спящий слух в неё не вступает.
    pub(crate) fn talk(&mut self, on: bool) {
        match (on, self.mode) {
            (true, Mode::Awake) => {
                self.mode = Mode::Talk;
                self.capped = false;
                // Фраза, начатая до беседы, кончится уже в ней.
                if matches!(self.phrase, Phrase::Undecided | Phrase::Accepted) {
                    self.phrase = Phrase::Talk;
                }
            }
            (false, Mode::Talk) => {
                self.mode = Mode::Awake;
                if self.phrase == Phrase::Talk {
                    self.phrase = Phrase::Undecided;
                }
                // Хозяин ещё договаривает своё, а слушают уже руки: окно разговора ждёт имени.
                self.nameless = MAX_NAMELESS + 1;
            }
            _ => {}
        }
    }

    /// Ждёт ли Альфред «да» или «нет» на свой вопрос.
    pub(crate) fn expect_answer(&mut self, on: bool) {
        self.question = on;
    }

    /// Хозяин нажал клавишу вызова: это то же, что имя. Просыпаемся, следующая фраза наша, даже
    /// если наш голос ещё не дозвучал; уже начатая тоже.
    pub(crate) fn call(&mut self, pos: u64) {
        if self.asleep() {
            self.mode = Mode::Awake;
        }
        self.nameless = 0;
        self.phrase = Phrase::Called;
        self.called_until = pos + self.window();
        self.extend(pos);
    }

    /// Окно разговора в отсчётах. Считается и при выключенном правиле: беседа его включает.
    fn window(&self) -> u64 {
        u64::from(self.cfg.unwrap_or_default().window_ms) * PER_MS
    }

    /// Наш голос ещё звучит (по оценке).
    pub(crate) const fn is_speaking(&self, pos: u64) -> bool {
        pos < self.speaking_until
    }

    /// Звучал ли наш голос, смолкший (или смолкнущий, по оценке) в `ended`, уже после начала
    /// этой фразы. Без `ended` судит одна оценка.
    pub(crate) fn spoken_over(&self, ended: Option<u64>) -> bool {
        self.phrase_at < ended.unwrap_or(self.speaking_until)
    }

    /// Голос заглушили.
    pub(crate) fn silenced(&mut self) {
        self.speaking_until = 0;
    }

    /// Мы произносим `chars` букв: голос звучит дольше, окно разговора откроется после него.
    pub(crate) fn speaks(&mut self, pos: u64, chars: usize) {
        self.speaking_until = self.speaking_until.max(pos) + chars as u64 * MS_PER_CHAR * PER_MS;
        self.spoke_at = pos;
        self.guess_until = self.speaking_until + self.window();
    }

    /// Плеер назвал позицию, где голос смолк: окно считается от неё, оценка больше не нужна.
    /// Конец раньше последнего куска речи относится к прошлому звуку и оценку не отменяет.
    pub(crate) fn fell_silent(&mut self, ended: u64) {
        if ended >= self.spoke_at {
            self.guess_until = 0;
        }
        self.extend(ended);
    }

    /// Окно разговора открыто в позиции `pos`.
    pub(crate) const fn in_window(&self, pos: u64) -> bool {
        pos < self.window_until || pos < self.guess_until
    }

    /// Идёт фраза: `begins` она или продолжается, и звучит ли сейчас наш голос.
    pub(crate) fn hears_over(&mut self, begins: bool, own: bool) {
        if own {
            self.over = Over::OwnVoice;
        } else if begins {
            self.over = Over::Silence;
        }
    }

    /// «Да» без имени, сказанное поверх нашего голоса. Согласием его считать нельзя: вопрос сам
    /// кончается словом «да», и слух мог взять его из колонок.
    pub(crate) fn is_doubtful_yes(&self, text: &str) -> bool {
        self.question
            && self.over == Over::OwnVoice
            && alfred_turn::is_yes(text)
            && !mentions_name(text)
    }

    /// Ждёт ли Альфред ответа на вопрос.
    pub(crate) const fn has_question(&self) -> bool {
        self.question
    }

    /// Одно «да» или «нет» на наш вопрос: имя не нужно и в счёт не идёт.
    pub(crate) fn is_answer(&self, text: &str, pos: u64) -> bool {
        self.question
            && !self.asleep()
            && self.in_window(pos)
            && alfred_turn::is_consent_answer(text)
    }

    /// Новая фраза началась в позиции `pos`; `busy` — мы говорим или ход идёт. Истина: уже
    /// ясно, что она нам. В беседе окно разговора не значит ничего: без имени это реплика.
    pub(crate) fn start_phrase(&mut self, pos: u64, busy: bool) -> bool {
        let called = pos < std::mem::take(&mut self.called_until);
        let in_window = self.mode == Mode::Awake && !busy && self.in_window(pos);
        let open = in_window && self.nameless < MAX_NAMELESS;
        self.capped = in_window && !open && !called;
        self.phrase_at = pos;
        // Ролик под ответ продолжал бы сам себя без конца: предел на фразы без имени и здесь тот же.
        let few = self.nameless < MAX_NAMELESS;
        self.resumes = self.mode == Mode::Awake && busy && few && self.follows(pos);
        self.phrase = if called {
            Phrase::Called
        } else if open {
            Phrase::Accepted
        } else if self.talking() && !busy {
            Phrase::Talk
        } else {
            Phrase::Undecided
        };
        self.phrase != Phrase::Undecided
    }

    /// Проверить текст (частичный или итог) текущей фразы.
    pub(crate) fn check(&mut self, text: &str) -> Check {
        match self.phrase {
            Phrase::Accepted | Phrase::Named | Phrase::Called => Check::Accepted,
            Phrase::Undecided | Phrase::Talk if mentions_name(text) => {
                self.phrase = Phrase::Named;
                Check::Newly
            }
            Phrase::Talk => Check::Talk,
            Phrase::Undecided => Check::Rejected,
        }
    }

    /// Хозяин поправляет или договаривает только что сказанное, а мы уже отвечаем: имя ему не нужно.
    /// `ours`: что мы говорим сами, колонки могут вернуть это в микрофон.
    pub(crate) fn resumed(&mut self, text: &str, ours: &str) -> Option<Check> {
        if !self.resumes || self.phrase != Phrase::Undecided || crate::ring::is_echo(text, ours) {
            return None;
        }
        let check = if alfred_intent::correction(text).is_some() || alfred_intent::takes_back(text)
        {
            Check::Newly
        } else if alfred_intent::goes_on(text) {
            Check::GoesOn
        } else {
            return None;
        };
        self.phrase = Phrase::Accepted;
        Some(check)
    }

    /// Имя послышалось только в догадке, в итоге беседы его нет: рукам такая фраза не достаётся.
    pub(crate) fn lost_name(&mut self, text: &str) -> bool {
        let lost = self.talking() && self.phrase == Phrase::Named && !mentions_name(text);
        if lost {
            self.phrase = Phrase::Talk;
        }
        lost
    }

    /// Фраза отклонена целиком. Если дело только в пределе фраз без имени, хозяин услышит об
    /// этом один раз: дальше молчим, иначе Альфред спорил бы с телевизором.
    pub(crate) fn rejected_final(&mut self) {
        if std::mem::take(&mut self.capped) && self.nameless == MAX_NAMELESS {
            self.nameless += 1;
            self.ack = Some(NAME_ME);
        }
    }

    /// Окно разговора открыто ещё `window_ms` после `pos`.
    pub(crate) fn extend(&mut self, pos: u64) {
        self.window_until = self.window_until.max(pos + self.window());
    }

    /// Фраза принята целиком: с именем счёт без имени обнуляется, без имени растёт.
    pub(crate) fn accepted_final(&mut self, text: &str) {
        if mentions_name(text) {
            self.phrase = Phrase::Named;
            self.nameless = 0;
        } else {
            self.nameless = self.nameless.saturating_add(1);
        }
    }

    /// Просьба принята целиком: договорить её можно ещё две секунды, даже если мозг уже думает.
    pub(crate) fn may_go_on(&mut self, pos: u64) {
        self.follow_until = pos + 2_000 * PER_MS;
    }

    /// Фраза, начатая здесь, продолжает прошлую просьбу.
    pub(crate) const fn follows(&self, pos: u64) -> bool {
        pos < self.follow_until
    }

    /// Код понял фразу и сделал дело: разговор живой, счёт фраз без имени начинается заново.
    pub(crate) fn understood(&mut self) {
        self.nameless = 0;
    }

    /// Фразу точно сказали нам. Без правила «кому сказано» нам сказано всё.
    pub(crate) fn surely_ours(&self) -> bool {
        self.cfg.is_none() || matches!(self.phrase, Phrase::Named | Phrase::Called)
    }

    /// Обрывок («э», «и в»), пойманный окном разговора: просьбы в нём нет, а мозг искал бы её.
    pub(crate) fn is_scrap(&self, text: &str) -> bool {
        self.phrase == Phrase::Accepted && !self.question && is_scrap(text)
    }

    pub(crate) fn set_asleep(&mut self, asleep: bool, ack: Option<&'static str>) {
        self.mode = if asleep { Mode::Asleep } else { Mode::Awake };
        self.nameless = 0;
        self.ack = ack;
    }

    pub(crate) fn take_ack(&mut self) -> Option<&'static str> {
        self.ack.take()
    }
}

/// Есть ли в тексте обращение по имени (с запасом на нечёткую речь).
pub(crate) fn mentions_name(text: &str) -> bool {
    words(text).any(|w| alfred_turn::is_own_name(&w))
}

/// Две-три русские буквы без значимого слова. Цифры и латиница («5», «esc») что-то значат.
fn is_scrap(text: &str) -> bool {
    let mut letters = 0;
    for w in words(text) {
        if SHORT_WORDS.contains(&w.as_str()) || !w.chars().all(|c| matches!(c, 'а'..='я')) {
            return false;
        }
        letters += w.chars().count();
    }
    letters <= SCRAP_LETTERS
}

/// Текст без слов-обращений, в нижнем регистре.
pub(crate) fn without_name(text: &str) -> String {
    let mut out = String::new();
    for w in words(text).filter(|w| !alfred_turn::is_own_name(w)) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&w);
    }
    out
}

/// «Не слушай» и «слушай» (имя вокруг не мешает). Прочее — обычная фраза.
pub(crate) fn listen_command(text: &str) -> Option<Listen> {
    match without_name(text).as_str() {
        "не слушай" | "не слушай меня" | "хватит слушать" | "перестань слушать" | "помолчи" => {
            Some(Listen::Sleep)
        }
        "слушай" | "слушай меня" | "проснись" | "я тут" | "ты тут" | "" => {
            Some(Listen::Wake)
        }
        _ => None,
    }
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.chars()
                .flat_map(char::to_lowercase)
                .map(|c| if c == 'ё' { 'е' } else { c })
                .collect()
        })
}

#[cfg(test)]
mod tests;
