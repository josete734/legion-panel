"""Package an already-built, resource-bearing x64 Windows desktop executable."""
from hashlib import sha256
from pathlib import Path
import json
import os
import shutil
import struct
import subprocess
import sys
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "dist"


def output(*args: str) -> str:
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def licenses() -> bytes:
    packages = json.loads(output("cargo", "metadata", "--offline", "--locked", "--format-version", "1"))["packages"]
    grouped: dict[str, list[str]] = {}
    for package in packages:
        if not package["source"]:
            continue
        folder = Path(package["manifest_path"]).parent
        for file in sorted(folder.iterdir()):
            if file.name.lower() in {"license", "license-mit", "license-unicode"}:
                grouped.setdefault(file.read_text(), []).append(f"{package['name']} {package['version']}")
    # Include the font and icon notices with each distribution.
    for file in sorted((ROOT / "assets").glob("LICENSE-*.txt")):
        grouped.setdefault(file.read_text(), []).append(file.stem.split("-")[1])
    notes = ["\n".join(names) + "\n\n" + text for text, names in grouped.items()]
    return "\n\n".join(notes).encode()


def executable(exe: Path, version: str) -> bytes:
    binary = exe.read_bytes()
    home = str(Path.home())
    if len(home) > 1 and any(home.encode(codec) in binary for codec in ("utf-8", "utf-16le")):
        raise SystemExit(f"Local build path in {exe.name}. Build with scripts/windows.sh.")
    console = exe.name in {"laboratorio.exe", "bandeja.exe"}
    if len(binary) < 64:
        raise SystemExit("Truncated executable")
    pe = struct.unpack_from("<I", binary, 60)[0]
    if (pe + 94 > len(binary) or binary[:2] != b"MZ" or binary[pe:pe+6] != b"PE\0\0\x64\x86"
            or struct.unpack_from("<H", binary, pe+24)[0] != 0x20B
            or struct.unpack_from("<H", binary, pe+24+68)[0] != (3 if console else 2)
            or b'level="asInvoker"' not in binary or b"PerMonitorV2" not in binary):
        raise SystemExit(f"Unexpected x64 binary, subsystem or manifest in {exe.name}")
    manifest = (ROOT / "resources/panel.manifest").read_bytes()
    identity = exe.name
    variants = {"practicar.exe": (b"LegionPractice", b"Practicar"),
                "instalar.exe": (b"LegionSetup", b"Instalar"),
                "escritorio.exe": (b"LegionDesktop", b"Escritorio"),
                "rescate.exe": (b"LegionRescue", b"Rescate"),
                "laboratorio.exe": (b"LegionLab", b"Laboratorio"),
                "bandeja.exe": (b"LegionTrayLab", b"Bandeja")}
    if identity in variants:
        product, suffix = variants[identity]
        manifest = manifest.replace(b"LegionPanel", product).replace(b"Legion Panel", b"Legion Panel - " + suffix)
    if identity == "instalar.exe":
        manifest = manifest.split(b"</assembly>")[0]
        if b'Microsoft.Windows.Common-Controls" version="6.0.0.0"' not in binary:
            raise SystemExit("Setup requires version 6 common controls")
    if (manifest not in binary or f'version="{version}.0"'.encode() not in manifest
            or (version + "\0").encode("utf-16le") not in binary
            or (identity + "\0").encode("utf-16le") not in binary):
        raise SystemExit(f"Unexpected version or application identity in {exe.name}")
    # The resource compiler emits one 32-bit DIB per scale, with a second
    # image-height for the 1-bit mask. Width 256 is encoded as zero only in
    # the icon directory, not in the DIB itself.
    for side in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256):
        dib = struct.pack("<IIIHHII", 40, side, side * 2, 1, 32, 0, 4 * side * side)
        if dib not in binary:
            raise SystemExit(f"Missing {side}px Windows icon in {exe.name}")
    # The supervisor must still work when the panel is missing. It has no
    # controller input, file operations or desktop rendering code of its own.
    imports = {line.split()[-1] for line in output("llvm-objdump", "-p", str(exe)).splitlines()
               if line.strip()}
    clipboard = {"OpenClipboard", "EmptyClipboard", "GetClipboardData", "SetClipboardData",
                 "OleGetClipboard", "OleSetClipboard"}
    if imports & clipboard:
        raise SystemExit(f"Unexpected clipboard API in {exe.name}")
    # None of the portable programs can install a shell, remove Explorer or
    # change the logon policy. Fail packaging on accidental capability creep.
    system_writes = {"RegCreateKeyExW", "RegCreateKeyExA", "RegSetValueExW", "RegSetValueExA",
                     "RegSetKeyValueW", "RegDeleteValueW", "RegDeleteKeyW", "ExitWindowsEx",
                     "InitiateShutdownW", "InitiateShutdownA", "InitiateSystemShutdownW",
                     "InitiateSystemShutdownA", "InitiateSystemShutdownExW", "InitiateSystemShutdownExA",
                     "SetSuspendState", "SetWindowsHookExW", "SetWindowsHookExA",
                     "WriteProcessMemory", "ReadProcessMemory", "SwitchDesktop"}
    if system_writes & imports:
        raise SystemExit(f"Unexpected system APIs in {exe.name}: {sorted(system_writes & imports)}")
    if identity == "legion-panel.exe":
        host = {"InSendMessageEx", "DrawIconEx", "RegisterWindowMessageW", "RegGetValueW", "OpenEventW",
                "SendMessageTimeoutW", "GetShellWindow", "PostMessageW"}
        if not host <= imports:
            raise SystemExit(f"Missing desktop or tray checks in {exe.name}: {sorted(host - imports)}")
    live_apis = {"SendInput", "GetGUIThreadInfo", "ShellExecuteW", "SHOpenFolderAndSelectItems", "UpdateLayeredWindow",
                 "SHAppBarMessage", "CopyFileExW", "Shell_NotifyIconW", "GetIfTable2", "FreeMibTable"}
    input_apis = {"XInputGetState"}
    rescue_apis = {"RegisterHotKey", "GetShellWindow"}
    if "WTSQuerySessionInformationW" not in imports or "WTSFreeMemory" not in imports:
        raise SystemExit(f"Missing session state check in {exe.name}")
    if identity == "escritorio.exe" and not {"EnumWindows", "ShowWindowAsync", "QueryFullProcessImageNameW",
                                              "CreateEventW", "SetEvent"} <= imports:
        raise SystemExit("Missing desktop ownership or recovery checks")
    if identity in {"escritorio.exe", "legion-panel.exe", "rescate.exe"} and not {"GetThreadDesktop", "GetUserObjectInformationW"} <= imports:
        raise SystemExit(f"Missing input desktop check in {exe.name}")
    if identity == "rescate.exe":
        required_rescue = {"CreateProcessW", "CreateMutexW", "FindWindowW", "GetWindowsDirectoryW",
                           "MessageBoxW", "QueryFullProcessImageNameW", "SendMessageTimeoutW"}
        forbidden = {"RegisterHotKey", "ShowWindowAsync", "PostMessageW", "SetEvent", "RegGetValueW"}
        if forbidden & imports or not required_rescue <= imports:
            raise SystemExit(f"Unexpected manual rescue imports: {forbidden & imports} missing {required_rescue - imports}")
    desktop_apis = {"CreateDesktopW", "SetThreadDesktop", "GetThreadDesktop", "CloseDesktop"}
    if identity == "bandeja.exe":
        required_tray = desktop_apis | {"GetUserObjectInformationW", "EnumDesktopWindows", "CreateProcessW",
                                        "InSendMessageEx", "DrawIconEx", "PostMessageW"}
        forbidden = {"SwitchDesktop", "SendInput", "ChangeWindowMessageFilterEx", "SetWindowsHookExW",
                     "ExitWindowsEx", "RegSetValueExW", "RegDeleteValueW", "RegCreateKeyExW",
                     "TerminateProcess", "ReadProcessMemory", "WriteProcessMemory"}
        if forbidden & imports or not required_tray <= imports:
            raise SystemExit(f"Unexpected tray imports: {forbidden & imports} missing {required_tray - imports}")
    elif {"CreateDesktopW", "SetThreadDesktop", "SwitchDesktop", "EnumDesktopWindows"} & imports:
        raise SystemExit(f"Temporary desktop support leaked into {exe.name}")
    if identity == "laboratorio.exe":
        forbidden = {"SendInput", "ExitWindowsEx", "PostMessageW", "ShowWindowAsync",
                     "RegSetValueExW", "RegDeleteValueW", "RegCreateKeyExW", "CreateProcessW"}
        probes = {"BCryptHash", "RegGetValueW", "IsWindowVisible", "QueryFullProcessImageNameW",
                  "MonitorFromWindow", "DwmGetWindowAttribute", "SendMessageTimeoutW", "SafeArrayGetElement"}
        if forbidden & imports or not probes <= imports:
            raise SystemExit("Unexpected capabilities in the lab probe")
    if identity == "instalar.exe":
        setup = {"BCryptHash", "TaskDialogIndirect", "CreateMutexW", "SHGetKnownFolderPath",
                 "GetThreadDesktop", "GetUserObjectInformationW", "SetFileInformationByHandle"}
        if not setup <= imports:
            raise SystemExit(f"Missing setup protections: {sorted(setup - imports)}")
    required = {"practicar.exe": input_apis, "escritorio.exe": rescue_apis,
                "instalar.exe": input_apis | {"GetShellWindow"},
                "rescate.exe": {"GetShellWindow"},
                "laboratorio.exe": {"GetShellWindow"},
                "bandeja.exe": {"GetShellWindow", "Shell_NotifyIconW"},
                "legion-panel.exe": live_apis | input_apis | rescue_apis}
    if imports & required["legion-panel.exe"] != required[identity]:
        raise SystemExit(f"Unexpected Windows imports in {exe.name}")
    return binary


def package(exe: Path) -> None:
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    guide = (ROOT / "LEEME.txt").read_bytes()
    if not guide.startswith(f"LEGION PANEL {version} ".encode()):
        raise SystemExit("Package version differs from the guide")
    files = {
        "legion-panel.exe": executable(exe, version),
        "Practicar.exe": executable(exe.with_name("practicar.exe"), version),
        "Escritorio.exe": executable(exe.with_name("escritorio.exe"), version),
        "Laboratorio.exe": executable(exe.with_name("laboratorio.exe"), version),
        "LABORATORIO.md": (ROOT / "LABORATORIO.md").read_bytes(),
        "LEEME.txt": guide,
        "licenses/dependencies.txt": licenses(),
    }
    for name in ("verify-windows.ps1", "create-shortcut.ps1"):
        files[f"scripts/{name}"] = (ROOT / "scripts" / name).read_bytes()
    std = Path(output("rustc", "--print", "sysroot")) / "share/doc/rust/COPYRIGHT-library.html"
    files["licenses/rust-library.html"] = std.read_bytes()
    compiler = shutil.which("x86_64-w64-mingw32-clang")
    if not compiler:
        raise SystemExit("Package using the LLVM-MinGW toolchain from scripts/windows.sh")
    llvm = Path(compiler).parent.parent
    files["licenses/llvm-mingw.txt"] = (llvm / "LICENSE.TXT").read_bytes()
    tray = {
        "Bandeja.exe": executable(exe.with_name("bandeja.exe"), version),
        "BANDEJA.md": (ROOT / "BANDEJA.md").read_bytes(),
        **{k: v for k, v in files.items() if k.startswith("licenses/")},
    }
    rescue = {
        "Rescate.exe": executable(exe.with_name("rescate.exe"), version),
        "RESCATE.md": (ROOT / "RESCATE.md").read_bytes(),
        **{k: v for k, v in files.items() if k.startswith("licenses/")},
    }
    write_archive(f"Legion-Panel-{version}-win-x64", files)
    write_archive(f"Legion-Bandeja-{version}-win-x64", tray)
    write_archive(f"Legion-Rescate-{version}-win-x64", rescue)
    write_setup(exe, version, files)


def write_setup(exe: Path, version: str, files: dict[str, bytes]) -> None:
    """Rebuild only the installer with the verified portable files linked in.

    The compiler tracks include_bytes! as an input. An ordinary cargo build
    yields an inert setup stub, never a copy with last release's payload.
    """
    exe = exe.resolve()
    if exe.parent.name != "release" or exe.parents[1].name != "x86_64-pc-windows-gnullvm":
        raise SystemExit("Use the release target from scripts/windows.sh")
    members = [files["SHA256SUMS.txt"]]
    members.extend(files[k] for k in sorted(files) if k != "SHA256SUMS.txt")
    if len(members) != 12 or len(members[0]) > 4096 or any(not 0 < len(b) <= 16 << 20 for b in members):
        raise SystemExit("Unexpected setup inventory")
    data = b"LPSET01\0" + b"".join(struct.pack("<I", len(b)) + b for b in members)
    resource = exe.parent / "legion-panel.payload"
    if not resource.is_file() or resource.read_bytes() != data:
        resource.write_bytes(data)
    subprocess.run(["cargo", "rustc", "--offline", "--locked", "--release", "--target",
                    exe.parents[1].name, "--bin", "instalar", "--", "--cfg", "bundled_setup"],
                   env={**os.environ, "LEGION_SETUP_PAYLOAD": str(resource),
                        "CARGO_TARGET_DIR": str(exe.parents[2])}, cwd=ROOT, check=True)
    binary = executable(exe.with_name("instalar.exe"), version)
    if binary.count(data) != 1:
        raise SystemExit("Expected exactly one copy of the complete verified payload")
    setup = OUT / f"Legion-Instalar-{version}-win-x64.exe"
    setup.write_bytes(binary)
    digest = sha256(binary).hexdigest()
    setup.with_suffix(".exe.sha256").write_text(f"{digest}  {setup.name}\n")
    print(f"{setup} ({setup.stat().st_size} bytes)\n{digest}")


def write_archive(name: str, files: dict[str, bytes]) -> None:
    if not all(files.values()):
        raise SystemExit("Missing package contents or license notices")
    files["SHA256SUMS.txt"] = "".join(
        f"{sha256(data).hexdigest()}  {name}\n" for name, data in sorted(files.items())
    ).encode()
    OUT.mkdir(exist_ok=True)
    archive = OUT / (name + ".zip")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for path, data in files.items():
            # A fixed ZIP epoch keeps a repack of the same files byte-identical.
            entry = zipfile.ZipInfo(f"{name}/{path}")
            entry.external_attr = 0o100644 << 16
            z.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    with zipfile.ZipFile(archive) as z:
        if z.testzip() is not None:
            raise SystemExit("ZIP validation failed")
        for path, data in files.items():
            if z.read(f"{name}/{path}") != data:
                raise SystemExit("Unexpected ZIP entry " + path)
    digest = sha256(archive.read_bytes()).hexdigest()
    archive.with_suffix(".zip.sha256").write_text(f"{digest}  {archive.name}\n")
    print(f"{archive} ({archive.stat().st_size} bytes)\n{digest}")


if __name__ == "__main__":
    package(Path(sys.argv[1]))
