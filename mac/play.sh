#!/bin/bash
# SFRP для macOS и Linux: Wine + Windows-лаунчер SFRP в отдельной папке и значок для запуска.
#   curl -fsSL https://dl.bw-p.net/play.sh | bash                  — установить / обновить / починить
#   curl -fsSL https://dl.bw-p.net/play.sh | bash -s -- opengl     — графика через OpenGL (на Linux — по умолчанию)
#   curl -fsSL https://dl.bw-p.net/play.sh | bash -s -- vulkan     — графика через Vulkan (на Mac — по умолчанию)
# На dl лежит ещё и как mac.sh — старая ссылка.
# Совместимо с bash 3.2 (штатный в macOS). Всё в функции: оборванная загрузка ничего не выполнит.
set -euo pipefail

OS="$(uname -s)"
WINE_VERSION=11.23
if [ "$OS" = Darwin ]; then
    WINE_URL=https://github.com/Gcenx/macOS_Wine_builds/releases/download/11.23/wine-devel-11.23-macos-x64.tar.xz
    WINE_SHA256=65b8b5c9a3efce2c9048e3f1210d2e16800266fd641b4ed608a74332fad23a40
    WINE_MB=225
    WINE_GLOB='*.app/Contents/Resources/wine/bin/wine'
    ROOT="$HOME/Library/Application Support/SFRP"
    RENDERER=vulkan
else
    # WoW64-сборка: 32-битная игра идёт без 32-битных библиотек в системе.
    WINE_URL=https://github.com/Kron4ek/Wine-Builds/releases/download/11.23/wine-11.23-amd64-wow64.tar.xz
    WINE_SHA256=9f5cda8a0f5f8ca0e08337fd133952ae49f0eddf9f63a6879ccec47cdfcc294d
    WINE_MB=100
    WINE_GLOB='*/bin/wine'
    ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/SFRP"
    RENDERER=gl
fi
APP="$HOME/Applications/SFRP.app"

say() { printf '\n\033[1m%s\033[0m\n' "$*"; }
die() { printf '\n\033[31mОшибка: %s\033[0m\n' "$*" >&2; exit 1; }

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

install_wine() {
    local dir="$ROOT/wine-$WINE_VERSION" archive="$ROOT/wine.tar.xz"
    if ! ls "$dir"/$WINE_GLOB >/dev/null 2>&1; then
        say "Скачиваем Wine $WINE_VERSION (≈ $WINE_MB МБ)…"
        curl -fL --retry 3 --progress-bar -o "$archive" "$WINE_URL" \
            && [ "$(sha256 "$archive")" = "$WINE_SHA256" ] \
            || { rm -f "$archive"; die "не удалось скачать Wine. Проверьте интернет и запустите команду ещё раз."; }
        say "Распаковываем Wine…"
        rm -rf "$dir.new" "$dir"
        mkdir -p "$dir.new"
        tar -xJf "$archive" -C "$dir.new" || die "не удалось распаковать Wine. На Linux проверьте, что установлен пакет xz (xz-utils)."
        mv "$dir.new" "$dir"
        rm -f "$archive"
    fi
    WINE="$(ls "$dir"/$WINE_GLOB | head -1)"
}

create_prefix() {
    local user name
    if [ ! -f "$WINEPREFIX/system.reg" ]; then
        say "Готовим окружение Windows (1–3 минуты)…"
        mkdir -p "$WINEPREFIX"
        "$WINE" wineboot --init </dev/null >>"$LOG" 2>&1 || die "Wine не запустился. Пришлите нам файл $LOG"
        "$(dirname "$WINE")/wineserver" -w
    fi
    # Wine связывает «Документы» и др. с папками системы: игра писала бы туда, а macOS спрашивала бы доступ.
    for user in "$WINEPREFIX"/drive_c/users/*; do
        for name in Desktop Documents Downloads Music Pictures Videos Templates; do
            if [ -L "$user/$name" ]; then rm "$user/$name"; mkdir "$user/$name"; fi
        done
    done
    cat > "$WINEPREFIX/drive_c/sfrp.reg" <<'REG'
REGEDIT4

[HKEY_CURRENT_USER\Software\Wine\Mac Driver]
"RetinaMode"="n"
"LeftOptionIsAlt"="y"
"RightOptionIsAlt"="y"
"WindowsFloatWhenInactive"="none"

[HKEY_CURRENT_USER\Software\Wine\WineDbg]
"ShowCrashDialog"=dword:00000000
REG
    "$WINE" reg import 'C:\sfrp.reg' </dev/null >>"$LOG" 2>&1 || die "Wine не запустился. Пришлите нам файл $LOG"
    rm -f "$WINEPREFIX/drive_c/sfrp.reg"
}

find_launcher() { ls "$WINEPREFIX"/drive_c/users/*/AppData/Local/SFRP/sfrp.exe 2>/dev/null | head -1; }

install_launcher() {
    # Дальше лаунчер обновляет себя сам.
    if [ -z "$(find_launcher)" ]; then
        say "Устанавливаем лаунчер SFRP…"
        # Старый домен — запасной на время переезда.
        curl -fL --retry 3 --progress-bar -o "$WINEPREFIX/drive_c/SFRP-Setup.exe" https://dl.bw-p.net/SFRP-Setup.exe \
            || curl -fL --retry 3 --progress-bar -o "$WINEPREFIX/drive_c/SFRP-Setup.exe" https://dl.sf-rp.com/SFRP-Setup.exe \
            || die "не удалось скачать лаунчер. Запустите команду ещё раз."
        "$WINE" 'C:\SFRP-Setup.exe' /S </dev/null >>"$LOG" 2>&1 || true
        "$(dirname "$WINE")/wineserver" -w
        rm -f "$WINEPREFIX/drive_c/SFRP-Setup.exe"
        [ -n "$(find_launcher)" ] || die "лаунчер не установился. Пришлите нам файл $LOG"
    fi
}

# $1 — куда записать скрипт запуска лаунчера
create_starter() {
    {
        printf '#!/bin/bash\n'
        printf 'ROOT=%q\nWINE=%q\nRENDERER=%q\n' "$ROOT" "$WINE" "$RENDERER"
        if [ -n "${LOCPATH:-}" ]; then printf 'export LOCPATH=%q\n' "$LOCPATH"; fi
        cat <<'RUN'
export WINEPREFIX="$ROOT/prefix" WINEDEBUG=fixme-all LC_ALL=ru_RU.UTF-8
export WINEDLLOVERRIDES="mscoree,mshtml=;winemenubuilder.exe=d;d3d9=b"
export WINE_D3D_CONFIG="renderer=$(cat "$ROOT/renderer" 2>/dev/null || echo "$RENDERER");csmt=0x1;VideoMemorySize=2048"
export MVK_CONFIG_RESUME_LOST_DEVICE=1
for exe in "$WINEPREFIX"/drive_c/users/*/AppData/Local/SFRP/sfrp.exe; do
    cd "$(dirname "$exe")" && exec "$WINE" "$exe" >"$ROOT/wine.log" 2>&1
done
RUN
    } > "$1"
    chmod +x "$1"
}

create_mac_app() {
    mkdir -p "$APP/Contents/MacOS"
    cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>SFRP</string>
<key>CFBundleIdentifier</key><string>com.sf-rp.launcher</string>
<key>CFBundleExecutable</key><string>SFRP</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
</dict></plist>
PLIST
    create_starter "$APP/Contents/MacOS/SFRP"
}

create_linux_app() {
    local apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    create_starter "$ROOT/start.sh"
    mkdir -p "$apps"
    cat > "$apps/sfrp-wine.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=SFRP
Comment=GTA San Andreas RolePlay
Exec="$ROOT/start.sh"
Icon=applications-games
Categories=Game;
Terminal=false
DESKTOP
}

# Без русской локали Wine возьмёт не ту кодировку, и чат SA:MP будет нечитаемым. Собираем её в своей папке, без root.
linux_locale() {
    if locale -a 2>/dev/null | grep -qiE '^ru_RU\.utf-?8$'; then return; fi
    mkdir -p "$ROOT/locale"
    if [ -d "$ROOT/locale/ru_RU.UTF-8" ] || localedef -i ru_RU -f UTF-8 "$ROOT/locale/ru_RU.UTF-8" >>"$LOG" 2>&1; then
        export LOCPATH="$ROOT/locale"
    else
        say "В системе нет русской локали ru_RU.UTF-8: русский текст в чате может не читаться. Включите её в настройках языка и повторите команду."
    fi
}

main() {
    [ "$(id -u)" != 0 ] || die "запускайте без sudo."
    case "$OS" in
        Darwin) [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 13 ] || die "нужна macOS 13 Ventura или новее." ;;
        Linux)
            [ "$(uname -m)" = x86_64 ] || die "нужен 64-битный процессор Intel или AMD (x86_64)."
            [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || die "запустите команду в терминале на рабочем столе, а не по SSH."
            ;;
        *) die "этот установщик — для macOS и Linux." ;;
    esac

    mkdir -p "$ROOT"
    case "${1:-}" in
        opengl) echo gl > "$ROOT/renderer" ;;
        vulkan) echo vulkan > "$ROOT/renderer" ;;
        '') ;;
        *) die "неизвестный параметр: $1" ;;
    esac

    if [ "$OS" = Darwin ] && [ "$(uname -m)" = arm64 ] && ! arch -x86_64 /usr/bin/true 2>/dev/null; then
        say "Нужна Rosetta 2 от Apple. Прочитайте условия и введите A, чтобы согласиться."
        softwareupdate --install-rosetta </dev/tty || die "Rosetta 2 не установлена."
    fi

    export WINEPREFIX="$ROOT/prefix" WINEDEBUG=fixme-all WINEDLLOVERRIDES="mscoree,mshtml=;winemenubuilder.exe=d"
    LOG="$ROOT/install.log"
    : > "$LOG"
    # Чат SA:MP — в кодировке Windows-1251, Wine выбирает её по локали.
    if [ "$OS" = Linux ]; then linux_locale; fi
    export LC_ALL=ru_RU.UTF-8

    if [ -z "$(find_launcher)" ] && [ "$(df -Pk "$HOME" | awk 'NR==2 {print $4}')" -lt 7340032 ]; then
        die "нужно не меньше 7 ГБ свободного места."
    fi

    install_wine
    create_prefix
    install_launcher
    if [ "$OS" = Darwin ]; then
        create_mac_app
        say "Готово! Открываем SFRP. Дальше запускайте его из папки «Программы» в домашней папке или через Spotlight (⌘ + пробел → SFRP)."
        open "$APP"
    else
        create_linux_app
        say "Готово! Открываем SFRP. Дальше запускайте его из меню приложений."
        nohup "$ROOT/start.sh" >/dev/null 2>&1 </dev/null &
    fi
}

main "$@"
