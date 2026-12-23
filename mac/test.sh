#!/bin/bash
# Проверка логики play.sh без Mac и Linux: системные команды и Wine — заглушки.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"; t="$(mktemp -d)"; trap 'rm -rf "$t"' EXIT
mkdir -p "$t/bin" "$t/home one"
stub() { printf '#!/bin/bash\n%s\n' "$2" > "$t/bin/$1"; chmod +x "$t/bin/$1"; }
stub uname '[ "$1" = -m ] && echo x86_64 || echo "${FAKE_OS:-Darwin}"'
stub sw_vers 'echo 14.5'
stub id 'echo 501'
stub df 'echo H; echo "d 1 1 ${FREE:-99999999} 1% /"'
stub open 'echo "open $1" >> "$T/calls"'
stub curl 'while [ $# -gt 1 ]; do [ "$1" = -o ] && out="$2"; shift; done; echo "curl $1" >> "$T/calls"; echo x > "$out"'
stub sha256sum 'echo "${SHA:-$([ "${FAKE_OS:-}" = Linux ] && echo 9f5cda8a0f5f8ca0e08337fd133952ae49f0eddf9f63a6879ccec47cdfcc294d || echo 65b8b5c9a3efce2c9048e3f1210d2e16800266fd641b4ed608a74332fad23a40)}  f"'
stub locale 'echo "${LOCALES:-C}"'
stub localedef '[ -z "${NOLOCALE:-}" ] && mkdir -p "$5"'
stub nohup 'echo "nohup $1" >> "$T/calls"'
stub tar 'd="$4/Wine Devel.app/Contents/Resources/wine/bin"; [ "${FAKE_OS:-}" = Linux ] && d="$4/wine-11.23-amd64-wow64/bin"; mkdir -p "$d"; cp "$T/bin/fakewine" "$d/wine"; printf "#!/bin/bash\n" > "$d/wineserver"; chmod +x "$d"/*'
stub fakewine 'echo "wine $* | $LC_ALL | ${WINE_D3D_CONFIG:-} | ${LOCPATH:-}" >> "$T/calls"; u="$WINEPREFIX/drive_c/users/me"
case "$1" in wineboot) mkdir -p "$u"; touch "$WINEPREFIX/system.reg";; *Setup.exe) mkdir -p "$u/AppData/Local/SFRP"; touch "$u/AppData/Local/SFRP/sfrp.exe";; esac'
run() { : > "$t/calls"; T="$t" HOME="$t/home one" PATH="$t/bin:$PATH" "$@"; }
has() { grep -qF -- "$1" "$t/calls" || { echo "FAIL: нет «$1»"; cat "$t/calls"; exit 1; }; }
hasnt() { ! grep -qF -- "$1" "$t/calls" || { echo "FAIL: лишнее «$1»"; exit 1; }; }

! FREE=100 run bash "$here/play.sh" >/dev/null 2>&1 || { echo "FAIL: место"; exit 1; }
! SHA=bad run bash "$here/play.sh" >/dev/null 2>&1 || { echo "FAIL: контрольная сумма"; exit 1; }
hasnt 'wine '
run bash "$here/play.sh" >/dev/null; has 'github.com/Gcenx'; has 'wineboot --init | ru_RU.UTF-8'; has 'Setup.exe /S'; has 'open '
app="$t/home one/Applications/SFRP.app/Contents/MacOS/SFRP"
run "$app"; has 'sfrp.exe | ru_RU.UTF-8 | renderer=vulkan;'
run bash "$here/play.sh" opengl >/dev/null; hasnt 'curl '; hasnt 'wineboot'
run "$app"; has 'renderer=gl;'
! run bash "$here/play.sh" nope >/dev/null 2>&1 || { echo "FAIL: параметр"; exit 1; }

# Linux
rm -rf "$t/home one"; mkdir "$t/home one"
export FAKE_OS=Linux DISPLAY=:0; unset XDG_DATA_HOME WAYLAND_DISPLAY
root="$t/home one/.local/share/SFRP"
! DISPLAY= run bash "$here/play.sh" >/dev/null 2>&1 || { echo "FAIL: без рабочего стола"; exit 1; }
run bash "$here/play.sh" >/dev/null; sleep 1
has 'Kron4ek'; hasnt 'Gcenx'; has 'Setup.exe /S'; has "nohup $root/start.sh"; hasnt 'open '
grep -qF "Exec=\"$root/start.sh\"" "$t/home one/.local/share/applications/sfrp-wine.desktop"
run "$root/start.sh"; has "sfrp.exe | ru_RU.UTF-8 | renderer=gl;"; has "| $root/locale"
LOCALES=ru_RU.utf8 run bash "$here/play.sh" vulkan >/dev/null; hasnt 'curl '
run "$root/start.sh"; has 'renderer=vulkan;'; hasnt "| $root/locale"
rm -rf "$root/locale"; NOLOCALE=1 run bash "$here/play.sh" | grep -q 'нет русской локали' || { echo "FAIL: предупреждение о локали"; exit 1; }
echo OK
