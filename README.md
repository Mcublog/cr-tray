# cr-tray

Лимиты OpenCode Go, OpenAI и непрочитанные письма в системном трее KDE Plasma
(Wayland).

Иконка показывает процент 5-часового лимита OpenCode Go числом прямо на
значке; тултип и меню — 5-часовой, недельный и месячный лимиты со временем
сброса, а также непрочитанные письма в настроенных ящиках. В меню также
показываются текущий пиковый тариф модели (множитель ×2 у DeepSeek в
будние часы) и личные лимиты OpenAI (5 часов и неделя) отдельной строкой.
Время в интерфейсе — по Москве. Данные обновляются в фоне раз в минуту,
почта, лимиты OpenCode Go и OpenAI — раз в пять минут.

Без окна настроек: всё задаётся флагами, переменными окружения и JSON-конфигами
почты, лимитов и ссылок.

История изменений — в [CHANGELOG.md](CHANGELOG.md).

## Готовый бинарь

Статическая сборка (musl) собирается в GitHub Actions и лежит в релизах:
x86_64 Linux, без внешних зависимостей, работает на Ubuntu 22.04 и новее.

```bash
mkdir -p ~/.local/bin
curl -L -o ~/.local/bin/cr-tray \
  https://github.com/Mcublog/cr-tray/releases/latest/download/cr-tray-x86_64-unknown-linux-musl
chmod +x ~/.local/bin/cr-tray
cr-tray --demo --once     # проверка: печатает снимок на фейковых данных
```

Рядом с бинарём в релизе лежит `*.sha256` для проверки контрольной суммы.
Файл из artifact'а Actions (а не из релиза) приходит без бита исполнения —
после скачивания нужен `chmod +x`.

Релиз собирает `.github/workflows/release.yml`: по пушу тега `v*` (ручной
запуск даёт только artifact, без релиза). Версия в `Cargo.toml` должна
совпадать с тегом — `v0.5.0` для `version = "0.5.0"`, иначе сборка упадёт.

## Сборка

```bash
rustup default stable
cargo build --release
```

Бинарник: `target/release/cr-tray`. Внешних зависимостей нет — шрифт вшит,
TLS через rustls.

## Лимиты OpenCode Go

Иконка показывает процент 5-часового лимита (`3%`), меню — строку
`OpenCode Go: 5ч 3% · нед 1% · мес 0%`, клик по ней открывает консоль Go.
Тултип и `--once` показывают все три метра со временем сброса.

Данные берутся из `GET https://opencode.ai/inference/go/v1/usage` с заголовком
`Authorization: Bearer <ключ>`. Ответ содержит три метра: `rolling` (5 часов),
`weekly` и `monthly`; `percent` — доля израсходованного лимита, `status` —
`ok` или `rate-limited`, `resetsAt` — время сброса в UTC (в интерфейсе
показывается локальное время).

Конфиг `~/.config/cr-tray/opencode.json` (права `600`):

```bash
mkdir -p ~/.config/cr-tray
cat > ~/.config/cr-tray/opencode.json <<'EOF'
{
  "key": "oc_sk_...",
  "model": "deepseek-v4.1-flash",
  "url": "https://opencode.ai/console/go",
  "interval_sec": 300
}
EOF
chmod 600 ~/.config/cr-tray/opencode.json
```

* `key` — персональный ключ OpenCode из консоли
  (`https://opencode.ai/console/.../keys`), можно вместо него указать
  `key_file` с путём к файлу, содержащему ключ.
* `model` — модель для расчёта пиковых множителей стоимости; по умолчанию
  `deepseek-v4.1-flash`. Множители берутся из
  `GET https://opencode.ai/inference/go/v1/models` (`cost.multipliers`).
* `url` — страница консоли, открывается по клику; по умолчанию
  `https://opencode.ai/console/go`.
* `interval_sec` — период опроса, по умолчанию 300 и не меньше 60.

Пиковые часы показываются строкой в меню (время по МСК):

* `Тариф: ×2 до 07:00` — сейчас действует множитель;
* `Тариф: обычный · ×2 с 09:00` — следующий пиковый период (для выходных —
  например, `×2 с пн 04:00`).

Иконка и тултип строку про тариф не показывают.

Ошибка OpenCode Go показывается последним удачным значением с пометкой
`· ошибка` (при первом сбое — `—`), ключ в журнал не пишется. Выключить опрос
можно флагом `--no-opencode`.

## Личные лимиты OpenAI (ChatGPT Business / Codex)

Если вы вошли в Codex CLI (`~/.codex/auth.json` или `$CODEX_HOME/auth.json`),
трей показывает личные лимиты 5-часового и недельного окна в меню отдельной
строкой:

```
OpenAI: 5ч 16% · нед 71%
Сброс: 5ч 24.12 00:37 · нед 27.12 11:09
```

Клик по строке открывает страницу лимитов
`https://chatgpt.com/codex/settings/usage`. Иконка и тултип остаются за
OpenCode Go; OpenAI туда не попадает.

Данные берутся из `GET https://chatgpt.com/backend-api/wham/usage` с
заголовками `Authorization: Bearer <access_token>` и
`ChatGPT-Account-Id: <account_id>` из `auth.json` — это тот же запрос,
который использует Codex CLI для `/status`. Токен только читается из файла
Codex CLI: трей его не копирует, не логирует и не обновляет. Если токен
истёк (`HTTP 401`), в меню остаётся последнее удачное значение с пометкой
`· ошибка` и текстом ошибки; запустите `codex` или войдите заново.

Endpoint внутренний и не является публичным контрактом OpenAI — он может
измениться. Официальный `Codex Enterprise Analytics API` требует workspace
Admin key и роли Owner/Admin, для обычного участника он недоступен.

Конфиг `~/.config/cr-tray/openai.json` необязателен: без него берутся
значения по умолчанию, если найден `~/.codex/auth.json`:

```json
{
  "auth_file": "/home/user/.codex/auth.json",
  "url": "https://chatgpt.com/codex/settings/usage",
  "interval_sec": 300
}
```

* `auth_file` — путь к `auth.json` Codex CLI; по умолчанию
  `$CODEX_HOME/auth.json` или `~/.codex/auth.json`.
* `url` — страница, которая открывается по клику на строку OpenAI.
* `interval_sec` — период опроса, по умолчанию 300 и не меньше 60.

Файла `openai.json` и `auth.json` нет — блок OpenAI просто скрыт. Выключить
опрос можно флагом `--no-openai`.

## Почта Mail.ru и Яндекса

Непрочитанные письма показываются строками вида `me@mail.ru: 3` в меню и
тултипе. Если хотя бы в одном ящике есть непрочитанные, на иконке появляется
маленький конверт, а процент лимита сдвигается вниз и немного уменьшается.

Публичного HTTP API для чтения почты у Mail.ru и Яндекса нет, поэтому трей
ходит по IMAP. Обычный пароль не подойдёт — нужен **пароль приложения**.

### Пароль приложения

* **Mail.ru:** Настройки → Все настройки → Безопасность → Пароли для внешних
  приложений → Создать → «Полный доступ к Почте».
* **Яндекс:** Почтовые программы → включить «С сервера imap.yandex.ru по
  протоколу IMAP» и «Пароли приложений и OAuth-токены», затем создать пароль
  на `passport.yandex.ru/security/app-passwords`.

### Конфиг

Файл `~/.config/cr-tray/mail.json`, права `600`:

```bash
mkdir -p ~/.config/cr-tray
cat > ~/.config/cr-tray/mail.json <<'EOF'
{
  "interval_sec": 300,
  "accounts": [
    {
      "name": "Работа",
      "login": "me@mail.ru",
      "password": "app-password",
      "url": "https://e.mail.ru/inbox/"
    },
    {
      "name": "Яндекс",
      "login": "me@yandex.ru",
      "password": "app-password"
    }
  ]
}
EOF
chmod 600 ~/.config/cr-tray/mail.json
```

* Ящиков может быть любое количество; строки в меню идут в порядке файла.
* `name` необязателен: без него показывается `login`.
* `interval_sec` — период опроса IMAP, по умолчанию 300 секунд, минимум 60.
* `host` — переопределить сервер. По умолчанию `imap.mail.ru` для
  `mail.ru`/`inbox.ru`/`list.ru`/`bk.ru` и `imap.yandex.ru` для
  `yandex.ru`/`ya.ru`/`narod.ru`. Для корпоративной почты на Яндекс 360
  (домен вида `company.ru`) укажите `"host": "imap.yandex.ru"` вручную.
* `url` — ссылка, которая открывается по клику на строку ящика в меню.
  По умолчанию `https://e.mail.ru/inbox/` для Mail.ru и
  `https://mail.yandex.ru/` для Яндекса.
* `folder` — папка, по умолчанию `INBOX`.

Файла нет — почта выключена, остальное работает как раньше. Если права файла
шире `600`, в журнал попадёт предупреждение. После правки конфига:
`systemctl --user restart cr-tray`.

Ошибка почты не красит иконку в красный: в меню остаётся последнее удачное
значение с пометкой «ошибка».

## Ссылки в меню

В меню можно добавить свои пункты: в подписи видно только имя, по клику
открывается ссылка в браузере. Ссылки задаются в
`~/.config/cr-tray/links.json`:

```bash
mkdir -p ~/.config/cr-tray
cat > ~/.config/cr-tray/links.json <<'EOF'
{
  "links": [
    { "name": "Дашборд", "url": "https://example.com/usage" },
    { "name": "Документация", "url": "https://example.com/docs" }
  ]
}
EOF
```

* Пункты идут в конце меню, перед «Выход», в порядке из файла; общего
  заголовка у них нет.
* Ссылок может быть любое количество. Файла нет — пунктов в меню нет.
* Строки с пустыми `name` или `url` пропускаются.
* Битый JSON — ошибка при старте; после правки конфига:
  `systemctl --user restart cr-tray`.

## Запуск

```bash
./target/release/cr-tray
```

Левый клик по иконке открывает меню: лимиты OpenCode Go, личные лимиты
OpenAI, строки почты, ссылки из `links.json`, «Выход». Клик по строке ящика
открывает его веб-почту в браузере (адрес задаётся полем `url`); клик по
своей ссылке — её адрес; клик по строке OpenAI — страницу лимитов.

Один экземпляр на сессию: лок-файл `$XDG_RUNTIME_DIR/cr-tray.lock` не даёт
запустить второй трей.

## Автозапуск через systemd

Бинарник — в `~/.local/bin`, настройки — в `~/.config/cr-tray` (не в
`~/.local/bin`: это каталог для исполняемых файлов, а конфиги принято держать
в XDG-каталоге, и так их не затрёт переустановка бинарника).

```bash
# 1. бинарник
install -Dm755 target/release/cr-tray ~/.local/bin/cr-tray

# 2. настройки: конфиги с правами 600
mkdir -p ~/.config/cr-tray

# 3. юнит + запуск
./scripts/install-service.sh
```

Скрипт создаёт `~/.config/systemd/user/cr-tray.service` и
`~/.config/cr-tray/env` (шаблон), делает `daemon-reload` и
`enable --now`. Проверка и удаление:

```bash
./scripts/install-service.sh status
./scripts/install-service.sh uninstall
```

Юнит привязан к `plasma-workspace.target` (в Plasma 6 он активен в
systemd-сессии пользователя), поэтому поднимается вместе с рабочим столом и
перезапускается через 5 с, если трей упал на старте.

Прочие настройки в `~/.config/cr-tray/env`, по одной строке `ИМЯ=значение`:

```
CR_INTERVAL=60
# CR_MAIL_CONFIG=/home/user/.config/cr-tray/mail.json
# CR_MAIL_INTERVAL=300
# CR_OPENCODE_CONFIG=/home/user/.config/cr-tray/opencode.json
# CR_OPENAI_CONFIG=/home/user/.config/cr-tray/openai.json
# CR_LINKS_CONFIG=/home/user/.config/cr-tray/links.json
```

После правки env: `systemctl --user restart cr-tray`. После обновления
бинарника — то же самое.

## Флаги

```
--once                    напечатать снимок в stdout и выйти (без трея)
--interval <SEC>          период опроса, секунды (по умолчанию 60)
--mail-config <PATH>      конфиг почты (по умолчанию ~/.config/cr-tray/mail.json)
--mail-interval <SEC>     период опроса IMAP в секундах (по умолчанию 300)
--no-mail                 не опрашивать почту
--opencode-config <PATH>  конфиг лимитов OpenCode Go (по умолчанию ~/.config/cr-tray/opencode.json)
--no-opencode             не опрашивать лимиты OpenCode Go
--openai-config <PATH>    конфиг лимитов OpenAI (по умолчанию ~/.config/cr-tray/openai.json)
--no-openai               не опрашивать лимиты OpenAI
--links-config <PATH>     конфиг ссылок в меню (по умолчанию ~/.config/cr-tray/links.json)
--demo                    фейковые данные, без сети и ключа
--demo-state ok|warn|error  фиксированное состояние иконки
--demo-cycle              переключать состояния каждые 5 секунд
--dump-icons <DIR>        сохранить пиксмапы иконок в PPM и выйти
-h, --help                справка
```

Окружение: `CR_INTERVAL`, `CR_MAIL_CONFIG`, `CR_MAIL_INTERVAL`,
`CR_OPENCODE_CONFIG`, `CR_OPENAI_CONFIG`, `CR_LINKS_CONFIG`. Флаги приоритетнее.

## Иконка

| Состояние | Вид | Когда |
|---|---|---|
| норма | зелёный фон | использовано не больше 80 % 5-часового лимита |
| осталось мало | жёлтый фон | осталось меньше 20 % 5-часового лимита |
| лимит или ошибка | красный фон, белое кольцо | `rate-limited` или ошибка опроса; показаны последние удачные цифры |

Подпись — процент 5-часового лимита: `3%`, `42%`, `100%`.

Если есть непрочитанные письма, по центру сверху рисуется маленький
конверт, а процент сдвигается вниз и немного уменьшается. Нет писем или почта
не настроена — иконка прежняя.

## Проверка без трея

```bash
cr-tray --once
```

```
OpenCode Go:
  5ч: 3% · сброс 20.12 21:36
  Нед: 1% · сброс 21.12 03:00
  Мес: 0% · сброс 20.01 16:34
  Обновлено: 18:27
OpenAI:
  5ч: 16% · сброс 24.12 00:37
  Нед: 71% · сброс 27.12 11:09
  Обновлено: 18:27
  Почта:
    me@mail.ru: 3
    me@yandex.ru: 12
```

## Если что-то не работает

* **Иконки нет.** Проверьте, что `plasmashell` запущен и в D-Bus есть
  `org.kde.StatusNotifierWatcher`:
  `busctl --user list | grep -i StatusNotifier`.
* **«Лимиты не настроены».** Нужен `~/.config/cr-tray/opencode.json` с ключом
  `key` или `key_file`. При ошибке `HTTP 401` ключ отозван или просрочен —
  создайте новый в консоли OpenCode; `HTTP 403` — у рабочего пространства нет
  активной подписки Go.
* **OpenAI: «токен Codex истёк».** Трей не обновляет `auth.json` сам — запустите
  `codex` (он обновит токен) или войдите заново (`codex login`). Если блока
  OpenAI нет совсем, проверьте, что существует `~/.codex/auth.json` или что
  `auth_file` в `openai.json` указывает на него.
* **«неверный логин или пароль приложения».** Для IMAP нужен пароль
  приложения, а не обычный пароль от почты. У Яндекса также должен быть
  включён доступ по IMAP в настройках «Почтовые программы».
* **Почта не появилась в меню.** Проверьте, что `~/.config/cr-tray/mail.json`
  существует и в `accounts` есть хотя бы один ящик. Файл разбирается как JSON:
  лишняя запятая или комментарий — ошибка при старте.
* **Ссылок в меню нет.** Проверьте `~/.config/cr-tray/links.json`: он должен
  существовать, содержать непустой массив `links` и быть валидным JSON.
* **Конверта нет, хотя письма есть.** Счётчик показывает только папку `INBOX`
  (или `folder` из конфига) и обновляется раз в 5 минут. Ошибку ящика видно в
  меню и `cr-tray --once`.
* **Второй экземпляр отказывается стартовать.** Это норма: один трей на
  сессию. Удалите `$XDG_RUNTIME_DIR/cr-tray.lock`, если процесс уже не жив.
* **Сервис перезапускается по кругу.** Смотрите
  `journalctl --user -u cr-tray -n 30`: чаще всего это ошибка разбора
  `opencode.json` или `mail.json`.

## Тесты

```bash
cargo test
cargo clippy --all-targets
```

Фикстуры в `tests/fixtures/` — примеры ответов API лимитов OpenCode Go и
личных лимитов OpenAI.
