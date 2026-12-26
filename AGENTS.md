# AGENTS.md

`cr-tray` — один Rust-бинарник: трей KDE Plasma показывает лимиты OpenCode Go
и непрочитанные письма. Окна настроек нет: флаги, env и JSON-конфиги.
Целевая среда — Linux/KDE Plasma (Wayland), системный трей.

## Быстрая проверка

```bash
cargo test
cargo clippy --all-targets
cargo run -- --demo --once
```

- `--demo` работает без сети и API-ключа, `--once` печатает снимок и выходит.
  Это же smoke-тест в release CI.
- Один тест: `cargo test opencode_status` или
  `cargo test opencode::tests::parses_three_meters`.
- Тесты не требуют сети: ответ OpenCode Go лежит в
  `tests/fixtures/opencode-usage.json` и вшит через `include_str!`. Отдельных
  интеграционных тестов нет — все `#[cfg(test)]` внутри модулей `src/`.
- Сам трей headless не проверить: нужен `plasmashell`,
  `org.kde.StatusNotifierWatcher` и свободный лок-файл. Для правок иконки:
  `cargo run -- --demo --dump-icons /tmp/cr-icons` и смотреть PPM-файлы.

## Структура

- Монолитный binary crate, без `lib.rs`; `src/main.rs` объявляет модули,
  вручную разбирает аргументы (без clap) и выбирает источник данных.
- `source::Source` — граница между данными и UI. `Demo` и `ApiSource`
  взаимозаменяемы, трей и `--once` видят только `Snapshot`. Меняя снимок,
  обновляйте оба источника.
- `mail.rs` — минимальный IMAP-клиент; `links.rs` — ссылки из конфига для
  пунктов меню; `poll.rs` — фоновый опрос и backoff; `tray.rs` — меню/тултип
  ksni; `icon.rs` — собственная отрисовка иконки; `format.rs` — все
  пользовательские строки.
- `links.json` читается в `main` и передаётся в `CrTray::new`; в меню пункты
  идут последними перед «Выход», подпись — только `name`, клик — `xdg-open
  url`. Записи без `name` или `url` отбрасываются на загрузке.
- `opencode.rs` — лимиты OpenCode Go из
  `https://opencode.ai/inference/go/v1/usage` с `Authorization: Bearer`.
  Конфиг `~/.config/cr-tray/opencode.json` (`key` или `key_file`, `model`,
  `url`, `interval_sec`), кэш и ошибки — как у почты. В `Snapshot` это поле
  `opencode` с метрами `rolling`/`weekly`/`monthly` и пиковыми множителями
  `multipliers` из `https://opencode.ai/inference/go/v1/models`
  (`cost.multipliers` выбранной модели `model`). Время в интерфейсе — по
  Москве (`Europe/Moscow`). В первой строке меню после `мес` выводится
  локальный `прогноз N% (M%/сут)` по `monthly.percent` и `resetsAt`
  (`state::monthly_pace`); это расчёт, а не поле API.
- `openai.rs` — личные лимиты OpenAI (5ч и неделя) из внутреннего endpoint
  Codex CLI `https://chatgpt.com/backend-api/wham/usage`. Токен только
  read-only читается из `~/.codex/auth.json` (`$CODEX_HOME/auth.json`), не
  копируется и не логируется; конфиг `~/.config/cr-tray/openai.json`
  необязателен. Блок показывается только в меню; иконка и тултип остаются за
  OpenCode Go.

## Что легко сломать

- Все пользовательские строки — по-русски, десятичный разделитель — запятая.
  Тесты проверяют точный текст (`format.rs`, `icon.rs`, `source.rs`), поэтому
  при смене подписей правьте и тесты.
- Иконка показывает процент 5-часового лимита OpenCode Go; жёлтая — когда
  осталось меньше 20 % (использовано больше 80 %), красная — при
  `rate-limited` или ошибке опроса. При ошибке сохраняется последнее удачное
  значение. Порог и статус считает `state::opencode_status`, не дублируйте.
- Ошибка почты не должна переводить `Status` в `Error`: показывается последнее
  удачное значение с пометкой «ошибка».
- Ключ OpenCode Go хранится только в `opencode.json`/`key_file` (права 600),
  не передаётся флагами и не логируется. Минимальный интервал опроса — 60 с,
  эндпоинт фиксированный (`https://opencode.ai/inference/go/v1/usage`).
- Пиковые множители и строку «Тариф» считает `state::peak_status` /
  `peak_status_now` по UTC-условиям из `/v1/models`, но показывает время по
  МСК. Строка выводится только в меню; иконку и тултип не трогать.
- Иконка ksni — ARGB32 в сетевом порядке байт (`A,R,G,B`), размеры 22/32/48 px,
  шрифт вшит. Не меняйте порядок каналов и размеры без правки тестов.
- Приоритет настроек: флаги → env → файлы в XDG. Почта по умолчанию —
  `~/.config/cr-tray/mail.json`, OpenCode Go —
  `~/.config/cr-tray/opencode.json`. Минимальный интервал — 60 с.
- Пароли почты хранятся только в `mail.json` (права 600), не передаются
  флагами и не логируются.
- `Cargo.lock` должен быть синхронизирован: release CI собирает `--locked` под
  `x86_64-unknown-linux-musl` и проверяет отсутствие динамических зависимостей.
  Тег `vX.Y.Z` обязан совпадать с версией в `Cargo.toml`; ручной запуск
  workflow даёт только artifact, без релиза.

## Стиль

UTF-8, LF, 4 пробела (`.editorconfig`). Комментарии, doc-комментарии и
README/CHANGELOG — на русском, как в существующих файлах. Пользовательская
документация и полный список флагов — в `README.md`; `docs/rust-toolchain.md`
описывает только установку Rust.
