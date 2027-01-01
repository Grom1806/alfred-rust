//! Chrome: что он открывает, показывает и отдаёт.

use alfred_domain::{Reversibility, WebBrowser, WebEngine, WebScroll, WebTabOp};
use alfred_web::{ForeignText, Pressable};

use super::HandsError;

/// Готовый ответ открытой службы: погода или курс. Слова в нём наши, от службы только числа и место.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    /// Хозяину вслух: «Казань, завтра: от минус 6 до 1 градуса, снег.»
    pub said: Box<str>,
    /// Слова, которыми спрашивают прямо о нём: «погода прогноз завтра Казань».
    pub about: Box<str>,
}

/// Что вернула служба при открытии страницы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    /// Такая страница уже была открыта: её лишь показали.
    pub already: bool,
    /// Страница дозагрузилась за отведённое время.
    pub loaded: bool,
}

/// Активная вкладка браузера Альфреда: заголовок и адрес. Оба чужие: только для помеченного блока
/// данных в запросе мозгу, в журнал не идут.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveTab {
    /// Заголовок страницы.
    pub title: Box<str>,
    /// Адрес страницы.
    pub url: Box<str>,
    /// Подписи нужных элементов страницы из карты сайта (через « | »), в пределах бюджета;
    /// пусто, если страницу ещё не видели. Тоже чужие.
    pub labels: Box<str>,
    /// Что Альфред уже знает про этот сайт-админку (короткая справка в пределах бюджета);
    /// пусто, если сайт не изучен. Из чужих подписей, поэтому тоже чужое.
    pub site: Box<str>,
}

/// Страница названного сайта глазами мозга. Всё чужое: только для помеченного блока данных.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageView {
    /// Адрес после всех переадресаций.
    pub url: Box<str>,
    /// Заголовок.
    pub title: Box<str>,
    /// Нужные строки страницы.
    pub text: ForeignText,
    /// Показана не вся страница.
    pub cut: bool,
    /// Подписи ссылок, по которым можно пойти.
    pub links: Vec<Box<str>>,
    /// У сайта есть своя строка поиска.
    pub search: bool,
    /// Страница просит войти: видно поле пароля.
    pub login: bool,
}

/// Где стоит вкладка Альфреда прямо сейчас. Чужое.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageAt {
    /// Адрес.
    pub url: Box<str>,
    /// Заголовок.
    pub title: Box<str>,
    /// Видно поле пароля.
    pub login: bool,
}

/// Сайты: показать хозяину в его браузере, прочитать самому без окна. Окон не плодит.
pub trait WebHands: Send + Sync {
    /// Показать хозяину сайт (`https://…`): вкладка в его собственном браузере, без чтения страницы.
    ///
    /// # Errors
    /// [`HandsError`], если адрес отклонён или открыть не вышло.
    fn show(&self, url: &str) -> Result<Opened, HandsError>;
    /// Открыть адрес вкладкой только в браузере хозяина: ни в браузере Альфреда, ни в названном
    /// раньше. Там, где хозяин вошёл, запомненная страница открывается, а в чужом профиле нет.
    ///
    /// # Errors
    /// [`HandsError`], если адрес отклонён или браузер его не принял.
    fn show_owner(&self, url: &str) -> Result<(), HandsError> {
        let _ = url;
        Err(HandsError::Unavailable)
    }
    /// Открыть адрес в новом окне браузера хозяина, `private`: в частном. Не вышло: отказ, а не
    /// обычная вкладка, иначе сайт остался бы в истории.
    ///
    /// # Errors
    /// [`HandsError`], если адрес отклонён или окна не открыть.
    fn show_window(&self, url: &str, private: bool) -> Result<(), HandsError> {
        let _ = (url, private);
        Err(HandsError::Unavailable)
    }
    /// Показать хозяину поиск: вкладкой в его браузере, как [`WebHands::show`].
    ///
    /// # Errors
    /// [`HandsError`], если поиск не открылся.
    fn search(&self, engine: WebEngine, query: &str) -> Result<Opened, HandsError>;
    /// Прочитать основной текст активной вкладки, не больше `max_chars` символов.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], если вкладки нет.
    fn read_page(&self, max_chars: usize) -> Result<ForeignText, HandsError>;
    /// Назад по истории активной вкладки.
    ///
    /// # Errors
    /// [`HandsError`], если вкладки нет.
    fn back(&self) -> Result<(), HandsError>;
    /// Прокрутить активную вкладку.
    ///
    /// # Errors
    /// [`HandsError`], если вкладки нет.
    fn scroll(&self, dir: WebScroll) -> Result<bool, HandsError>;
    /// Нажать ссылку или кнопку по видимому тексту. Не нашли или нашли несколько — ошибка.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], [`HandsError::Ambiguous`] или отказ по безопасности: подпись
    /// найденного опаснее `limit`, то есть того, о чём решала защита.
    fn click_text(&self, text: &str, limit: Reversibility) -> Result<(), HandsError>;
    /// Что на странице можно нажать вместо `text`: похожее, а без него всё видимое. Сама не нажимает.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], если вкладки нет; [`HandsError::Unavailable`], если не поддержано.
    fn pressable(&self, text: &str) -> Result<Pressable, HandsError> {
        let _ = text;
        Err(HandsError::Unavailable)
    }
    /// Подписи полей формы на открытой странице: из них мозг берёт верную, когда названной нет.
    fn form_fields(&self) -> Vec<ForeignText> {
        Vec::new()
    }
    /// Адрес страницы, которую Альфред открывал раньше, по словам о ней. Браузер не поднимает.
    fn visited(&self, words: &str) -> Option<String> {
        let _ = words;
        None
    }
    /// Пустая вкладка в браузере хозяина, когда впереди другая программа.
    ///
    /// # Errors
    /// [`HandsError`], если браузер не открылся.
    fn show_blank(&self) -> Result<(), HandsError> {
        Err(HandsError::Unavailable)
    }
    /// Открыть сайт управления в видимом окне Альфреда, если он там ещё не открыт: изучать его,
    /// искать в таблицах и заполнять формы код может только там. `here`: дело именно об этой
    /// странице. Иначе открытый там изученный сайт ради постороннего не бросается: хозяин мог просто
    /// смотреть новости.
    ///
    /// # Errors
    /// [`HandsError`], если окно или сайт не открылись.
    fn work_on(&self, url: &str, here: bool) -> Result<(), HandsError> {
        let _ = (url, here);
        Ok(())
    }
    /// Дальше открывать сайты в этом браузере. Выбор держится до следующего; сам браузер не поднимается.
    ///
    /// # Errors
    /// [`HandsError::Unavailable`], если браузера нет.
    fn use_browser(&self, browser: WebBrowser) -> Result<(), HandsError> {
        let _ = browser;
        Err(HandsError::Unavailable)
    }
    /// Вкладка: переключиться, закрыть текущую, открыть новую. Всегда в том же окне.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], [`HandsError::Ambiguous`] или отказ (последняя вкладка).
    fn tab(&self, op: &WebTabOp) -> Result<(), HandsError> {
        let _ = op;
        Err(HandsError::Unavailable)
    }
    /// Найти текст на странице и показать; возвращает, сколько совпадений.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], если текста на странице нет.
    fn find_on_page(&self, text: &str) -> Result<usize, HandsError> {
        let _ = text;
        Err(HandsError::Unavailable)
    }
    /// Изучить открытый сайт-админку: карта страниц; с `practice` ещё и тренировка форм на
    /// учебной площадке (решает только хозяин словом). `stop` - слово хозяина «стоп». Итог для голоса.
    ///
    /// # Errors
    /// [`HandsError::Refused`], если сайт не разрешён; [`HandsError::Unavailable`] без поддержки.
    fn app_learn(
        &self,
        practice: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        let _ = (practice, stop);
        Err(HandsError::Unavailable)
    }
    /// Заполнить форму изученной страницы и при `save` сохранить (только по слову хозяина). Публикацию, оплату, отправку
    /// и удаление не нажимает: для них хозяин говорит отдельное «нажми …». `stop`: хозяин сказал
    /// «стоп», следующее поле и сохранение не трогать. Итог для голоса.
    ///
    /// # Errors
    /// [`HandsError::NotFound`] (сайт не изучен или поля нет), [`HandsError::Refused`],
    /// [`HandsError::Failed`] (сайт не ответил).
    fn app_form(
        &self,
        page: &str,
        fields: &[(&str, &str)],
        save: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        let _ = (page, fields, save, stop);
        Err(HandsError::Unavailable)
    }
    /// Таблица открытой страницы: найти строки, открыть единственную, отсортировать. В итог
    /// идут только числа и «готово»: ячейки чужие и могут быть личными.
    ///
    /// # Errors
    /// [`HandsError::NotFound`] (нет строки или заголовка), [`HandsError::Ambiguous`] (подошло
    /// несколько), [`HandsError::Unavailable`] без поддержки.
    fn app_table(&self, op: &alfred_domain::TableOp) -> Result<ForeignText, HandsError> {
        let _ = op;
        Err(HandsError::Unavailable)
    }
    /// Где вкладка стоит сейчас. Спрашивается прямо перед шагом по ссылке или поиском, и шаг
    /// делается только с этого же сайта: вкладка могла уйти сама.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], если вкладки нет; [`HandsError::Unavailable`] без поддержки.
    fn page_at(&self) -> Result<PageAt, HandsError> {
        Err(HandsError::Unavailable)
    }
    /// Шаг по названному сайту в браузере Альфреда: простой переход, ничего не нажимается.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], [`HandsError::Ambiguous`] или отказ: ссылка уводит с сайта или
    /// что-то меняет.
    fn walk(&self, op: &alfred_domain::WalkOp) -> Result<(), HandsError> {
        let _ = op;
        Err(HandsError::Unavailable)
    }
    /// Готовый ответ, если вопрос из тех, что знает открытая служба: `weather Казань tomorrow`.
    /// `None`: вопрос другой или служба молчит, тогда [`Self::answer`].
    fn fact(&self, question: &str, cancelled: &dyn Fn() -> bool) -> Option<Fact> {
        let _ = (question, cancelled);
        None
    }
    /// Ответ на вопрос из интернета одной-двумя фразами. Чужие данные: только вслух.
    ///
    /// # Errors
    /// [`HandsError::Unavailable`] без поддержки или сбой поиска.
    fn answer(
        &self,
        question: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        let _ = (question, cancelled);
        Err(HandsError::Unavailable)
    }
    /// Начать искать ответ на вопрос хозяина, пока мозг ещё думает. Готовое достанется
    /// [`Self::answer`], если мозг спросит о том же.
    fn look_ahead(&self, _phrase: &str) {}
    /// Готов ли уже ответ на `question` или будет вот-вот: тогда «сейчас посмотрю» говорить незачем.
    fn answer_ready(&self, _question: &str) -> bool {
        false
    }
    /// Новая просьба или конец хода: начатое в [`Self::look_ahead`] бросить.
    fn forget_ahead(&self) {}
    /// Что видно на открытой странице; `about` это слова, которые ищем. Чужие данные.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], если вкладки нет; [`HandsError::Unavailable`] без поддержки.
    fn page_view(&self, about: &str) -> Result<PageView, HandsError> {
        let _ = about;
        Err(HandsError::Unavailable)
    }
    /// Заполнить поле формы по подписи. Пароли и файлы не трогает, форму не отправляет.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], [`HandsError::Ambiguous`] или отказ по безопасности.
    fn fill_field(&self, label: &str, value: &str) -> Result<(), HandsError> {
        let _ = (label, value);
        Err(HandsError::Unavailable)
    }
    /// Скачать файл по ссылке с таким текстом (деньги и подтверждение решает защита выше).
    ///
    /// # Errors
    /// [`HandsError::NotFound`], [`HandsError::Ambiguous`] или отказ (не http, исполняемый файл).
    fn download_link(&self, text: &str) -> Result<(), HandsError> {
        let _ = text;
        Err(HandsError::Unavailable)
    }
    /// Снимок страницы (PNG в base64) для мозга, который смотрит картинки. Чужие данные.
    ///
    /// # Errors
    /// [`HandsError::Unavailable`], если снимок не поддержан.
    fn screenshot(&self) -> Result<ForeignText, HandsError> {
        Err(HandsError::Unavailable)
    }
    /// Активная вкладка, если браузер Альфреда уже запущен. Браузер не поднимает и не ждёт:
    /// нет соединения или оно занято — `None`. По умолчанию вкладки нет.
    fn active_tab(&self) -> Option<ActiveTab> {
        None
    }
    /// Дело началось или кончилось: рабочая вкладка следующего выбирается заново. Браузера не ждёт.
    fn new_deed(&self) {}
    /// Заранее поднять браузер в фоне (необязательно): первая просьба тогда не ждёт запуска.
    fn prelaunch(&self) {}
}
