# Системные настройки (крейт alfred-system)

Слово хозяина 21.12: менять настройки Windows на самом низком уровне, без интерфейса. API: `apply(&Setting) -> Applied{previous, now, undo}`, `read(Kind)`, `undo(&Undo)`. В ход подключено 21.12: фразы («включи тёмную тему», «громче», «громкость 30», «курсор побольше», «текст крупнее», «мышь быстрее», «верни как было») разбирает `alfred-intent`, исполняет `alfred-exec` через типаж `SystemSettings` (склейка `alfred-cli::os_settings`), записи отката хранятся последние 20. Ранний старт по неоконченной фразе разрешён только звуку. Строки плана: `set dark on|off`, `set volume N`, `set player pause|play|next|prev|+30|-30|90` (секунды со знаком от нынешнего места, без знака от начала), `undo`.

Правила: только HKCU, запись по белому списку `allow::ALLOWED` (проверка при сборке и тестом), прежнее значение берётся до записи, после записи читаем обратно (иначе `Verify`), `Undo` сериализуется в JSON. Не Windows: `Unavailable`. Все настройки обратимы, данные не меняют. Код Windows проверен только типами.

| Настройка | Как | Источник |
|---|---|---|
| Громкость, Mute | `IAudioEndpointVolume::SetMasterVolumeLevelScalar` (0.0..1.0), `SetMute`, устройство `GetDefaultAudioEndpoint(eRender, eConsole)` | официально, learn.microsoft.com (интерфейс и методы; сигнатуры методов — по заголовкам windows-rs) |
| Скорость мыши | `SystemParametersInfoW(SPI_SETMOUSESPEED)`, скорость 1..20 передаётся значением в `pvParam`; `SPIF_UPDATEINIFILE\|SPIF_SENDCHANGE` | официально; детали значения в `pvParam` не удалось подтвердить выборкой страницы, взяты из описания SPI |
| Перезагрузка курсоров | `SPI_SETCURSORS`: `uiParam = 0`, `pvParam = NULL` | подтверждено на странице SystemParametersInfoW |
| Обои | `SPI_SETDESKWALLPAPER`, `pvParam` — путь; возвращает TRUE, пока нет ошибки (нет файла — ошибка). Чтение: `SPI_GETDESKWALLPAPER`, буфер MAX_PATH, `uiParam` — размер в символах | подтверждено; форматы bmp/jpg/png — по практике |
| Тема | `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`: `AppsUseLightTheme`, `SystemUsesLightTheme` (DWORD, 0 — тёмная) + `WM_SETTINGCHANGE` с `"ImmersiveColorSet"` | **сообщество**, не документировано |
| Схема курсоров | `HKCU\Control Panel\Cursors`, значения ролей (`Arrow`, `Hand`…, `REG_EXPAND_SZ`) + `SPI_SETCURSORS`. Файлы `aero_*`, суффиксы `_l`, `_xl`, `_i` | **сообщество**; имена файлов инвертированной схемы не проверены, перед записью проверяем, что файлы есть |
| Размер курсора | `HKCU\Software\Microsoft\Accessibility\CursorSize` (1..15) + `SPI_SETCURSORS` | **сообщество**; на части сборок нужен выход из сеанса |
| Масштаб текста | `HKCU\Software\Microsoft\Accessibility\TextScaleFactor` (100..225) + `WM_SETTINGCHANGE` с `"WindowMetrics"` | **сообщество**; приложения подхватывают по-разному |
| Плеер: пауза, следующее, перемотка | `GlobalSystemMediaTransportControlsSessionManager`: `TryPauseAsync`, `TrySkipNextAsync`, `TryChangePlaybackPositionAsync`; место берётся из `GetTimelineProperties` | официально; перемотка на настоящей Windows ещё не проверена |

Не делаем: «ночной свет» (нет документированного API); яркость (только WMI на ноутбуках, не везде).

Перемотка: пока видео играет, плеер говорит о своём месте редко. Прошедшее время прибавляем сами, но у ускоренного видео это неверно, поэтому, если скорость не названа, перед «назад на десять секунд» плеер на миг ставится на паузу и сам называет место.

Оговорки: после записи громкость сверяется с допуском ±1 % (шаг устройства бывает грубее); обои сверяются без учёта регистра и слэшей, система иногда отдаёт путь перекодированного файла; откат темы возвращает приложения и систему порознь.
