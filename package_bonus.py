"""Build pinned BONUS archives from the audited trees, without modifying either."""
import hashlib
import json
import os
from pathlib import Path
import re
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

ORIGINAL = Path(os.environ.get("BONUS_DIR", "BONUS"))
EXTRA = Path("work/BONUS")
OUT = Path("dist/bonus")


def checked(root, path):
    if not path or any(c in path for c in '\\:*?"<>|\0') or any(
        not s or s.endswith((" ", ".")) or Path(s).is_reserved() for s in path.split("/")
    ):
        raise ValueError(path)
    dest = root / path
    if not dest.resolve().is_relative_to(root.resolve()):
        raise ValueError(path)
    return dest


def digest(data):
    return hashlib.sha256(data).hexdigest()


def build(mod):
    mid = mod["id"]
    if not re.fullmatch("[a-z0-9]+", mid):
        raise ValueError(mid)
    # Explain automatic changes to players, keeping the audit as the source for
    # file ownership, conflicts and limits.
    warnings = {
        "fps": "Лаунчер отключит skygfx.asi. Возможны сбои других графических модов.",
        "proper": "Лаунчер отключит RainFix.cs и установит эффекты из models/effects. Дальние огни могут снизить FPS. В наборе нет corona.png.",
        "r3": "Лаунчер заменит samp.dll и SAMPFUNCS.asi вместе и отключит Screenshot.asi, resetRemove.asi и загрузочный экран. Размер радара изменится. Моды для R1 могут вызвать сбой.",
        "shadow": "Профиль снимает ограничения MixSets. Самого shadows.asi в комплекте нет. Три параметра изначально неактивны. Возможны ошибки и снижение FPS.",
        "aim": "Уточните, разрешён ли мод правилами сервера.",
        "binder": "Сохраните свои привязки клавиш. Встроенная проверка обновлений биндера недоступна.",
        "zoom": "В инструкции указана T, в настройках по умолчанию — Z.",
        "camera": "Сохраните camhunt.json. Клавиши C и R могут также включить сирену и перезарядку.",
        "compass": "Для пресетов нужен GameTweaker, он есть в новой стандартной сборке. На R3 размер радара может отличаться.",
        "window": "Сначала запустите игру без мода. При сбое отключите оконный режим. CoordsManager.exe в комплекте нет.",
        "lines": "Подходит для серверов без переноса строк. Возможен конфликт с чатом ImGui.",
        "climate": "Сначала задайте время командой /st, затем включите блокировку командой /bt.",
        "plants": "Автор рекомендует включать траву при 200 FPS и выше. Проверьте совместимость с другими моделями растительности.",
        "chat": "Сам меняет раскладку и может немного снизить FPS.",
    }
    if mid in warnings:
        mod["warnings"] = [warnings[mid]]
    if mid == "vulkan":
        mod["description"] = "Заменяет библиотеки Direct3D на обёртки Vulkan."
        mod["warnings"] = ["Игра может перестать запускаться. Нужны GTX 1650 / RX 460 или новее и актуальные драйверы. Скрипт на 4 000 МиБ превышает предел 2 048 МиБ и исключён. Лимит памяти не меняется."]
        mod["dependencies"] = ["Vulkan"]
    if mid == "reshade":
        mod["warnings"] = ["Выключите сглаживание игры. Для двух мониторов начните с 800×600. Пути пресета и кэша заданы относительно ReFX."]
    files = {}
    pack = checked(OUT, mid + ".zip")
    with ZipFile(pack, "w") as archive:
        for entry in sorted(mod.pop("files"), key=lambda e: e["target"] or ""):
            name = entry["target"]
            if not name or name == "moonloader/setmemory4000.lua":
                continue
            checked(OUT, name)
            if name.lower() in (k.lower() for k in files):
                raise ValueError(name)
            root = EXTRA if entry["source"] == "work" else ORIGINAL
            data = checked(root, entry["path"]).read_bytes()
            if len(data) != entry["size"] or digest(data) != entry["sha256"]:
                raise ValueError(entry["path"])
            if name == "modloader/ReFX/ReFX.ini":
                for key, value in [(b"PresetPath", b".\\ReFXPreset.ini"),
                                   (b"IntermediateCachePath", b".\\Cache")]:
                    data, count = re.subn(b"(?m)^" + key + b"=[^\r\n]*",
                                          lambda _: key + b"=" + value, data)
                    if count != 1:
                        raise ValueError(key)
            files[name] = digest(data)
            info = ZipInfo(name)
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            archive.writestr(info, data, compress_type=ZIP_DEFLATED, compresslevel=9)
    mod.update(size=pack.stat().st_size, sha256=digest(pack.read_bytes()), files=files)
    return {key: mod[key] for key in (
        "id", "title", "description", "activation", "warnings", "dependencies", "ini",
        "conflicts", "disableBase", "identicalBase", "size", "sha256", "files"
    )}


if __name__ == "__main__":
    audit = json.loads(Path(".handoff/bonus/catalog.json").read_text("utf8"))
    if audit["baseSha256"] != json.loads(Path("assets/game.json").read_bytes())["sha256"]:
        raise ValueError("Re-audit against the current game archive")
    OUT.mkdir(parents=True, exist_ok=True)
    mods = [build(m) for m in audit["mods"]]
    Path("assets/bonus.json").write_text(
        json.dumps(mods, ensure_ascii=False, indent=2) + "\n", encoding="utf8", newline="\n"
    )
    print(len(mods), "packs,", sum(m["size"] for m in mods), "bytes")
