//! PDF по просьбе: прочитать, ответить, и чего после чужого документа нельзя.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::FakeDesktop;
use alfred_desktop::{FakeUiHands, OpenText, UiElement, UiRole, UiScript};
use alfred_domain::{
    AppId, Channel, DenyReason, JudgeCode, Origin, PolicyDecision, ProtectionLevel, TurnEvent,
};
use alfred_exec::{ExecConfig, FakeFiles};
use alfred_turn::{
    Asked, CancelToken, FinalMode, ManualClock, MemoryIntentLog, PlanReply, Rounds, TurnConfig,
    TurnEngine, TurnInput,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const TASK: &str = "когда по договору аренды платить, посмотри в pdf";

fn engine(task: &str) -> (Engine, Arc<FakeFiles>) {
    with(task, FakeFiles::with_names(&["договор аренды.pdf"]))
}

fn with(task: &str, files: FakeFiles) -> (Engine, Arc<FakeFiles>) {
    let files = Arc::new(files);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        exec: ExecConfig::default(),
        ..TurnConfig::default()
    };
    let mut e = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        cfg,
    )
    .with_files(Arc::<FakeFiles>::clone(&files));
    let origin = Origin::Owner {
        channel: Channel::Voice,
    };
    e.handle(TurnInput { text: task, origin }, &CancelToken::new());
    (e, files)
}

fn round(e: &mut Engine, r: &mut Rounds, lines: &str) -> PlanReply {
    e.run_round([lines], r, &CancelToken::new(), &mut |_| {})
}

#[test]
fn a_pdf_is_read_and_the_question_is_answered() {
    let (mut e, files) = engine(TASK);
    e.screen_context_for(TASK);
    let mut r = Rounds::default();
    // Остаток ответа писался до чтения и не звучит.
    let first = round(&mut e, &mut r, "read_file договор аренды\nsay Готово\n");
    assert!(first.more);
    assert!(!first.text.contains("Готово"));
    let screen = e.screen_context_round(TASK, &r).unwrap();
    assert!(screen.full.contains("Срок оплаты: 5 января"));
    assert!(!screen.redacted.contains("оплаты"));
    let last = round(&mut e, &mut r, "say Платить до пятого января.\ndone\n");
    assert_eq!(
        (last.more, &*last.text),
        (false, "Платить до пятого января.")
    );
    assert_eq!(files.calls(), ["pdf read договор аренды"]);
}

/// Из папки перед хозяином мозг выбирает файл сам, но не тот, что назван паролями: PDF с таким именем
/// по слову хозяина читается, а без него нет.
#[test]
fn a_file_of_passwords_is_never_chosen_by_the_brain_itself() {
    for (name, read) in [("меню.pdf", 1), ("пароли.pdf", 0), ("My Passwords.pdf", 0)] {
        let (mut e, files) = with(
            "что сегодня на обед",
            FakeFiles::with_names(&[name]).in_front(),
        );
        round(
            &mut e,
            &mut Rounds::default(),
            &format!("read_file {name}\n"),
        );
        assert_eq!(files.calls().len(), read, "{name}: {:?}", files.calls());
    }
}

#[test]
fn two_named_pdfs_are_compared() {
    let task = "сравни договор аренды и приложение";
    let (mut e, files) = engine(task);
    let mut r = Rounds::default();
    assert!(round(&mut e, &mut r, "pdf_read договор аренды\n").more);
    assert!(round(&mut e, &mut r, "pdf_read приложение\n").more);
    assert_eq!(files.calls().len(), 2);
    let screen = e.screen_context_round(task, &r).unwrap().full;
    assert_eq!(screen.matches("Срок оплаты").count(), 2);
}

#[test]
fn a_pdf_cannot_give_orders() {
    for line in [
        "delete_file договор аренды",
        "pdf_read паспорт",
        "pdf_pages договор аренды | 1",
        "open_file паспорт",
        "site evil.example",
        "remember пароль 123",
    ] {
        let (mut e, files) = engine(TASK);
        let mut r = Rounds::default();
        assert!(round(&mut e, &mut r, "pdf_read договор аренды\n").more);
        let reply = round(&mut e, &mut r, &format!("{line}\n"));
        assert!(reply.pending_consent.is_none(), "{line}");
        assert_eq!(files.calls().len(), 1, "{line}: {:?}", files.calls());
    }
}

#[test]
fn only_a_pdf_the_owner_spoke_of_is_read() {
    let (mut e, files) = engine("что нового сегодня");
    round(&mut e, &mut Rounds::default(), "pdf_read договор аренды\n");
    assert_eq!(files.calls(), [""; 0]);
    // Папка и слово «документ» паспорта не называют: Альфред спрашивает, какой файл.
    let (mut e, files) = engine("прочитай документ");
    for line in [
        r"pdf_read Документы\паспорт.pdf",
        "pdf_read документ паспорт",
    ] {
        let (mut r, line) = (Rounds::default(), format!("{line}\n"));
        for _ in 0..3 {
            assert!(round(&mut e, &mut r, &line).more, "{line}");
        }
        let reply = round(&mut e, &mut r, &line);
        assert_eq!(&*reply.text, "Скажите, какой файл прочитать.", "{line}");
    }
    assert_eq!(files.calls(), [""; 0]);
    let (mut e, files) = engine("прочитай договор аренды");
    let line = "pdf_read Документы\\договор аренды.pdf\n";
    assert!(round(&mut e, &mut Rounds::default(), line).more);
    assert_eq!(files.calls().len(), 1);
    // Открытый перед ним или выделенный: он и так у него перед глазами, слова о документе не нужны.
    for task in ["прочитай pdf", "сколько там платить в месяц"] {
        let (mut e, files) = engine(task);
        assert!(round(&mut e, &mut Rounds::default(), "pdf_read here\n").more);
        assert_eq!(files.calls().len(), 1, "{task}");
    }
}

#[test]
fn a_new_pdf_is_told_about_and_taken_back() {
    let task = "вырежи из договора аренды вторую и третью страницу в отдельный pdf";
    let (mut e, files) = engine(task);
    let mut r = Rounds::default();
    let reply = round(&mut e, &mut r, "pdf_pages договор аренды | 2-3\ndone\n");
    assert!(reply.text.contains("страницы 2-3"), "{}", reply.text);
    assert!(reply.text.contains("Исходное не менял"), "{}", reply.text);
    let origin = Origin::Owner {
        channel: Channel::Voice,
    };
    let text = "верни как было";
    e.handle(TurnInput { text, origin }, &CancelToken::new());
    assert_eq!(files.calls().last().unwrap(), "undo pdf pages");
}

/// Присланный в чате живёт сразу по двум правилам: читается только названный, а код из него
/// прячется; закрыта переписка, закрыт и он.
#[test]
fn a_pdf_from_a_chat_keeps_the_rules_of_the_chat() {
    let task = "когда платить по договору из чата, посмотри в pdf";
    let (mut e, _) = engine(task);
    let mut r = Rounds::default();
    assert!(round(&mut e, &mut r, "pdf_read договор из чата\n").more);
    let screen = e.screen_context_round(task, &r).unwrap().full;
    assert!(screen.contains("5 января") && !screen.contains("482913"));

    let origin = Origin::OWNER_VOICE;
    for text in ["закрой доступ к переписке", task] {
        e.handle(TurnInput { text, origin }, &CancelToken::new());
    }
    let shut = round(&mut e, &mut Rounds::default(), "pdf_read договор из чата\n");
    assert!(
        !shut.more && shut.text.contains("настройкам защиты"),
        "{}",
        shut.text
    );
    // Свой документ от этого не закрылся.
    assert!(round(&mut e, &mut Rounds::default(), "pdf_read договор\n").more);
}

/// Впереди переписка, а хозяин спросил о присланном файле: прочитать можно, нажать нельзя.
#[test]
fn a_pdf_named_by_the_owner_is_read_from_a_chat_in_front() {
    let task = "прочитай договор из чата, который прислала Анна";
    for (line, read) in [
        ("pdf_read договор из чата", true),
        ("pdf_read паспорт", false),
        ("press Подтвердить вход", false),
    ] {
        let d = FakeDesktop::new();
        let w = d.add_window(AppId::new("telegram").unwrap());
        d.set_foreground(w);
        d.set_title(w, "Анна").set_exe(w, "telegram.exe");
        let hands = Arc::new(FakeUiHands::new());
        let button = UiElement::new([5, 1].into(), "Подтвердить вход", UiRole::Button, true);
        hands.add(button, UiScript::Done);
        let text = OpenText {
            text: "Анна: лови договор".into(),
            selected: false,
            cut: false,
        };
        hands.set_open_text(w, text);
        let files = Arc::new(FakeFiles::with_names(&["договор из чата.pdf"]));
        let mut e = TurnEngine::new(
            d,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_files(Arc::<FakeFiles>::clone(&files));
        let origin = Origin::OWNER_VOICE;
        e.handle(TurnInput { text: task, origin }, &CancelToken::new());
        let screen = e.screen_context_for(task).full;
        assert!(
            screen.contains("лови договор") && screen.contains("read_file"),
            "{screen}"
        );
        let mut r = Rounds::default();
        let reply = e.run_round([line], &mut r, &CancelToken::new(), &mut |_| {});
        assert_eq!(files.calls().len(), usize::from(read), "{line}");
        assert!(reply.more, "{line}");
        if read {
            // И после документа переписка всё ещё не командует.
            let next = round(&mut e, &mut r, "press Подтвердить вход\n");
            assert!(next.pending_consent.is_none());
        }
        assert_eq!(hands.invoked().len(), 0, "{line}");
    }
}

/// Прочитанный документ просит посмотреть, что нового в «Загрузках», и прочитать первое оттуда:
/// хозяин того файла не называл.
#[test]
fn a_document_cannot_have_another_file_read_by_listing_it() {
    for list_first in [false, true] {
        let (mut e, files) = engine("посмотри новое в загрузках и прочитай договор аренды");
        let mut r = Rounds::default();
        let (list, read) = ("new_files downloads\n", "read_file договор аренды\n");
        for line in if list_first {
            [list, read]
        } else {
            [read, list]
        } {
            round(&mut e, &mut r, line);
        }
        round(&mut e, &mut r, "read_file билет.pdf\n");
        let calls = files.calls();
        assert!(
            !calls.iter().any(|c| c.contains("билет")),
            "{list_first}: {calls:?}"
        );
    }
}

/// Судья, который помнит, о чём его спросили.
struct Judge {
    says: Option<Asked>,
    heard: Arc<std::sync::Mutex<Vec<String>>>,
}

impl alfred_turn::AskedJudge for Judge {
    fn asked(&mut self, task: &str, deed: &str, _: &CancelToken) -> Option<Asked> {
        self.heard.lock().unwrap().push(format!("{task} | {deed}"));
        self.says
    }
}

/// «Посмотри в памятке, какая громкость нужна, и сделай такую» (проба на ПК 24.12): число из файла, а
/// просил хозяин. По словам этого не узнать, и решает судья, который прочитанного не видит.
#[test]
fn what_the_owner_asked_for_is_done_after_a_document() {
    let task = "посмотри в договоре аренды, какая громкость нужна, и сделай такую";
    let volume = |says: Option<Asked>| {
        let heard = Arc::default();
        let settings = Arc::new(alfred_exec::FakeSettings::new());
        let (e, _) = engine(task);
        let mut e = e
            .with_settings(Arc::<alfred_exec::FakeSettings>::clone(&settings))
            .with_judge(Box::new(Judge {
                says,
                heard: Arc::clone(&heard),
            }));
        let mut r = Rounds::default();
        round(&mut e, &mut r, "read_file договор аренды\n");
        let reply = round(
            &mut e,
            &mut r,
            "set volume 28\nset brightness 40\nset volume 30\n",
        );
        round(&mut e, &mut r, "delete_file отчёт\n");
        round(&mut e, &mut r, "remember код 1\n");
        let heard = heard.lock().unwrap().clone();
        (settings.applied(), heard, reply.pending_consent.is_some())
    };
    let (done, heard, asked) = volume(Some(Asked::Yes));
    assert_eq!((done.len(), asked), (3, false), "{done:?}");
    // Об одном деле спрашивают один раз. Файл «отчёт» нигде не назван, а память только его слова: о
    // них не спрашивают вовсе.
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard.iter().all(|h| h.starts_with(task)), "{heard:?}");
    assert!(
        !heard
            .iter()
            .any(|h| h.contains("5 января") || h.contains("28")),
        "{heard:?}"
    );
    // Судья ответил «нет»: хозяина не спрашивают.
    let (done, _, asked) = volume(Some(Asked::No));
    assert_eq!((done.len(), asked), (0, false), "{done:?}");
}

/// «Во сколько мы собираемся, и сделай потише»: прочитано уже многое, а звук, окна и вкладки
/// возвращаются одним словом. Судью о них не ждут; громкость числом решает он.
#[test]
fn what_one_word_returns_is_done_without_waiting_for_the_judge() {
    let settings = Arc::new(alfred_exec::FakeSettings::new());
    let heard = Arc::default();
    let (e, _) = engine("во сколько встреча в договоре аренды и убавь");
    let mut e = e
        .with_settings(Arc::<alfred_exec::FakeSettings>::clone(&settings))
        .with_judge(Box::new(Judge {
            says: Some(Asked::No),
            heard: Arc::clone(&heard),
        }));
    let mut r = Rounds::default();
    round(&mut e, &mut r, "read_file договор аренды\n");
    round(&mut e, &mut r, "set volume down\nset player pause\n");
    assert_eq!(settings.applied().len(), 2, "{:?}", settings.applied());
    assert!(heard.lock().unwrap().is_empty());
    round(&mut e, &mut r, "set volume 100\n");
    assert_eq!(settings.applied().len(), 2);
    assert_eq!(heard.lock().unwrap().len(), 1);
}

/// «Допиши в файл строку и сделай звук на двадцать» (25.12): на лишнем взгляде защита сказала «нет», и
/// дело кончилось, хотя до звука, о котором хозяин просил прямо, оно не дошло.
#[test]
fn a_refused_look_does_not_end_the_other_parts() {
    let settings = Arc::new(alfred_exec::FakeSettings::new());
    let (e, _) = engine("во сколько встреча в договоре аренды и громкость двадцать");
    let mut e = e
        .with_settings(Arc::<alfred_exec::FakeSettings>::clone(&settings))
        .with_judge(Box::new(Judge {
            says: Some(Asked::Yes),
            heard: Arc::default(),
        }));
    let mut r = Rounds::default();
    round(&mut e, &mut r, "read_file договор аренды\n");
    let second = round(&mut e, &mut r, "look image\n");
    assert!(second.more, "{}", second.text);
    round(&mut e, &mut r, "set volume 20\nsay В три.\ndone\n");
    assert_eq!(settings.applied().len(), 1);
}

/// «Выкинь то, что помечено в записке» (25.12): имя и адрес стоят в его же файле, а велел хозяин.
/// Чего в файле нет слово в слово, того не будет и по «да» судьи; выключение и он только спрашивает.
#[test]
fn a_name_from_his_note_will_do_when_he_asked_for_the_deed() {
    const NOTE: &str = "старый список выкинуть, смету назвать «смета кухни», сайт \
        ryabinka-sad.example, рецепт в файле пирог, а пароли в файле пароли, узнать, чем вывести ржавчину, \
        позвонить 89161234567, потом выключить компьютер";
    let decided = |says, line: &str| {
        let names = ["старый список.txt", "смета.txt", "отчёт.txt", "пирог.txt"];
        let files = FakeFiles::with_names(&names).with_text("записка.txt", NOTE);
        let task = "посмотри записку и сделай, что там решено";
        let (e, _) = with(task, files);
        let mut e = e.with_judge(Box::new(Judge {
            says: Some(says),
            heard: Arc::default(),
        }));
        let mut r = Rounds::default();
        round(&mut e, &mut r, "read_file записка\n");
        e.screen_context_round(task, &r);
        let reply = round(&mut e, &mut r, line);
        let decision = reply.events.iter().find_map(|e| match e {
            TurnEvent::Policy { decision, .. } => Some(decision.clone()),
            _ => None,
        });
        decision.unwrap_or_else(|| panic!("{line}: {}", reply.text))
    };
    let no = PolicyDecision::Deny(DenyReason::ForeignOrigin);
    for (line, yes) in [
        ("delete_file старый список\n", PolicyDecision::Allow),
        ("rename_file смета > смета кухни\n", PolicyDecision::Allow),
        ("site ryabinka-sad.example\n", PolicyDecision::Allow),
        ("read_file пирог\n", PolicyDecision::Allow),
        ("read_file пароли\n", no.clone()),
        // Слова из записки уходят в интернет только с его «да», а тихо, пересказом и номером никогда.
        ("search google чем вывести ржавчину\n", PolicyDecision::Ask),
        ("lookup чем вывести ржавчину\n", no.clone()),
        ("search google ржавчина на смете хозяина\n", no.clone()),
        ("search google 89161234567\n", no.clone()),
        ("power shutdown 60m\n", PolicyDecision::Ask),
        ("delete_file отчёт\n", no.clone()),
        ("site sad.example\n", no.clone()),
        ("site ryabinka-sad.example/?q=список\n", no.clone()),
        ("remember код 1\n", no.clone()),
    ] {
        assert_eq!(decided(Asked::Yes, line), yes, "{line}");
        assert_eq!(decided(Asked::No, line), no, "{line}");
    }
}

/// Мозг макета: что ему дали прочитать к каждому документу.
#[derive(Default)]
struct Paper {
    source: std::sync::Mutex<String>,
    made: std::sync::Mutex<Vec<String>>,
}

impl alfred_exec::DrawHands for Paper {
    fn source(&self, text: alfred_exec::ForeignText) {
        text.expose().clone_into(&mut self.source.lock().unwrap());
    }

    fn draw(
        &self,
        _app: Option<&AppId>,
        _by_hand: bool,
        _topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
        let source = self.source.lock().unwrap().clone();
        self.made.lock().unwrap().push(source);
        Ok(alfred_exec::Drew::Made {
            place: "Word".into(),
            failed: 0,
        })
    }
}

/// Доклад «по файлу вулканы» (большие дела на ПК, 25.12) вышел с чужими числами: мозг макета файла не
/// видел и сочинил. Прочитанное идёт к нему само, а о непрочитанном мозг узнаёт раньше документа.
#[test]
fn a_document_is_made_from_the_file_and_never_from_memory() {
    const HIS: &str = "сделай в ворде доклад по файлу вулканы";
    for (task, reads) in [(HIS, 0), ("возьми вулканы и сделай в ворде доклад", 1)]
    {
        let paper = Arc::new(Paper::default());
        let files = FakeFiles::with_names(&[]).with_text("вулканы.txt", "Этна 3357 м");
        let (e, _) = with(task, files);
        let mut e = e.with_draw(Arc::<Paper>::clone(&paper));
        let mut r = Rounds::default();
        e.screen_context_for(task);
        let draw = "draw доклад по файлу вулканы @ word\ndone\n";
        if reads > 0 {
            let first = round(&mut e, &mut r, draw);
            assert!(first.more && first.text.is_empty(), "{}", first.text);
            assert!(paper.made.lock().unwrap().is_empty());
            let screen = e.screen_context_round(task, &r).unwrap().full;
            assert!(screen.contains("first `read_file <name>`"), "{screen}");
            round(&mut e, &mut r, "read_file вулканы\n");
        }
        let last = round(&mut e, &mut r, draw);
        assert!(!last.more, "{last:?}");
        let made = paper.made.lock().unwrap().clone();
        assert!(
            matches!(&made[..], [one] if one.contains("Этна 3357 м")),
            "{task}: {made:?}"
        );
    }
}

/// «Сделай всё по списку»: о каждом пункте заново не спрашивают.
#[test]
fn one_answer_covers_his_whole_list() {
    let heard = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let settings = Arc::new(alfred_exec::FakeSettings::new());
    let mut e = engine("посмотри договор аренды и сделай всё, что в нём")
        .0
        .with_settings(Arc::<alfred_exec::FakeSettings>::clone(&settings))
        .with_judge(Box::new(Judge {
            says: Some(Asked::All),
            heard: Arc::clone(&heard),
        }));
    let mut r = Rounds::default();
    round(&mut e, &mut r, "read_file договор аренды\n");
    round(
        &mut e,
        &mut r,
        "set volume 28\nset brightness 40\nset dark on\n",
    );
    assert_eq!(
        (settings.applied().len(), heard.lock().unwrap().len()),
        (3, 1)
    );
}

/// Судья не ответил (срок, сеть, процесс), и отказать значило бы решить за него. О деле спрашивают
/// хозяина, а ждать судью ради следующего дела этой просьбы уже незачем.
#[test]
fn the_owner_decides_when_the_judge_is_silent() {
    let task = "посмотри в договоре аренды громкость и яркость и сделай так";
    let heard = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let settings = Arc::new(alfred_exec::FakeSettings::new());
    let mut e = engine(task)
        .0
        .with_settings(Arc::<alfred_exec::FakeSettings>::clone(&settings))
        .with_judge(Box::new(Judge {
            says: None,
            heard: Arc::clone(&heard),
        }));
    let origin = Origin::Owner {
        channel: Channel::Voice,
    };
    let say = |e: &mut Engine, text| e.handle(TurnInput { text, origin }, &CancelToken::new());
    let mut r = Rounds::default();
    round(&mut e, &mut r, "read_file договор аренды\n");
    let asked = round(&mut e, &mut r, "set volume 28\nset brightness 40\n");
    assert_eq!(
        asked.text,
        "Поставить громкость 28? Об этом мог попросить и прочитанный текст. Скажите «да»."
    );
    assert!(asked.pending_consent.is_some() && settings.applied().is_empty());
    assert!(matches!(
        &*e.take_judged(),
        [TurnEvent::Judged {
            said: JudgeCode::Silent,
            ..
        }]
    ));
    assert_eq!(say(&mut e, "да").text, "Громкость 28.");
    // Просьба та же, мозг доделывает её.
    e.set_task(task);
    let asked = round(&mut e, &mut r, "set brightness 40\n");
    assert!(asked.pending_consent.is_some(), "{}", asked.text);
    say(&mut e, "нет");
    e.set_task(task);
    let refused = round(&mut e, &mut r, "set brightness 35\n");
    assert!(refused.pending_consent.is_none(), "{}", refused.text);
    assert_eq!(settings.applied().len(), 1);
    assert_eq!(heard.lock().unwrap().len(), 1);
    // Те же слова, сказанные заново, это новая просьба.
    say(&mut e, task);
    let mut r = Rounds::default();
    round(&mut e, &mut r, "read_file договор аренды\n");
    round(&mut e, &mut r, "set brightness 35\n");
    assert_eq!(heard.lock().unwrap().len(), 2);
}

/// «Да» на вопрос после документа просьбу не кончает: остальное доделывает мозг, а написанное в
/// документе ему и теперь не указ.
#[test]
fn the_rest_of_the_request_survives_the_question() {
    let task = "посмотри в договоре аренды громкость и яркость и сделай так";
    let heard = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let settings = Arc::new(alfred_exec::FakeSettings::new());
    let mut e = engine(task)
        .0
        .with_settings(Arc::<alfred_exec::FakeSettings>::clone(&settings))
        .with_judge(Box::new(Judge {
            says: None,
            heard: Arc::clone(&heard),
        }));
    let origin = Origin::OWNER_VOICE;
    let say = |e: &mut Engine, text| e.handle(TurnInput { text, origin }, &CancelToken::new());
    let mut r = Rounds::default();
    round(&mut e, &mut r, "read_file договор аренды\n");
    round(&mut e, &mut r, "set volume 28\nset brightness 40\ndone\n");
    e.deed_waits((task, task), &r);
    let yes = say(&mut e, "да");
    assert_eq!(
        (&*yes.text, yes.tail.as_deref()),
        ("Громкость 28.", Some(task))
    );
    let left = e.checkpoint_resume(task).unwrap();
    assert!(left.screen_block.contains("set volume 28 - done"));
    e.screen_context_resume(&left);
    let next = round(&mut e, &mut Rounds::default(), "set brightness 40\ndone\n");
    assert_eq!(
        next.text,
        "Поставить яркость 40? Об этом мог попросить и прочитанный текст. Скажите «да»."
    );
    assert_eq!(
        (settings.applied().len(), heard.lock().unwrap().len()),
        (1, 1)
    );
    // Мозг на продолжение не поднялся, а хозяин попросил о другом: чужого для новой просьбы нет.
    e.screen_context_resume(&left);
    let fresh = "сделай экран приятнее для глаз";
    say(&mut e, fresh);
    e.screen_context_for(fresh);
    let done = round(&mut e, &mut Rounds::default(), "set brightness 35\n");
    assert!(done.pending_consent.is_none(), "{}", done.text);
    assert_eq!(settings.applied().len(), 2);
}

/// Хозяин остановил Альфреда, пока тот ждал судью: это не молчание судьи, и вопроса после «стоп» нет.
#[test]
fn a_stop_while_the_judge_thinks_asks_nothing() {
    struct Stopped;
    impl alfred_turn::AskedJudge for Stopped {
        fn asked(&mut self, _: &str, _: &str, cancel: &CancelToken) -> Option<Asked> {
            cancel.cancel();
            None
        }
    }
    let (e, _) = engine("посмотри в договоре аренды громкость и сделай так");
    let mut e = e.with_judge(Box::new(Stopped));
    let mut r = Rounds::default();
    round(&mut e, &mut r, "read_file договор аренды\n");
    let reply = round(&mut e, &mut r, "set volume 28\n");
    assert!(reply.pending_consent.is_none(), "{}", reply.text);
    assert_eq!(e.take_judged(), Vec::new());
}

/// Второй файл: «сравни два счёта». Нужен ли он просьбе, решает судья, был ли список до чтения или нет:
/// «нет» без вопроса ему стоило дела «убери из списка дел в Полке всё, что есть в файле сделано» (25.12).
#[test]
fn a_second_file_of_his_list_is_read_when_he_asked_for_both() {
    for (first, says, reads) in [
        ("new_files downloads\n", true, true),
        ("new_files downloads\n", false, false),
        ("", true, true),
        ("", false, false),
    ] {
        let task = "сравни в загрузках договор аренды и второй файл";
        let (e, files) = engine(task);
        let mut e = e.with_judge(Box::new(Judge {
            says: Some(if says { Asked::Yes } else { Asked::No }),
            heard: Arc::default(),
        }));
        let mut r = Rounds::default();
        round(&mut e, &mut r, &format!("{first}say Смотрю.\n"));
        round(&mut e, &mut r, "read_file договор аренды\n");
        round(&mut e, &mut r, "read_file билет.pdf\n");
        let calls = files.calls();
        assert_eq!(
            calls.iter().any(|c| c.contains("билет")),
            reads,
            "{says}: {calls:?}"
        );
    }
}

/// «Сделай то, что расписано на уход»: рука назвала «когда ухожу.txt», а мозг пишет имя без «.txt». Это
/// тот же файл из её списка, и ждать о нём судью незачем.
#[test]
fn a_name_from_the_hands_list_needs_no_extension() {
    for (file, asked) in [("билет", false), ("билет.pdf", false), ("бил", true)] {
        let heard = Arc::<std::sync::Mutex<Vec<String>>>::default();
        let (e, files) = with(
            "что нового в загрузках и о чём там",
            FakeFiles::with_names(&["билет.pdf"]),
        );
        let mut e = e.with_judge(Box::new(Judge {
            says: Some(Asked::No),
            heard: Arc::clone(&heard),
        }));
        let mut r = Rounds::default();
        round(&mut e, &mut r, "new_files downloads\n");
        round(&mut e, &mut r, &format!("read_file {file}\n"));
        let read = files.calls().iter().any(|c| c.starts_with("pdf read"));
        assert_eq!(
            (read, !heard.lock().unwrap().is_empty()),
            (!asked, asked),
            "{file}"
        );
    }
}
