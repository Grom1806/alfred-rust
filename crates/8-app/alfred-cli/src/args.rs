//! Командная строка: справка, флаги и их разбор.

use std::path::PathBuf;

pub(crate) const HELP: &str = "alfred — вход для разработки: текстовый и голосовой.\n\
\n\
ВНИМАНИЕ: по умолчанию это симуляция (поддельный рабочий стол); с --real запускает настоящие программы.\n\
\n\
Использование: alfred [--events] [--brain] [--brain-order СПИСОК] [--real] [--journal ПАПКА] [--help]\n\
       alfred --selftest [--real]\n\
       alfred --install [--voice --brain …] | --rollback | --start | --autostart on|off\n\
       alfred --office-check ФАЙЛ\n\
       alfred --office-exam ФАЙЛ\n\
       alfred --learn-excel МИНУТ [--keep-learned]\n  alfred --import-learned ФАЙЛ\n\
       alfred --telegram [--real] [--brain] [--brain-order СПИСОК] [--journal ПАПКА]\n\
       alfred --bench-ui ПРОГРАММА [--act] [--reps N]\n\
       alfred --mouse-probe [ПРОГРАММА --at X,Y] [--way uia|msg|pen|touch|pen+g|touch+g] [--reps N] [--here]\n\
       alfred --explore ПРОГРАММА\n\
       alfred --draw-test render|plan|tune|svg|paint ФАЙЛ.svg [ВЫХОД.png|ПРОГРАММА]\n\
       alfred --plan ФАЙЛ [--task ФРАЗА]\n\
       alfred --practice ПРОГРАММА [УМЕНИЕ]\n\
       alfred --learn-app ПРОГРАММА[,ПРОГРАММА] [--main-screen ДД.ММ.ГГГГ]\n\
       alfred --sheet-probe ПРОГРАММА [--main-screen ДД.ММ.ГГГГ]\n\
       alfred --see ПРОГРАММА\n\
       alfred --read-canvas ПРОГРАММА\n\
       alfred --figma-test\n\
       alfred --office-test pptx|docx|xlsx [--close]\n\
       alfred --health [--json] [--watch]\n\
       alfred --status [--journal ПАПКА]\n\
       alfred --maps\n\
       alfred --passport ПРОГРАММА\n\
       alfred --bank [СЛОВА…]\n\
       alfred --school [ПРОГРАММА]\n\
       alfred --bench-brain [--reps N] [--brain] [--brain-order СПИСОК] [--brain-race]\n\
       alfred --bench-voice ПАПКА [--gigastt EXE] [--gigastt-models ПАПКА] [--brain] [--brain-order СПИСОК]\n\
       alfred --voice [--gigastt EXE] [--gigastt-models ПАПКА] [--voice-id ГОЛОС] [--old-alfred ПАПКА] [--events] [--brain] [--brain-order СПИСОК] [--journal ПАПКА]\n\
  --events   печатать события хода (в голосовом режиме ещё события цикла и тайминг хода)\n\
  --brain    непонятные коду фразы отдавать мозгу: любая модель водит руки самого Альфреда\n\
  --brain-order СПИСОК  порядок мозгов через запятую (по умолчанию claude,codex,openai,anthropic):\n\
                   claude    подписка Claude через CLI `claude`, инструменты Claude Code выключены\n\
                   codex     подписка ChatGPT через CLI `codex` (~/.codex не читается и не копируется)\n\
                   openai    OpenAI-совместимый сервер: бесплатное облако или локальный (LM Studio, Ollama)\n\
                   anthropic платный ключ Anthropic API; всегда последний, как бы ни стоял в списке\n\
                   Мозг без программы или переменной пропускается молча; в stderr одна строка о том, кто в строю.\n\
  --brain-race  гонка двух подписок: Claude и Codex получают фразу одновременно, побеждает первый, чья строка плана\n\
                   годная, второй прерывается сразу (или ALFRED_BRAIN_RACE=1). Платный ключ в гонку не входит никогда.\n\
  --real     настоящий рабочий стол (только Windows)\n\
  --status   время по ступеням лестницы способов из журнала: сколько раз, вышло, сколько мс\n\
  --journal  писать журнал намерений и событий в ПАПКУ (intents.jsonl, events.jsonl);\n\
             с --real и в голосовом режиме без флага пишется в папку данных, journal\n\
  --voice    живой голос: микрофон, слух GigaAM, ход, речь Fish Audio или ElevenLabs (только Windows; подразумевает --real)\n\
  --voice-key [off] вставить свой ключ Fish Audio, услышать голос и выбрать другой (только Windows); off забывает ключ.\n\
             Ключ лежит в Диспетчере учётных данных этого ПК, на экран, в файлы и журнал не попадает\n\
  --voice-speed    тихая проба голоса: какие голоса стоят в Windows и сколько ждать первого звука от каждого\n\
                   сервиса (только Windows). Без звука и окон, около минуты; ElevenLabs тратит на неё 160 знаков\n\
  --gigastt        путь к gigastt.exe (или переменная ALFRED_GIGASTT)\n\
  --gigastt-models папка моделей gigastt (или переменная ALFRED_GIGASTT_MODELS)\n\
  --voice-id       идентификатор голоса ElevenLabs (или переменная ALFRED_ELEVEN_VOICE)\n\
  --old-alfred     папка старого Альфреда: оттуда берутся голос (config.local.yaml) и ключ ElevenLabs\n\
                   (по умолчанию %USERPROFILE%\\Desktop\\alfred, если она есть)\n\
  --selftest каждая функция один раз и безопасно: таблица «функция | итог | мс», код выхода не 0 при провале.\n\
             Без --real: поддельные стол и Chrome, файлы, память и дела настоящие, но во временной папке.\n\
             С --real (Windows): ещё настоящие Блокнот и Chrome Альфреда; настройки только читаются\n\
  --telegram Телеграм-мост: ходы приходят из Телеграма, ответы уходят туда же. Отвечает только одному привязанному\n\
             личному чату; привязка по коду, который печатается здесь. Токен: ALFRED_TG_TOKEN или ключ `telegram`\n\
             старого Альфреда (Диспетчер учётных данных); печатается лишь источник. Запросы с этого канала\n\
             идут по правилам удалённого доступа. Старые сообщения при запуске не исполняются\n\
  --bench-ui замер скорости рук внутри открытого окна ПРОГРАММЫ (только Windows): снимок, поиск, чтение,\n\
             p50/p95 против целей 80 мс (холодный снимок) и 30 мс (всё остальное). Только чтение;\n\
             --act добавляет самое мягкое действие (фокус), --reps N число повторов (1..500, по умолчанию 20)\n\
  --mouse-probe замер ввода без мыши хозяина (только Windows): без программы нажимает кнопку в своём окне на втором экране\n             четырьмя путями (UIA, сообщения окну, синтетические перо и касание), с программой шлёт нажатие в точку --at X,Y\n             её окна; печатает, сдвинулся ли курсор, сменилось ли окно впереди, пропала ли клавиша, мс. Запускать без хозяина\n  --explore  изучить открытую ПРОГРАММУ сейчас (только Windows): раскрыть меню и листать вкладки, ничего не нажимая;\n\
             карта пишется в %LOCALAPPDATA%\\alfred\\maps. Итог: узлы, время, чем кончилось. Голосом: «изучи блокнот»\n\
  --draw-test learn ПРОГРАММА [ПАПКА] - опыты с её инструментами, scene|scene-bare СЦЕНА.txt [ПАПКА] - рисунок объектами с опытом и без, theme ТЕМА [ПАПКА] - сцену пишет мозг и правит по снимку (Windows; на одном экране с --main-screen ДЕНЬ)\n\
  --draw-test без мозга: render ФАЙЛ.svg ВЫХОД.png - отрисовать, plan - рассчитать мазки, tune - подобрать живопись (любая ОС); на Windows svg ФАЙЛ ПРОГРАММА - вставить\n\
             в открытую программу (figma, paint, winword…), paint ФАЙЛ - мазками мышью (сдвиньте мышь - остановится)\n\
  --office-test pptx|docx|xlsx  строит пробный документ в новом окне PowerPoint, Word или Excel (только Windows);\n\
             --close - закрыть его без сохранения\n\
  --figma-test проверка плагина Figma (drivers/figma-alfred): печатает ключ, ждёт плагин 2 минуты и строит\n\
             пробную обложку с тремя карточками\n\
  --health   осмотр здоровья ПК только чтением (только Windows): журнал событий, Защитник, диски, перезагрузка,\n\
             автозагрузка, падения программ, звук. У каждой находки есть доказательство; ничего не меняется.\n\
             --json печатает отчёт JSON; --watch после осмотра остаётся сторожем: слушает журнал и печатает беды\n\
  --passport ПРОГРАММА  паспорт открытой программы (только Windows, только чтение, ничего не нажимает): сколько команд,\n\
             клавиш, объектов автоматизации и файлов справки найдено и за сколько; имена пунктов не печатаются\n\
  --maps     выученные программы: имя, узлов в карте, версия, изучена ли раскрытием меню, возраст карты\n\
  --bank     банк знаний: сколько умений, опыта команд, выученных слов и лечений препятствий, за сколько открылся;\n\
             со СЛОВАМИ до 10 подходящих знаний (полка, программа, оценка, ключ) и время поиска\n\
  --school   «Школа программ» сейчас (только Windows): по карте ПРОГРАММЫ (без имени — всех) подписочный мозг\n\
             пишет пакет профессиональных команд, код проверяет каждую по карте; печатаются только счётчики.\n\
             Мозгу уходят лишь подписи меню, кнопок и вкладок. Само это идёт в тишине после изучения (с --brain)\n\
  ALFRED_AUTOLEARN  как Альфред учится сам: без неё он читает окно впереди, ничего в нём не раскрывая; 1 — в тишине раскрывает и меню, ничего не нажимая;\n\
             0 — не читает и не раскрывает ничего. Почту, переписку, банки и браузеры не трогает никогда\n\
  --bench-voice замер голоса без микрофона и динамика: каждый WAV папки (16 бит, любая частота) идёт через настоящую цепь\n\
             (конец фразы, слух, ход на поддельном столе, речь без сети и звука). Без --gigastt слух поддельный: «слышит»\n\
             имя файла (`открой блокнот.wav`). Печатает по файлам и p50/p90 от настоящего конца речи: конец по тишине, финал\n\
             текста, действие (минус — исполнено до конца речи), первый ответ (из кэша звука или передан синтезатору), ход готов.\n\
             Мозг только с --brain\n\
  --bench-brain замер ожидания мозга: p50/p95 первого токена, первой строки плана, первого действия и хода целиком.\n\
             Без --brain поддельные мозги с заданными задержками; с --brain настоящие по --brain-order\n\
             (платный ключ Anthropic в замер не входит никогда)\n\
  --think    как мозг понимает просьбы из ФАЙЛА, без окон (только Windows): печатает план и операции Office\n\
  --follow   те же просьбы вслух, без окон и звука (только Windows): дважды, с делами по ходу речи и без них\n\
  --lively   как Claude пересказывает N частых фраз Альфреда: годные варианты и отброшенные с причиной\n\
  --looks    верно ли проверяющий судит о готовых снимках окон из ФАЙЛА (только Windows)\n\
  --install  поставить эту сборку (и alfred-matter.exe рядом с ней) в %LOCALAPPDATA%\\alfred\\app без прав администратора,\n\
             с ярлыком «Новый Альфред» на рабочем столе. Флаги рядом (--voice, --brain…)\n\
             (без них голос с мозгом) и переменные ALFRED_* запоминаются для --start; ключи не запоминаются. Работающий Альфред не трогается\n\
  --rollback вернуть прошлую сборку (ещё раз: вернуть новую)\n\
  --start    запустить с запомненными флагами под сторожем\n\
  --guard    сторож для любого запуска: упавшего поднимает, не больше трёх раз подряд; место падения и код пишет\n\
             в %LOCALAPPDATA%\\alfred\\crashes.log без ваших слов\n\
  --autostart on|off  запускаться вместе с Windows (по умолчанию нет). Голосом: «запускайся вместе с Windows»\n\
  --call-key КЛАВИША  клавиша вызова в голосовом режиме (или ALFRED_CALL_KEY), по умолчанию Ctrl+Alt+A; off выключает\n\
  --no-face  голосовой режим без лица; лицо показывает alfred-matter.exe, если лежит рядом с alfred.exe\n\
  --help     эта справка\n\
Переменные окружения мозга:\n\
  Простые фразы идут быстрой модели (Claude с псевдонимом haiku), сложные главной; быстрая сама передаёт ход главной.\n\
  ALFRED_BRAIN_SAFE=0   мозгу Claude грузить ваши хуки и CLAUDE.md (по умолчанию не грузит: быстрее)\n\
ALFRED_FAST=1         включить быстрый ярус (по умолчанию выкл.)\n\
  ALFRED_FAST_MODEL     другой псевдоним быстрой модели Claude (по умолчанию haiku)\n\
  ALFRED_MAIN_MODEL     псевдоним модели главного мозга Claude (для замера скорости; без неё модель по умолчанию самого claude)\n\
  ALFRED_CODEX_FAST_MODEL малая модель Codex для быстрого яруса, если Claude нет (флаг -m)\n\
  ALFRED_BRAIN_RACE=1   то же, что --brain-race\n\
  ALFRED_BRAIN_DIRECT=0 не просить Claude меньше раздумывать до первого слова (для замера)\n\
  ALFRED_OWN_CLAUDE     новый claude из %LOCALAPPDATA%\\alfred\\claude (кладёт «Скачать новый Claude»): без\n\
                        переменной он ведёт ход и сверяет снимки, `looks` только сверяет, `all` делает и\n\
                        макеты, рассказ, уроки, 0 выключает; нет его, работает прежний\n\
  ALFRED_OPENAI_URL     адрес OpenAI-совместимого сервера, например http://localhost:1234/v1\n\
  ALFRED_OPENAI_MODEL   имя модели на этом сервере (нужны обе переменные, иначе openai пропущен)\n\
  ALFRED_OPENAI_KEY     ключ облачного сервера, если он нужен (локальному не нужен)\n\
  ALFRED_ANTHROPIC_KEY  ключ Anthropic API (только окружение, в файлы и журнал не пишется)\n\
  ALFRED_ANTHROPIC_MODEL модель Anthropic API (по умолчанию claude-haiku-5-5)\n\
  Память хозяина лежит в %LOCALAPPDATA%\\alfred\\memory (Linux: $XDG_DATA_HOME или ~/.local/share/alfred);\n\
  бесплатному облаку личное из памяти не уходит: на такой ход оно пропускается.\n\
  С --real и --voice там же (папка tasks) живут напоминания: они придут текстом или голосом.\n\
Переменные окружения голоса:\n\
  ALFRED_GIGASTT        путь к gigastt.exe (без него %LOCALAPPDATA%\\alfred\\hearing\\gigastt.exe)\n\
  ALFRED_GIGASTT_MODELS папка моделей (без неё %LOCALAPPDATA%\\alfred\\hearing\\models)\n\
  ALFRED_FISH_KEY       ключ Fish Audio; сильнее того, что дан через --voice-key. Говорит бесплатная модель\n\
                        s3-pro-free; не ответила, фразу говорит ElevenLabs\n\
  ALFRED_FISH_VOICE     голос Fish Audio: ссылка https://fish.audio/m/… или её 32 знака\n\
  ALFRED_ELEVEN_KEY     ключ ElevenLabs; сильнее ключа старого Альфреда. Без переменной ключ читается\n\
                        на лету из Диспетчера учётных данных старого Альфреда; в файлы и журнал не пишется.\n\
                        Молчат все сервисы: говорит русский голос самой Windows. Нет и его: речь идёт текстом.\n\
  ALFRED_LOCAL_VOICE=0  не говорить голосом Windows\n\
  ALFRED_ELEVEN_VOICE   идентификатор голоса ElevenLabs (сильнее голоса старого Альфреда)\n\
  ALFRED_LIVELY=0       говорить одни и те же фразы, других Claude не придумывает\n\
  ALFRED_FOLLOW=1       браться за первую просьбу фразы, пока хозяин говорит вторую\n\
  ALFRED_VOICE_CACHE=0  выключить кэш звука стандартных ответов («Готово.», «Открыл Блокнот.»; до 20 МБ в\n\
                        %LOCALAPPDATA%\\alfred\\voice-cache, только собственные фразы Альфреда, слов хозяина там нет)\n\
Текстовый режим читает фразы из стандартного ввода, выход по концу ввода или по слову «выход».\n\
Голосовой режим слушает микрофон; выход строкой «выход» в стандартном вводе.";

/// Порядок мозгов по умолчанию.
pub(crate) const DEFAULT_BRAIN_ORDER: &str = "claude,codex,openai,anthropic";

/// Разобранные флаги командной строки.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Args {
    pub(crate) show_events: bool,
    pub(crate) use_brain: bool,
    pub(crate) real: bool,
    pub(crate) voice: bool,
    pub(crate) selftest: bool,
    pub(crate) install: bool,
    pub(crate) rollback: bool,
    pub(crate) start: bool,
    pub(crate) guard: bool,
    pub(crate) autostart: Option<bool>,
    pub(crate) call_key: Option<String>,
    /// `--voice-key [off]`: дать или забыть ключ голоса Fish Audio.
    pub(crate) voice_key: Option<String>,
    /// `--voice-speed`: тихая проба голоса.
    pub(crate) voice_speed: bool,
    /// `--no-face`: голос без «Материи» на экране.
    pub(crate) no_face: bool,
    /// `--office-check ФАЙЛ`: дела Excel, Word или `PowerPoint` в своём скрытом процессе.
    pub(crate) office_check: Option<String>,
    /// `--office-exam ФАЙЛ`: трудные задания Excel делает мозг в своём скрытом Excel.
    pub(crate) office_exam: Option<String>,
    /// `--learn-excel МИНУТ`: экзамен и учёба в своём скрытом Excel.
    pub(crate) excel_learn: Option<u64>,
    /// `--import-learned ФАЙЛ`: добрать приёмы из книги учёбы.
    pub(crate) import_learned: Option<String>,
    /// `--keep-learned`: доказанное на учёбе перенести в рабочую память.
    pub(crate) keep_learned: bool,
    /// `--telegram`: ходы приходят из Телеграма.
    pub(crate) telegram: bool,
    pub(crate) bench_ui: Option<String>,
    /// `--mouse-probe [ПРОГРАММА]`: замер ввода без мыши хозяина (пустое имя — своё окно).
    pub(crate) mouse_probe: Option<String>,
    pub(crate) at: Option<(i32, i32)>,
    pub(crate) way: Option<crate::bench::mouse_probe::Way>,
    pub(crate) here: bool,
    pub(crate) explore: Option<String>,
    pub(crate) draw_test: Option<(String, String, Option<String>)>,
    pub(crate) figma_test: bool,
    /// `--office-test`: расширение пробного документа.
    pub(crate) office_test: Option<String>,
    /// `--plan`: файл строк плана и `--task`: фраза хозяина.
    pub(crate) plan: Option<String>,
    /// `--see`: программа, чей холст показать словами.
    pub(crate) see: Option<String>,
    /// `--read-canvas`: программа, чей текст с холста прочитать.
    pub(crate) read_canvas: Option<String>,
    /// `--learn-app`: одна или две программы через запятую.
    pub(crate) learn_app: Option<String>,
    /// `--sheet-probe`: проверить, читается ли лист программы.
    pub(crate) sheet_probe: Option<String>,
    /// `--main-screen`: день, на который хозяин разрешил урок или пробу на основном экране.
    pub(crate) main_screen: Option<String>,
    /// `--practice`: программа и, если названо, одно умение.
    pub(crate) practice: Option<(String, Option<String>)>,
    pub(crate) task: Option<String>,
    /// `--close`: выбросить пробный документ без сохранения.
    pub(crate) close: bool,
    /// `--think`: файл просьб, по которым мозг думает без окон.
    pub(crate) think: Option<String>,
    /// `--follow`: файл просьб, которые говорят вслух без окон.
    pub(crate) follow: Option<String>,
    /// `--lively`: для скольких фраз сочинить варианты.
    pub(crate) lively: Option<usize>,
    /// `--looks`: файл со снимками окон для проверяющего.
    pub(crate) looks: Option<String>,
    pub(crate) maps: bool,
    pub(crate) passport: Option<String>,
    pub(crate) status: bool,
    /// `--bank`: слова поиска; пустая строка — счётчики.
    pub(crate) bank: Option<String>,
    /// `--health`: осмотр здоровья ПК.
    pub(crate) health: bool,
    /// `--json` к `--health`.
    pub(crate) json: bool,
    /// `--watch` к `--health`.
    pub(crate) watch: bool,
    /// `--school`: программа; пустая строка — все с картами.
    pub(crate) school: Option<String>,
    pub(crate) bench_brain: bool,
    pub(crate) bench_voice: Option<PathBuf>,
    pub(crate) brain_race: bool,
    pub(crate) act: bool,
    pub(crate) reps: Option<usize>,
    pub(crate) brain_order: Option<String>,
    pub(crate) journal: Option<PathBuf>,
    pub(crate) gigastt: Option<PathBuf>,
    pub(crate) gigastt_models: Option<PathBuf>,
    pub(crate) voice_id: Option<String>,
    pub(crate) old_alfred: Option<PathBuf>,
}

/// Что просит командная строка.
// Значение одно на запуск и живёт на стеке main: упаковка ничего не даст.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, PartialEq)]
pub(crate) enum Parsed {
    Help,
    Run(Args),
}

/// Порядок мозгов из флага достаточно верный, чтобы начать работу.
fn order_is_valid(list: &str) -> bool {
    #[cfg(feature = "brain")]
    return crate::mind::config::parse_order(list).is_some();
    #[cfg(not(feature = "brain"))]
    {
        let _ = list;
        false
    }
}

/// Флаг с одним словом или файлом после него.
fn worded<'a>(a: &'a mut Args, flag: &str) -> Option<&'a mut Option<String>> {
    Some(match flag {
        "--bench-ui" => &mut a.bench_ui,
        "--explore" => &mut a.explore,
        "--passport" => &mut a.passport,
        "--office-test" => &mut a.office_test,
        "--plan" => &mut a.plan,
        "--learn-app" => &mut a.learn_app,
        "--sheet-probe" => &mut a.sheet_probe,
        "--main-screen" => &mut a.main_screen,
        "--see" => &mut a.see,
        "--read-canvas" => &mut a.read_canvas,
        "--task" => &mut a.task,
        "--import-learned" => &mut a.import_learned,
        "--office-check" if cfg!(windows) => &mut a.office_check,
        "--office-exam" if cfg!(windows) => &mut a.office_exam,
        _ => return None,
    })
}

/// Разбор флагов; `Err` - печатаем справку и выходим с кодом 2.
// Плоский разбор: по ветке на флаг.
#[allow(clippy::too_many_lines)]
pub(crate) fn parse_args(args: impl Iterator<Item = String>) -> Result<Parsed, ()> {
    let mut args = args.peekable();
    let mut a = Args::default();
    while let Some(arg) = args.next() {
        if let Some(word) = worded(&mut a, &arg) {
            *word = Some(args.next().ok_or(())?);
            continue;
        }
        match arg.as_str() {
            "--journal" | "--gigastt" | "--gigastt-models" | "--voice-id" | "--old-alfred" => {
                let value = args.next().ok_or(())?;
                match arg.as_str() {
                    "--journal" => a.journal = Some(PathBuf::from(value)),
                    "--gigastt" => a.gigastt = Some(PathBuf::from(value)),
                    "--gigastt-models" => a.gigastt_models = Some(PathBuf::from(value)),
                    "--old-alfred" => a.old_alfred = Some(PathBuf::from(value)),
                    _ => a.voice_id = Some(value),
                }
            }
            "--mouse-probe" => {
                a.mouse_probe = Some(args.next_if(|v| !v.starts_with("--")).unwrap_or_default());
            }
            "--at" => {
                a.at =
                    Some(crate::bench::mouse_probe::parse_at(&args.next().ok_or(())?).ok_or(())?);
            }
            "--way" => {
                a.way =
                    Some(crate::bench::mouse_probe::Way::parse(&args.next().ok_or(())?).ok_or(())?);
            }
            "--here" => a.here = true,
            "--bench-voice" => a.bench_voice = Some(PathBuf::from(args.next().ok_or(())?)),
            "--draw-test" => {
                let mode = args.next().ok_or(())?;
                let path = args.next().ok_or(())?;
                a.draw_test = Some((mode, path, args.next()));
            }
            "--maps" => a.maps = true,
            "--status" => a.status = true,
            "--bank" => {
                let words = std::iter::from_fn(|| args.next_if(|v| !v.starts_with("--")));
                a.bank = Some(words.collect::<Vec<_>>().join(" "));
            }
            "--health" => a.health = true,
            "--json" => a.json = true,
            "--watch" => a.watch = true,
            "--figma-test" => a.figma_test = true,
            "--close" => a.close = true,
            "--practice" => {
                let app = args.next().ok_or(())?;
                a.practice = Some((app, args.next_if(|v| !v.starts_with("--"))));
            }
            "--school" => {
                a.school = Some(args.next_if(|v| !v.starts_with("--")).unwrap_or_default());
            }
            "--think" if cfg!(all(windows, feature = "brain")) => {
                a.think = Some(args.next().ok_or(())?);
            }
            "--follow" if cfg!(all(windows, feature = "brain", feature = "voice")) => {
                a.follow = Some(args.next().ok_or(())?);
            }
            "--looks" if cfg!(all(windows, feature = "brain")) => {
                a.looks = Some(args.next().ok_or(())?);
            }
            "--lively" if cfg!(feature = "brain") => {
                let count = args.next().and_then(|n| n.parse().ok());
                a.lively = Some(count.filter(|n| *n > 0).ok_or(())?);
            }
            "--act" => a.act = true,
            "--reps" => {
                a.reps = Some(crate::bench::ui::parse_reps(&args.next().ok_or(())?).ok_or(())?);
            }
            "--brain-order" if cfg!(feature = "brain") => {
                let value = args.next().ok_or(())?;
                if !order_is_valid(&value) {
                    return Err(());
                }
                a.brain_order = Some(value);
            }
            "--bench-brain" if cfg!(feature = "brain") => a.bench_brain = true,
            "--brain-race" if cfg!(feature = "brain") => a.brain_race = true,
            "--events" => a.show_events = true,
            "--real" => a.real = true,
            "--voice" => a.voice = true,
            "--install" => a.install = true,
            "--rollback" => a.rollback = true,
            "--start" => a.start = true,
            "--guard" => a.guard = true,
            "--autostart" => {
                a.autostart = Some(match args.next().as_deref() {
                    Some("on") => true,
                    Some("off") => false,
                    _ => return Err(()),
                });
            }
            "--call-key" => a.call_key = Some(args.next().ok_or(())?),
            "--voice-key" => {
                a.voice_key = Some(args.next_if(|v| !v.starts_with("--")).unwrap_or_default());
            }
            "--voice-speed" => a.voice_speed = true,
            "--no-face" => a.no_face = true,
            "--selftest" => a.selftest = true,
            "--keep-learned" => a.keep_learned = true,
            "--learn-excel" if cfg!(windows) => {
                let minutes = args.next().ok_or(())?;
                a.excel_learn = Some(minutes.parse().map_err(|_| ())?);
            }
            "--telegram" => a.telegram = true,
            "--brain" if cfg!(feature = "brain") => a.use_brain = true,
            "--help" | "-h" => return Ok(Parsed::Help),
            _ => return Err(()),
        }
    }
    // --json и --watch имеют смысл только вместе с --health.
    if (a.json || a.watch) && !a.health {
        return Err(());
    }
    Ok(Parsed::Run(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(v: &[&str]) -> Result<Parsed, ()> {
        parse_args(v.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn health_flags_need_health() {
        assert!(matches!(parse(&["--health", "--json"]), Ok(Parsed::Run(a)) if a.health && a.json));
        assert_eq!(parse(&["--json"]), Err(()));
        assert_eq!(parse(&["--watch"]), Err(()));
    }

    #[test]
    fn plain_and_help() {
        assert_eq!(parse(&[]), Ok(Parsed::Run(Args::default())));
        assert_eq!(parse(&["-h"]), Ok(Parsed::Help));
        assert_eq!(parse(&["--nope"]), Err(()));
        assert_eq!(parse(&["--journal"]), Err(()));
    }

    #[test]
    fn bench_flags() {
        let Ok(Parsed::Run(a)) = parse(&["--bench-ui", "chrome", "--act", "--reps", "7"]) else {
            panic!("разбор не удался");
        };
        assert_eq!(a.bench_ui.as_deref(), Some("chrome"));
        assert!(a.act);
        assert_eq!(a.reps, Some(7));
        assert_eq!(parse(&["--bench-ui"]), Err(()));
        assert_eq!(parse(&["--explore"]), Err(()));
        assert!(
            matches!(parse(&["--explore", "notepad"]), Ok(Parsed::Run(a)) if a.explore.as_deref() == Some("notepad"))
        );
        assert_eq!(parse(&["--reps", "0"]), Err(()));
        assert!(HELP.contains("--bench-ui"));
        assert!(
            matches!(parse(&["--school"]), Ok(Parsed::Run(a)) if a.school.as_deref() == Some(""))
        );
        assert!(
            matches!(parse(&["--school", "paint", "--events"]), Ok(Parsed::Run(a)) if a.school.as_deref() == Some("paint"))
        );
    }

    #[test]
    fn bank_takes_words_up_to_the_next_flag() {
        let bank = |v: &[&str]| match parse(v) {
            Ok(Parsed::Run(a)) => a.bank,
            _ => None,
        };
        assert_eq!(bank(&["--bank"]).as_deref(), Some(""));
        assert_eq!(
            bank(&["--bank", "вставить", "таблицу", "--events"]).as_deref(),
            Some("вставить таблицу")
        );
        assert!(HELP.contains("--bank"));
    }

    #[test]
    fn help_text_mentions_brain_flags_and_env() {
        for key in [
            "--brain-order",
            "ALFRED_OPENAI_URL",
            "ALFRED_OPENAI_MODEL",
            "ALFRED_ANTHROPIC_KEY",
            "claude,codex,openai,anthropic",
        ] {
            assert!(HELP.contains(key), "{key}");
        }
    }

    #[cfg(feature = "brain")]
    #[test]
    fn brain_flags() {
        let Ok(Parsed::Run(a)) = parse(&["--brain", "--brain-order", "codex,claude", "--events"])
        else {
            panic!("разбор не удался");
        };
        assert!(a.use_brain && a.show_events);
        assert_eq!(a.brain_order.as_deref(), Some("codex,claude"));
        assert_eq!(parse(&["--brain-order"]), Err(()));
        assert_eq!(parse(&["--brain-order", "gpt"]), Err(()));
        assert_eq!(parse(&["--brain-order", ""]), Err(()));
    }
}
