# Technical notes

The installer places the launcher in `%LOCALAPPDATA%\SFRP`. The internal name `sfrp` is kept in file names, the AppUserModelID and the registry so that existing installs update in place. Uninstall keeps the profile and the game. Every host lives in `src/hosts.rs`: `*.bw-p.net` is tried first and `*.sf-rp.com` is the fallback during the domain move. Signatures and pinned hashes apply to both.

## Play

On Home, click the server address below the nickname to edit the address and optional password. Choose Сбросить IP и пароль, then Сохранить to restore play.bw-p.net:7777 and clear the password. Play remembers valid nicknames locally. Type to filter suggestions or open the dropdown to see all saved names and remove entries with ×. Use 3–24 ASCII letters, digits, and `_ [ ] ( ) . $ @ =`. Left/Right and Tab cycle through Home, News and Settings outside text fields and dialogs. Up/Down select a section in Settings. Esc closes the open popup, dialog or configuration list, returns from Settings to the previous page, or returns from News to Home. Hover to pause the three latest stories on Home. News fits three fixed-width columns in a wide window.

Choose an existing GTA SA folder with gta_sa.exe and samp.dll or select Стандартная сборка. Type the full path of a **new** game folder or use Обзор to select its parent and append GTA_CORP. Check the path and free space before Подтвердить и скачать. Allow 3.2 GiB. Existing folders, including empty ones, are left alone. Spaces and Cyrillic are supported. Keep the path within 180 UTF-16 units to leave room for game files and legacy plugins. The folder button opens your game directory once selected. Change it under Settings.

Пауза keeps the partial ZIP. Reopen the launcher and click Продолжить to resume. Отменить also works during extraction. Сохранить leaves the archive available when you confirm the same destination again. Удалить removes the launcher's partial file. Extraction starts over from the verified ZIP. The launcher verifies SHA-256 before extracting into a staging directory and renames it only after checking the game files.

The bundled game includes the master-script. For other builds install MoonLoader, SAMPFUNCS, ModLoader and mimgui first, then select the script installation button. The bundled Lua and MoonAdditions files are copied into moonloader. Use /sfrp in game for tint, handling, skins, vehicles and mapping. Server support is required. Close the game before editing configuration. The first edit creates a .sfrp.bak file. Optional CLEO, Lua, ASI and SAMPFUNCS toggles rename files with a .disabled suffix. Settings has separate CLEO, MoonLoader, ASI, SAMPFUNCS and ModLoader sections. Возможности сборки shows component paths, including recognized ASI Loader installations. The active ModLoader profile determines which packages load.

Настройки → Бонусы downloads a mod on first use, checks its SHA-256 and switches it on or off while the game is closed. Overwritten files are kept in `.sfrp-bonus` inside the game folder and restored exactly. Files you changed are copied to `.sfrp-bonus/changed`. Mutually exclusive mods are switched after a confirmation. Maintainers rebuild the packs and `assets/bonus.json` with `package_bonus.py`. It needs the audited catalogue and the original mods (`BONUS_DIR`), which are not published.

Настройки → Чат и диалоги switches between the standard SA:MP windows, ImGui dialogs, Chat++ and the ImGui chat. The standard build carries these packs in `.sfrp-bonus/packs`, so they work offline.

Under Настройки → ModLoader, close the game and toggle package folders or set a priority from 1 to 100. Higher numbers win conflicts. The default is 50. The launcher edits the selected profile in modloader/modloader.ini and leaves folder names intact. Enabling a package with priority 0 restores priority 50. Profile-wide exclusions, inherited rules and wildcard ignores can make a package read-only.

Under Настройки → Параметры модов, close the game before editing. Drag a number or click to type and press Enter. Click a color swatch to edit RGB and, where available, opacity. The launcher keeps the original channel layout and range. Changes save on toggle, drag release or input confirmation and preserve comments and formatting.

The first edit saves the original file as .sfrp.bak. Click the arrow beside a changed parameter to restore its original value. Сбросить всё asks for confirmation and restores the displayed parameters of that file with available originals. Reopen Settings to rescan after external edits. Use Конфигурация for manual editing.

Play uses the [official open.mp 1.7.0 CLI](https://github.com/openmultiplayer/launcher/blob/v1.7.0/src-tauri/src/cli.rs) in SA:MP compatibility mode with `--no-omp` (8.3 MiB). Its [name validation](https://github.com/openmultiplayer/launcher/blob/v1.7.0/src-tauri/src/validation.rs) accepts only letters, digits, `_` and square brackets. Names with `( ) . $ @ =` use [SampConsoleLauncher 1.1.0](https://github.com/RinatNamazov/SampConsoleLauncher/releases/tag/v1.1.0) (7 KiB ZIP). Helpers are downloaded on demand and checked against pinned sizes and SHA-256 digests. SFRP checks the client exit code, matches its gta_sa.exe child to the selected folder and waits for a visible game window. Heavily modded games can take a minute to start. On Windows, a startup exit before a visible window is retried once unchanged. If that fails too, up to two repair attempts follow a graphics failure. ModLoader must have opened MODELS\GTA3.IMG without a later Loading default or an unhandled exception. A detach crash can otherwise obscure the graphics failure. First the launcher moves gta_sa.set in the redirected Documents folder to gta_sa.set.sfrp-pending. If that fails to help, the original is restored before trying without the managed window bonus. Stop cancels further retries. No mod is downloaded for recovery.

A stable window keeps the successful change. To undo a settings reset, close GTA, move any new gta_sa.set aside and rename the indicated gta_sa.set.bak-* copy to gta_sa.set. Re-enable window mode under Настройки → Бонусы. An interrupted settings trial is rolled back before the next Play, preserving any generated settings in a separate trial copy. The bonus trial uses the normal rollback journal until the window is stable.

While the game is running, Остановить asks for confirmation before terminating that process. Game startup does not confirm a server login. For errors, hover over the status and check launch.log and omp-launcher.log under %LOCALAPPDATA%\SFRP. The server password is passed to the client process and may be visible to local process inspection. It is never saved in profile.json.

For startup diagnostics, launch.log records file checks, IPv4 lookup, helper preparation and exit, game window detection and total launch time. Play checks the selected executables and bundled script files. The full game ZIP is verified only during installation.

## Linux

Extract the Linux tarball to a user-writable location with `mkdir -p ~/.local && tar -xzf sfrp-1.1.0-linux-x86_64.tar.gz -C ~/.local`. Run `~/.local/bin/sfrp`. The desktop entry expects `~/.local/bin` on the desktop session's PATH. Keep the name `sfrp` for binary updates. Config and launch helpers live under `$XDG_CONFIG_HOME/sfrp` (default `~/.config/sfrp`).

Use an X11 or Wayland desktop with OpenGL and a desktop portal for the folder picker. Install Wine with support for 32-bit Windows programs. Настройки → Лаунчер detects `wine` on PATH and accepts absolute paths for the runner and prefix. The default prefix is the wine subdirectory of the config directory. For Proton, select the executable named `proton` and specify the compatdata directory containing `pfx`. The Steam path defaults to `~/.steam/steam` or set `STEAM_COMPAT_CLIENT_INSTALL_PATH`. Keep the Wine Z: mapping to the Linux root. The launcher monitors the selected gta_sa.exe mapping through /proc. Stop sends SIGTERM to that process. Window detection and launch.log diagnostics described above are Windows-specific.

Build on x86_64 Linux with Rust stable and a C toolchain (Ubuntu build-essential). Run `cargo test --release --locked`, `cargo build --release --locked`, then `python3 package_linux.py` with Python 3.11+. Set `TMPDIR` to a writable directory with 3.2 GiB free to run the local archive test.

## Windows build and package

Use a Windows x64 host with rustup, Python 3.11+, MinGW with dlltool, windres and a C compiler, plus Unicode NSIS 3 on PATH. The project selects Rust's bundled LLD. If a `work` directory with a local toolchain exists, release.ps1 prefers it.

```powershell
rustup toolchain install nightly-2026-11-15-x86_64-pc-windows-gnu --profile minimal --component rust-src
.\release.ps1 -Test
```

The script rebuilds std for x86_64-win7-windows-gnu, checks every static import with check_imports.py, copies the checked EXE to target/release/sfrp.exe and builds dist/BWP-Setup.exe. A normal Windows Rust target can introduce Windows 10 imports. Review new symbols against Windows 7 SP1 x64 exports before adding to win7-imports.txt. The optional `-- --include-ignored` tests need a signed dist/launcher.json, network access and work/game.zip with TEMP on the same volume.

## Sign and release

For both platforms pass `-LinuxBinary path/to/sfrp` alongside `-SignUpdate`. Publish the versioned raw Linux executable and the tarball before launcher.json. The manifest keeps the original Windows payload and signature at top level and adds an independently signed linux_x86_64 envelope. Its signed payload also identifies the platform. Omitting the Linux binary makes this a Windows-only release.

1. Keep signing.key private with an offline backup. Its public half, assets/update.pub, is compiled into the launcher. Forks must create their own trust root: delete update.pub and run `python sign.py init` in a fresh tree without either file. Requires Python 3.11+ and cryptography 40+. Existing installations require updates signed with their trusted key.
2. Bump the version in Cargo.toml, launcher.rc and installer.nsi. Run `.\release.ps1 -SignUpdate`. This produces the installer, versioned EXE and Ed25519-signed launcher.json. For Windows Authenticode, sign the built EXE before running makensis and sign.py, then sign the installer separately. No Authenticode certificate is included.
3. Verify `cargo test --release signed_release -- --ignored`. Publish the versioned EXE and BWP-Setup.exe, verify SHA-256 and publish launcher.json last. Serve the manifest and versioned EXE directly from the HTTPS root of the dl host without redirects. Set `Cache-Control: no-cache, must-revalidate` on launcher.json and purge stale CDN entries when publishing. Startup checks once in the background and announces a newer version. Настройки → Лаунчер rechecks and installs a newer release after verifying its signature, size and SHA-256. Close the game first. The verified launcher restarts automatically and replaces the old EXE after the old process exits. Keep the `--apply-update` handoff compatible in future releases. Setup asks you to close a running launcher and retry.
4. For a game refresh, zip the contents of GTA_CORP directly at archive root, including moonloader/sfrp.lua and moonloader/lib/MoonAdditions.dll matching assets. Preserve Lua bytes. Publish under a new filename, verify the remote size, SHA-256 and range support, and publish the matching assets/game.json beside it. Rebuild and sign the launcher with that pinned manifest. Standard installs record the archive hash in .sfrp-build. A different pin prompts installation in another folder. Existing and custom folders are never automatically replaced. For an open.mp refresh, update the release URL, size and SHA-256 in src/download.rs.

Настройки → Сбои игры lists abnormal exits. The last 20 reports in `crashes` next to the profile show the diagnosis, advice, attempts, system and game facts, then errors and short log tails. A named failing ASI owned by an active bonus offers a disable button. The launcher leaves that decision to the player. Reports mask the server password and replace the user profile path with ~. Nothing is sent anywhere.

Windows collects available memory, displays, session type, other GTA processes and settings file metadata. A hidden, time-limited local PowerShell query reads Windows, CPU, GPU drivers and Application Error event 1000 for the game PID and run interval. Missing facts are skipped. Standard build checks compare root EXE, DLL and ASI files and the two bundled script components against `assets/game-files.json`, accounting for bonus layers and disabled mods. Refresh this SHA-256 map from the verified game archive when updating the pin. Custom builds are checked for the two required files without imposing stock hashes.

Backgrounds come from the hero carousel of the site and are cached in `hero` next to the profile. The embedded scenes are used until the first successful download. If the build has CustomLoadScreen.asi, a random scene also becomes the loading screen of the next game start. A picture placed there by the player is kept.

News refreshes every five minutes from the project's public Telegram channel and falls back to the site. Only posts with an approved image URL enter the feed or its cache in `news.json`. Both Home and News lay out only successfully decoded covers, including cached posts. Events are independent. Failures go to `news.log` next to the profile.

## Code signing

SmartScreen reputation belongs to a publisher certificate and to each file, so code alone cannot remove the warning. The binaries use no packer, need no administrator rights and carry version information. They are not Authenticode-signed yet. Once a certificate is available, sign `sfrp.exe`, the uninstaller and `BWP-Setup.exe` with the same identity and an RFC 3161 timestamp.

Order matters: sign `sfrp.exe`, build the installer, sign the installer, then run `sign.py` because the update manifest pins the hash of the signed EXE.

Options for the certificate: [SignPath Foundation](https://signpath.org/) signs open-source projects for free after an application and requires builds from a public CI, which `.github/workflows/build.yml` provides. Azure Artifact Signing and commercial OV/EV certificates are paid. A new certificate can still show the warning until it gains reputation. False positives can be reported at https://www.microsoft.com/wdsi/filesubmission.
