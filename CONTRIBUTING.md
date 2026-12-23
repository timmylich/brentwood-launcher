# Как помочь проекту

1. Сборка описана в [README.md](README.md), устройство — в [docs/technical.md](docs/technical.md). Для Windows достаточно `.\release.ps1 -Test`.
2. Перед pull request: `cargo fmt --check`, `cargo clippy --all-targets` и `cargo test --locked`.
3. Один pull request — одно изменение. Новую логику сопровождай тестом.
4. Новые импорты Windows сверяй с Windows 7 SP1 x64 и только потом добавляй в `win7-imports.txt`.
5. Заметное игрокам изменение опиши в `assets/changelog.json`.
6. Не добавляй в репозиторий файлы игры, моды, ключи и пароли.

Все адреса лежат в `src/hosts.rs`, цвета и шрифты — в `src/ui.rs`.
