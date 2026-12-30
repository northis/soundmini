<p align="center">
  <img src="static/favicon.svg" width="96" alt="Soundmini" />
</p>

<h1 align="center">Soundmini</h1>

<p align="center">
  Домашняя музыкальная библиотека на своём сервере: слушайте откуда угодно.
</p>

<p align="center">
  <a href="README.md">English</a> | <b>Русский</b>
</p>

<p align="center">
  <a href="https://github.com/northis/soundmini/releases/latest"><img src="https://img.shields.io/github/v/release/northis/soundmini?label=release&color=7c3aed" alt="Latest release" /></a>
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-host-installer-x86_64-pc-windows-msvc.exe"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=host&label=win%20host&labelColor=2e1065&color=facc15" alt="Download the Windows host installer" /></a>
  <a href="#linux"><img src="https://img.shields.io/badge/linux%20host-curl%20%7C%20sh-facc15?labelColor=2e1065" alt="Install the Linux host with a script" /></a>
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-player-installer-x86_64-pc-windows-msvc.exe"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=player&label=win%20player&labelColor=2e1065&color=facc15" alt="Download the Windows player installer" /></a>
  <a href="https://github.com/northis/soundmini/releases/latest/download/soundmini-player-android.apk"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fnorthis%2Fsoundmini%2Fmaster%2Fdocs%2Finstaller-size.json&query=android&label=android&labelColor=2e1065&color=facc15" alt="Download the Android player" /></a>
  <a href="https://github.com/northis/soundmini/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/northis/soundmini/ci.yml?branch=master&label=CI" alt="CI status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/northis/soundmini?color=7c3aed" alt="License: MIT" /></a>
</p>

<p align="center">
  <img src="docs/soundmini-overview.png" alt="Soundmini: a Docker container on a Windows (x64) or Linux (x64, arm64) host runs the web app next to the SQLite index and music folders; listen from browser, PWA, Windows and Android apps" />
</p>

Soundmini играет музыку из папок вашего компьютера или домашнего сервера в
браузере и в приложениях для Windows и Android. Каждая папка — это плейлист.
Сервер — один контейнер Docker: в доверенной сети ему не нужны ни аккаунты, ни домен, ни вход.

## Возможности

- Домашняя библиотека в браузере, в устанавливаемом **PWA**, в приложении для
  **Windows** или **Android**.
- Плейлисты из папок: положите треки в папку и обновите библиотеку.
- По желанию: импорт новых треков из плейлиста Яндекс Музыки, поиск тегов,
  обложек и текстов.
- Резервные копии в ZIP и снимки.
- Одна команда обновляет и утилиту, и образ контейнера.
- Сервер, утилита и плеер для Windows — нативные программы на Rust: образ сервера занимает около 139 МБ,
  внутри нет Python, `yt-dlp` и `ffmpeg`.

## Быстрый старт

Результат — плеер по адресу `http://<адрес компьютера>:8765` для всех устройств
в вашей локальной сети или VPN.

> **Внимание:** своего входа у Soundmini нет. Библиотекой может пользоваться
> каждый, кому доступен порт. Не открывайте порт в интернет: для доступа снаружи
> используйте VPN или [свой домен](#свой-домен-через-sitehub).

Разложите музыку по папкам. Каждая папка внутри каталога с музыкой — плейлист:

```text
Music/
  Rock/
  Jazz/
```

### Windows

Нужны Windows 10/11 и Docker Desktop.

1. Скачайте и запустите
   [`soundmini-host-installer-x86_64-pc-windows-msvc.exe`](https://github.com/northis/soundmini/releases/latest/download/soundmini-host-installer-x86_64-pc-windows-msvc.exe),
   затем выберите **Install**.
2. Ответьте на вопросы мастера. Обязателен только каталог с музыкой: в остальных
   вопросах, включая импорт из Яндекс Музыки, достаточно нажать Enter.
3. Выполните `soundmini start`. Команда скачает образ сервера и запустит
   контейнер.
4. Откройте `http://127.0.0.1:8765` на этом компьютере или, например,
   `http://192.168.0.1:8765` на другом устройстве. Если там страница не
   открывается, разрешите порт в брандмауэре Windows.

### Linux

Нужны 64-битный Linux на x64 или ARM64, например Ubuntu, и
[Docker Engine](https://docs.docker.com/engine/install/) с Compose v2. Ваш
пользователь должен запускать `docker` без `sudo`. Не используйте Docker из snap:
он не может прочитать папку настроек.

1. Установите утилиту в `~/.local/bin`. Права root не нужны:

   ```bash
   curl -fsSL https://github.com/northis/soundmini/releases/latest/download/install.sh | sh
   ```

2. Выполните `soundmini init` и ответьте на вопросы. Если команда не найдена,
   войдите в систему заново: оболочка добавляет `~/.local/bin` в `PATH` при входе.
3. Выполните `soundmini start` и откройте `http://<адрес компьютера>:8765`.

Если сервер уже работает через ваш compose-файл, сначала остановите его командой
`docker compose down` в той папке. Его база принадлежит root, поэтому новый
контейнер тоже будет работать от root. Чтобы он работал от вашего пользователя,
смените владельца до `soundmini start`:

```bash
sudo chown -R "$(id -u):$(id -g)" /srv/music
```

Если `DATA_DIR` — другая папка, смените владельца и у неё.

### NAS и любой другой хост с Docker

Этот способ подходит, если вы не хотите ставить утилиту.


Нужен Docker с Compose v2.

1. Скачайте compose-файл в пустой каталог:

   ```bash
   curl -O https://raw.githubusercontent.com/northis/soundmini/master/deploy/docker/docker-compose.yml
   ```

2. Создайте рядом файл `.env`:

   ```ini
   MUSIC_DIR=/srv/music
   SOUNDSAVE_PORT=8765
   ```

3. Запустите контейнер и откройте `http://<адрес компьютера>:8765`:

   ```bash
   docker compose up -d
   ```

Чтобы взять другой порт, например 8080, измените `SOUNDSAVE_PORT` и запустите
контейнер ещё раз. Чтобы сервер отвечал только на одном адресе, например на
адресе VPN, задайте `SOUNDSAVE_BIND_ADDR`.

`docker logs -t soundmini` показывает запросы приложений, сканирование библиотеки
и ошибки. Docker хранит до 30 МБ этого журнала.

По обычному HTTP плеер в браузере работает, но установить PWA и хранить треки
офлайн браузеры разрешают только по HTTPS или на `localhost`.

## Плеер для Windows

Soundmini Player — нативное приложение для Windows. Ему не нужны браузерный
движок и права администратора.

1. Скачайте и запустите
   [`soundmini-player-installer-x86_64-pc-windows-msvc.exe`](https://github.com/northis/soundmini/releases/latest/download/soundmini-player-installer-x86_64-pc-windows-msvc.exe).
   Плеер установится для текущего пользователя.
2. Введите адрес сервера: `192.168.0.1:8765` в локальной сети или
   `music.example.com` для домена. Если вход не нужен, плеер подключится сразу.
   Если сервер закрыт через Cloudflare Access, вход откроется в приватном окне
   браузера, а плеер сохранит токен, зашифровав его через DPAPI.
3. Выберите плейлист и слушайте. Плеер сохраняет прослушанные треки в локальный
   кэш и помнит трек и позицию.

Плеер каждый час проверяет обновления на GitHub; проверку можно запустить и в
настройках. Когда выходит новая версия, в верхней панели и в настройках появляется
кнопка с её номером. Она скачивает новую версию и перезапускает плеер с того же
места.

Интерфейс — на русском или английском. Плеер берёт язык интерфейса Windows, а для
всех остальных языков — английский. Язык и тему можно сменить в окне установки и
в настройках.

Основные события плеер пишет в журнал в папке
`%LOCALAPPDATA%\Soundmini Player\logs`, файлы старше недели удаляет. В настройках
есть кнопка, которая открывает эту папку, и флажок, который отключает журнал.

Если программа уже установлена, установщик сравнивает версии. Ту же версию он
предлагает запустить, более старую — обновить или удалить. Установщик хостовой
утилиты делает так же.

## Плеер для Android

Soundmini для Android играет с выключенным экраном и хранит прослушанные треки на
телефоне. Нужен Android 10 или новее.

1. Скачайте на телефон
   [`soundmini-player-android.apk`](https://github.com/northis/soundmini/releases/latest/download/soundmini-player-android.apk)
   и откройте его. Android один раз попросит разрешить установку из браузера.
2. Введите адрес сервера, как в плеере для Windows. Если сервер закрыт через
   Cloudflare Access, вход откроется в браузере. Приложение хранит токен,
   зашифрованный ключом из Android Keystore.
3. Выберите плейлист и слушайте. Когда приложение попросит разрешить работу в
   фоне, согласитесь: иначе Android может остановить музыку.

Некоторые телефоны закрывают приложения по своим правилам. Если музыка
останавливается с выключенным экраном, посмотрите
[dontkillmyapp.com](https://dontkillmyapp.com/).

Приложение ищет новую версию на GitHub, даже когда оно закрыто. Тогда лаунчер
может показать точку на иконке, а над списком треков появится строка обновления.
Приложение само скачает новую версию, а Android попросит подтвердить установку.

В настройках есть тема, язык, лимит кэша и журнал событий.

## Импорт из Яндекс Музыки

Эта часть необязательна. Без неё в библиотеке только ваши папки, а кнопки
синхронизации нет.

Если заданы ссылка на плейлист и токен, кнопка синхронизации скачивает новые
треки плейлиста в одну папку каталога с музыкой (`MAIN_PLAYLIST`, по умолчанию
`Main`). Остальные папки остаются обычными плейлистами.

В Windows ответьте `y` на вопрос об импорте в `soundmini init`, затем выполните
`soundmini start`. Если у вас только Docker, добавьте значения в `.env` и
запустите контейнер ещё раз:

```ini
PLAYLIST_URL=https://music.yandex.ru/users/USER/playlists/3
YANDEX_TOKEN=...
```

Сервер скачивает из Яндекс Музыки сам. `yt-dlp` и `ffmpeg` в `PATH` Windows нужны
только команде `soundmini sync`: она может взять трек из YouTube Music, если
Яндекс Музыка отдаёт его с битрейтом ниже 320 кбит/с.

## Свой домен через SiteHub

Это альтернатива локальной сети: `https://music.example.com` открывается
откуда угодно, браузер может установить PWA, а Cloudflare Access пускает только
людей из вашего списка. [SiteHub](https://github.com/northis/sitehub/blob/master/README.ru.md) —
шлюз, который добавляет HTTPS и домен; сам Soundmini остаётся таким же, как в
быстром старте.

Нужны сервер Ubuntu с публичным IP-адресом и домен, который использует DNS
Cloudflare.

1. Установите SiteHub на сервер:
   [Быстрый старт](https://github.com/northis/sitehub/blob/master/README.ru.md#быстрый-старт).
2. Подключите к нему Soundmini:

   | Где работает Soundmini | Способ |
   | --- | --- |
   | На том же сервере | [Контейнер](https://github.com/northis/sitehub/blob/master/docs/sites.ru.md), порт `8765` |
   | На машине, доступной серверу по IP | [IP-адрес](https://github.com/northis/sitehub/blob/master/docs/sites.ru.md), например `http://192.168.1.50:8765` |
   | На машине с Windows за NAT | [SoftEther VPN](https://github.com/northis/sitehub/blob/master/docs/vpn.ru.md) |

3. Закройте сайт входом:
   [Закрытые сайты](https://github.com/northis/sitehub/blob/master/docs/access.ru.md).
   Без этого шага вашу библиотеку сможет открыть любой человек в интернете.
4. Откройте `https://music.example.com`. В плеере для Windows введите
   `music.example.com`: вход откроется в браузере.

## Настройка

`soundmini init` хранит настройки в `.env`; другой файл можно передать через
`--env-file`. Пути должны быть абсолютными. Cookies копируются, поэтому исходный
файл потом можно удалить.

- **Windows:** `.env` лежит рядом с установленной программой. Секреты
  (`YANDEX_TOKEN`, `DISCOGS_TOKEN`, `YTDLP_COOKIES_BUNDLE`) хранятся в виде
  `dpapi:<base64>` и зашифрованы через DPAPI.
- **Linux:** `.env`, compose-файл и cookies лежат в `~/.config/soundmini`. Секреты
  **не зашифрованы**: прочитать файлы могут только ваш пользователь и root. Не
  копируйте эту папку туда, где её могут прочитать другие.

```bash
soundmini init                                 # мастер
soundmini init --set music-dir --value "D:/Music"
soundmini init --set site-port --value 8080
soundmini init --set token                     # скрытый ввод
soundmini init --set playlist --value "https://music.yandex.ru/users/USER/playlists/3"
soundmini init --set cookies                   # путь к cookies.txt для yt-dlp
soundmini check-keys                           # проверить ключи, заменить истёкшие
```

Чтобы применить изменения к контейнеру, выполните `soundmini start`.

## Команды

```bash
soundmini                      # справка, состояние, проверка обновлений
soundmini status               # установка, docker/ffmpeg/yt-dlp, контейнер
soundmini doctor               # проверить установку и восстановить недостающее
soundmini sync [--dry-run] [--limit N]
soundmini yt-playlist <url> [--format m4a|opus] [--out DIR]
soundmini tags [--playlist NAME] [--apply] [--no-search] [--no-lyrics]
soundmini scan [--playlist NAME] [--force] [--covers]
soundmini backup [--since YYYY-MM-DD] [--music-dir DIR] [--backup-dir DIR]
soundmini snapshot [--label NAME] [--keep N]
soundmini start [--tag vX.Y.Z] [--quiet]   # скачать образ и запустить контейнер
soundmini update [--rollback] [--force] [--port N] [--quiet]
soundmini install / uninstall
```

На Windows `install` копирует программу и `.env`, создаёт недостающие каталоги из `.env`,
добавляет программу в `PATH`, реестр и меню «Пуск»; `install --allusers` делает
это для всех пользователей. `start` скачивает образ
`ghcr.io/northis/soundmini:v<версия программы>` (или `--tag`) и запускает
контейнер с настройками из `.env`. В compose-файле в `%LOCALAPPDATA%\Soundmini`
или `~/.config/soundmini` секретов нет: токен попадает в контейнер как секрет Docker. `update` скачивает
последнюю версию, заменяет программу и пересоздаёт контейнер из образа той же
версии. `update --rollback` возвращает контейнер, но не утилиту, к предыдущему
образу до следующего `start` или `update`. `SOUNDSAVE_BIND_ADDR` и `SOUNDSAVE_PORT` задают адрес и порт на хосте,
`SOUNDMINI_IMAGE` и `SOUNDMINI_TAG` — другой образ и его тег.

На Linux утилиту ставит `install.sh`, а удаляет `uninstall`; с `--allsettings`
удаляются и настройки. Музыка и база остаются. Контейнер работает от владельца
каталога с музыкой, если данные и настройки принадлежат ему же, иначе от root.

## Сборка

```bash
cargo build --workspace --release
cargo test --workspace
```

Релизы собирает `.github/workflows/release.yml`: тесты, программы для Windows и
Linux и приложение для Android в GitHub Release, образ в ghcr.

### Приложение для Android в форке

Команды для сборки на своём компьютере есть в
[android/AGENTS.md](android/AGENTS.md). Для релиза нужен собственный ключ подписи:

1. Создайте ключ. `keytool` входит в любой JDK и спросит новый пароль:

   ```bash
   keytool -genkeypair -keystore soundmini.p12 -storetype PKCS12 -alias soundmini -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=soundmini"
   ```

2. Добавьте в репозиторий на GitHub два секрета: `ANDROID_KEYSTORE_BASE64` с
   файлом в Base64 и `ANDROID_KEYSTORE_PASSWORD` с паролем.
3. Храните файл и пароль вне репозитория. Без них обновить установленное
   приложение нельзя.

Без секретов релиз выйдет без приложения для Android. Имя пакета строится из
владельца репозитория: `io.github.<владелец>.soundmini`. Такое приложение ставится
рядом с исходным и обновляется из релизов форка. Если имя владельца изменится, для
Android это будет другое приложение.

Soundmini распространяется по [лицензии MIT](LICENSE).
