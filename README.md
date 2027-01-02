# Brentwood Project Launcher

[![Build](https://github.com/timmylich/brentwood-launcher/actions/workflows/build.yml/badge.svg)](https://github.com/timmylich/brentwood-launcher/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/timmylich/brentwood-launcher)](https://github.com/timmylich/brentwood-launcher/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-f8a42a)](LICENSE)

Лаунчер ролевого проекта [Brentwood Project](https://bw-p.net) (GTA San Andreas, SA-MP) для Windows и Linux. Написан на Rust и egui.

![Главная страница лаунчера](docs/home.webp)

**[Скачать для Windows](https://dl.bw-p.net/BWP-Setup.exe)** · [Инструкция](https://bw-p.net/start) · [Все версии](https://github.com/timmylich/brentwood-launcher/releases) · [Telegram](https://t.me/brentwood_official)

## Возможности

- установка готовой сборки игры: свой путь, пауза, продолжение и отмена;
- запуск игры, история ников, выбор сервера;
- новости с фотографиями из [официального канала](https://t.me/brentwood_official) и события проекта;
- чат и диалоги на выбор, бонусные моды с переключателями и точным возвратом исходных файлов;
- настройки CLEO, MoonLoader, ASI, SAMPFUNCS, ModLoader и параметров INI;
- локальные отчёты о сбоях с подсказками и отключением проблемного бонуса;
- в Windows при сбое графики — пробный запуск без настроек GTA, затем без оконного режима с откатом неудачных изменений;
- подписанные обновления и история изменений всех версий в разделе «Настройки → Лаунчер».

![Настройки чата и диалогов](docs/settings.webp)

## Требования

| | |
|---|---|
| Windows | 7 SP1 x64 и новее |
| Linux | x86_64, X11 или Wayland, Wine с поддержкой 32-битных программ |
| Графика | Любая. Без рабочего OpenGL 2.1 лаунчер сам рисует окно на процессоре |
| Диск | 2,9 ГБ для готовой сборки |

Чату и диалогам ImGui нужны [Visual C++ 2015–2022 x86](https://aka.ms/vs/17/release/vc_redist.x86.exe) и DirectX End-User Runtime (June 2010).

### Предупреждение SmartScreen

У установщика пока нет подписи издателя, поэтому Windows может показать «Система Windows защитила ваш компьютер». Скачивай файл только с bw-p.net или из [Releases](https://github.com/timmylich/brentwood-launcher/releases). SHA-256 указан в описании релиза, сверить его можно командой `Get-FileHash BWP-Setup.exe`.

## Сборка

**Windows** (rustup, Python 3.11+, MinGW, NSIS 3):

```powershell
rustup toolchain install nightly-2026-11-15-x86_64-pc-windows-gnu --profile minimal --component rust-src
.\release.ps1 -Test
```

**Linux** (Rust stable, компилятор C, Python 3.11+):

```bash
cargo test --release --locked
cargo build --release --locked
python3 package_linux.py
```

GitHub Actions собирает и проверяет каждое изменение. Как всё устроено и как выпускать версии: [docs/technical.md](docs/technical.md).

| Папка | Что внутри |
|---|---|
| `src/` | код лаунчера, адреса в `hosts.rs`, оформление в `ui.rs` |
| `assets/` | шрифты, иконки, каталог бонусов, список изменений, открытый ключ обновлений |
| `mac/` | скрипт запуска через Wine на macOS и Linux |
| `docs/` | техническое описание |

## Участие и лицензия

Правила — в [CONTRIBUTING.md](CONTRIBUTING.md), об уязвимостях — в [SECURITY.md](SECURITY.md).

Код распространяется по лицензии [MIT](LICENSE). Шрифты, логотип, скриншоты и моды имеют свои условия: [THIRD_PARTY.md](THIRD_PARTY.md). Файлов игры в репозитории нет. Это неофициальный фанатский проект, он не связан с Rockstar Games, Take-Two Interactive, SA-MP и open.mp.
