//! Обычные слова просьбы о таблице. Слово не отсюда и не роль, значит, приёма нет: это условие,
//! которое в операции не попало, или чьё-то имя, а его в память писать нельзя.

use crate::phrase::LIMITS;

/// Начала слов.
const STEMS: &str = "\
добав созда сдела поста постав посчит подсчит рассчит вычисл слож сумм просумм умнож перемнож \
раздел подел отним вычт вычес прибав столб колон строк строч ряд ячее ячейк табл лист шапк заголов \
назван назов подпис надпис имен отсорт сортир упоряд расстав распол разлож убыв возраст алфав поряд \
сначал сверх снизу вниз внизу верх слева справа рядом перед посл между фильтр отфильтр отбер покаж \
показ остав остан спряч скрой скрыт убер выдел подсвет подсвеч раскрас закрас покрас окрас залей \
залив фон цвет жирн полужирн курсив \
подчерк шрифт размер рамк рамоч границ сетк лини тонк толст формат процент рубл доллар евро валют \
деньг денеж числ цифр знак округл дол част итог итого всего средн максим миним больш меньш самы сама \
перв послед равн выше ниже боле мене свыше инач кажд график диаграм построй постро нарис круг \
столбч гистогр точечн линейн печат подготов страниц альбом книжн закреп замороз ширин высот подгон \
подбер подбор оформ красив аккурат симпатич стил полос шкал градиент мест ранг рейтинг номер \
пронумер нумер перенес перестав передвин подвин помен подним увелич уменьш сниз повыс опуст сводк \
сводн групп сгрупп разниц отнош накоп нараст общ кажд отдельн запиш выведи вывед напиш \
сколько лучш худш формул минус плюс \
add creat make set put sum total average count multipl divid subtract column row cell table sheet \
header title name sort order ascend descend top bottom filter show hide highlight color \
minus plus bold italic font size border grid format percent dollar euro currenc number \
round max min great less more equal chart graph draw pie bar line print page landscape portrait \
freez width height fit style stripe scale rank difference first last new each every";

/// Короткие слова целиком.
const WHOLE: &str = "\
и а в во на с со из к ко по от до для у о об за под над при или то что где как их его ее это эту эти \
этот этой весь вся все всю всех тех всей всем всеми сам самую так чтобы раз раза руб ндс \
какой какая какое какие один одна одно одну одной \
the a an of to in on by for with from and or then where all it this that is are as at red blue green yellow orange";

/// Основы, с которых начинаются и фамилии (Белов, Чернов, Новиков): годятся только с окончанием
/// прилагательного.
const ADJECTIVES: &str = "красн син зелен желт оранжев фиолетов сер черн бел голуб розов нов";
const ADJECTIVE_ENDINGS: &str = "\
ый ий ой ая яя ое ее ые ие ого его ому ему ом ем ым им ых их ыми ими ую юю ей";

/// Слова просьб к окнам, которых в таблицах нет.
const WINDOW: &str = "\
включ выключ откро закро вставь встав выровн отраз повер поворот градус фигур линей слой слоя слои слоев \
объект текст абзац толщ прозрач масштаб приблиз отдал замен найд выбер выбра нажм перейд режим \
вкладк панел окн окош кноп меню парам настро кист карандаш ластик инструм тень вырез вырежь скопир \
копир громк яркост скорост пикс миллим сантим точк пункт интервал отступ нарисов рису \
open close insert align rotate flip degree shape object text thick opacity zoom replace find select \
switch turn mode tab panel window button menu option setting brush pencil tool layer copy paste cut \
volume speed pixel point spacing margin draw";

/// Обычное ли это слово в просьбе к окну.
pub(crate) fn common_in_window(word: &str) -> bool {
    common(word) || WINDOW.split_whitespace().any(|s| word.starts_with(s))
}

/// Слова о документах и программах: в просьбах к ним они обычны, а имени не выдают.
const DEED: &str = "\
заглавн прописн строчн регистр документ файл папк слайд презентац письм стать страниц картин изображен \
программ приложен браузер сайт ссылк экран звук микрофон календар заметк список списк \
проверь проверк исправ ошибк орфограф перевед перевод сохран печат отправ найд найт поиск искать \
запуст останов продолж повтор верни отмен сверн разверн дальше назад обнов перезагр \
можешь можно нужно надо пожалуйст хочу мне быстр медлен тише сейчас потом еще ещё только снова опять \
поле дело скач загруз создай перемест сотри очист \
document file folder slide letter save undo redo search start stop next previous please";

/// Можно ли записать это слово в дневник: оно обычное и ничьё.
pub(crate) fn common_in_deed(word: &str) -> bool {
    common_in_window(word) || DEED.split_whitespace().any(|s| word.starts_with(s))
}

fn adjective(word: &str) -> bool {
    let ending = |e: &str| ADJECTIVE_ENDINGS.split_whitespace().any(|x| x == e);
    ADJECTIVES
        .split_whitespace()
        .any(|s| word.strip_prefix(s).is_some_and(ending))
}

/// Обычное ли это слово. Знаки действий и чисел обычные всегда.
pub(crate) fn common(word: &str) -> bool {
    !word.starts_with(char::is_alphanumeric)
        || LIMITS.contains(&word)
        || adjective(word)
        || STEMS.split_whitespace().any(|s| word.starts_with(s))
        || WHOLE.split_whitespace().any(|s| s == word)
}
