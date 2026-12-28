"""Pair one checked Legion Panel build with this Mac's private OpenClaw.

Run on the Mac. The SSH alias is fixed. Never print devices, CLI diagnostics,
setup codes, endpoints, tokens or chat content. No owner credential is sent.
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import select
import subprocess
import sys
import time
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
PACKAGE = f"Legion-Panel-{VERSION}-win-x64"
NAME = "Legion Panel - Neo"
SCOPES = {"operator.read", "operator.talk"}
ROLES = {"operator"}
DEVICE = r"[a-f0-9]{64}"
REQUEST = r"[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}"
SAFE = {"network", "scope", "rejected", "pairing", "timeout", "unavailable",
        "interrupted", "denied", "target", "handshake", "consult", "model",
        "busy", "invalid", "failed", "storage", "excluded", "exists",
        "unexpected-answer", "present", "absent", "verified"}


class Stop(Exception):
    """Only predefined, non-sensitive error messages."""


def require(ok, message):
    if not ok:
        raise Stop(message)


def local(*args):
    result = subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=True, timeout=18)
    require(result.returncode == 0, "Falló una comprobación local de Tailscale u OpenClaw.")
    return json.loads(result.stdout)


def address():
    config = local("tailscale", "serve", "status", "--json")
    hosts = [host.removesuffix(":443") for host, info in config.get("Web", {}).items()
             if re.fullmatch(r"[a-z0-9-]+\.[a-z0-9-]+\.ts\.net:443", host)
             and info.get("Handlers", {}).get("/", {}).get("Proxy", "").rstrip("/")
             in ("http://127.0.0.1:18789", "http://localhost:18789", "http://[::1]:18789")
             and not config.get("AllowFunnel", {}).get(host, False)]
    require(len(hosts) == 1, "No hay un único enlace privado de Serve a OpenClaw.")
    return "wss://" + hosts[0]


def bootstrap():
    url = address()
    qr = local("openclaw", "qr", "--voice-node", "--json", "--url", url)
    raw = json.loads(base64.urlsafe_b64decode(qr["setupCode"] + "==="))
    require(qr.get("access") in ("limited", "voice-node") and not qr.get("accessDowngraded")
            and qr["gatewayUrl"] == url and raw.get("url") == url
            and not {"token", "password", "tlsFingerprint"}.intersection(raw)
            and re.fullmatch(r"[A-Za-z0-9_-]{16,512}", raw.get("bootstrapToken", "")),
            "El código temporal no coincide con la ruta privada de voz.")
    return url, raw["bootstrapToken"]


def devices():
    return local("openclaw", "devices", "list", "--json")


def matching(entry, device):
    return (entry.get("deviceId") == device and entry.get("platform") == "windows"
            and entry.get("deviceFamily") == "legion"
            and entry.get("displayName") == NAME
            and entry.get("clientMode") == "ui" and entry.get("clientId") == "gateway-client"
            and entry.get("role") == "operator"
            and not entry.get("isRepair") and not entry.get("managedBy")
            and not entry.get("owner") and not entry.get("isOwner")
            and set(entry.get("roles") or [entry.get("role")]) == ROLES
            and set(entry.get("scopes", [])) == SCOPES)


def paired(state, device):
    found = [e for e in state["paired"] if matching(e, device)]
    if len(found) != 1:
        return False
    entry = found[0]
    grants = {e["role"]: set(e.get("scopes", [])) for e in entry.get("tokens", []) if not e.get("revokedAtMs")}
    return grants == {"operator": SCOPES} and len(entry["tokens"]) == 1


def approve(device, request):
    state = devices()
    if paired(state, device):
        return
    found = [e for e in state["pending"] if e.get("requestId") == request and matching(e, device)]
    require(len(found) == 1 and not any(e.get("deviceId") == device for e in state["paired"]),
            "No coincide la identidad pendiente. No he aprobado la solicitud.")
    entry = found[0]
    require(set(entry.get("requestedScopes", [])) <= SCOPES
            and set(entry.get("requestedRoles", [])) <= ROLES,
            "Solicitud de voz inesperada. No he aprobado la solicitud.")
    local("openclaw", "devices", "approve", request, "--json")


SSH = ["ssh", "-T", "-S", "none", "-o", "BatchMode=yes", "-o", "ConnectTimeout=6", "legion"]


def confirmed(request):
    require(re.fullmatch(REQUEST, request), "Identificador inesperado.")
    signal = (r"$e=[Threading.EventWaitHandle]::OpenExisting('Local\LegionPanel.Neo." + request
              + r"'); if (!$e -or !$e.Set()) { exit 1 }; $e.Dispose()")
    result = subprocess.run([*SSH, signal], stdin=subprocess.DEVNULL, capture_output=True, timeout=9)
    require(result.returncode == 0, "No se pudo confirmar la solicitud aprobada.")


def command(mode, digest, scratch):
    # One input block. The Windows SSH console may consume the second block
    # itself. A one-shot event acknowledges a specific pairing without any
    # code on the command line, in the environment or on disk.
    directory = "AppData\\Local\\Temp\\" + scratch if scratch else "Legion Panel\\" + PACKAGE
    require(re.fullmatch(r"[a-zA-Z0-9 .\\-]+", directory) and ".." not in directory
            and re.fullmatch(DEVICE, digest), "Ruta o suma local no válida.")
    return (r"""
$ErrorActionPreference = 'Stop'
if ((Get-Process 'cometa*','ally-neo*','legion-panel','Legion Panel','Practicar','Escritorio','laboratorio','bandeja' -ErrorAction SilentlyContinue) -or
    !(Get-Process explorer -ErrorAction SilentlyContinue)) { exit 2 }
[Threading.Mutex]$gate = $null
if ([Threading.Mutex]::TryOpenExisting('Local\cometa-rs',[ref]$gate)) { $gate.Dispose(); exit 2 }
$dir = $env:USERPROFILE
foreach ($part in 'DIRECTORY\legion-panel.exe'.Split('\')) {
    $dir = Join-Path $dir $part
    if ((Get-Item -Force -LiteralPath $dir).Attributes -band 1024) { exit 3 }
}
$lock = [IO.File]::Open($dir, 'Open', 'Read', 'Read')
try {
    if ((Get-FileHash -LiteralPath $dir -Algorithm SHA256).Hash -ne 'DIGEST') { exit 4 }
    $node = "$env:ProgramFiles\nodejs\node.exe"
    if ((Get-AuthenticodeSignature -LiteralPath $node).Status -ne 'Valid') { exit 5 }
    $child = New-Object Diagnostics.Process
    $info = $child.StartInfo
    $info.FileName = $dir
    $info.Arguments = '--neo-MODE'
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    [void]$child.Start()
    try {
        [Console]::WriteLine('checked')
        $count = if ('MODE' -eq 'pair') { 2 } elseif ('MODE' -eq 'status') { 0 } else { 1 }
        $inputStream = [Console]::OpenStandardInput()
        $child.StandardInput.AutoFlush = $true
        for ($i=0; $i -lt $count; $i++) {
            $data = New-Object 'Byte[]' 600
            for ($n=0; $n -lt $data.Length; $n++) {
                $b = $inputStream.ReadByte()
                if ($b -eq 10) { break }
                if ($b -lt 32 -or $b -ge 127) { exit 6 }
                $data[$n] = $b
            }
            if ($n -eq $data.Length -or $n -eq 0) { exit 6 }
            $child.StandardInput.WriteLine([Text.Encoding]::ASCII.GetString($data,0,$n))
            [Array]::Clear($data,0,$data.Length)
        }
        $line = $child.StandardOutput.ReadLine()
        if ($line -match '^pending [0-9a-f]{64} ([0-9a-f-]{36})$' -and 'MODE' -eq 'pair') {
            $eventName = 'Local\LegionPanel.Neo.' + $Matches[1]
            $created = $false
            $event = [Threading.EventWaitHandle]::new($false,'AutoReset',$eventName,[ref]$created)
            try {
                if (!$created) { exit 7 }
                [Console]::WriteLine($line)
                if (!$event.WaitOne(39500)) { exit 8 }
            } finally { $event.Dispose() }
            $child.StandardInput.WriteLine('approved')
            $line = $child.StandardOutput.ReadLine()
        }
        $child.StandardInput.Close()
        $child.WaitForExit()
        [Console]::WriteLine($line)
        exit $child.ExitCode
    } finally {
        if (!$child.HasExited) { $child.Kill(); $child.WaitForExit() }
        $child.Dispose()
    }
} finally { $lock.Dispose() }
""".replace("DIRECTORY", directory).replace("DIGEST", digest).replace("MODE", mode))


def receive(pipe, timeout):
    data = b""
    deadline = time.monotonic() + timeout
    while len(data) < 160 and time.monotonic() < deadline:
        if not select.select([pipe], [], [], max(0, deadline - time.monotonic()))[0]:
            break
        value = os.read(pipe.fileno(), 1)
        if not value:
            break
        if value == b"\n":
            return data.rstrip(b"\r").decode("ascii")
        data += value
    raise Stop("El canal privado se cerró o no respondió. Comprueba el estado antes de continuar.")


def run(mode, digest, scratch):
    cmd = command(mode, digest, scratch)
    parts = []
    if mode == "pair":
        parts = bootstrap()
    elif mode != "status":
        parts = ["one-test-question" if mode == "probe" else "verify-only"]
    with subprocess.Popen([*SSH, cmd], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL) as proc:
        try:
            proc.stdin.write(b"".join(line.encode("ascii") + b"\n" for line in parts))
            proc.stdin.close()
            require(receive(proc.stdout, 16) == "checked", "Fallo en la comprobación de la Legion.")
            line = receive(proc.stdout, 74)
            pending = re.fullmatch(f"pending ({DEVICE}) ({REQUEST})", line)
            if pending:
                require(mode == "pair", "Solicitud de permisos fuera del emparejamiento.")
                approve(*pending.groups())
                confirmed(pending[2])
                line = receive(proc.stdout, 25)
            code = proc.wait(timeout=6)
            match = re.fullmatch(f"(linked|ready) ({DEVICE})", line)
            if match:
                require(code == 0 and paired(devices(), match[2]), "No he podido acreditar los permisos finales.")
                return match[1]
            require(line in SAFE, "Respuesta no reconocida de la Legion.")
            require(code == 0, "El enlace devolvió " + line + ".")
            return line
        finally:
            if proc.poll() is None:
                proc.stdin.close()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["status", "pair", "check", "probe"])
    parser.add_argument("--qa", metavar="TEMP_SUBDIRECTORY", help="Isolated test build only")
    parser.add_argument("--binary", type=Path, help="Local copy of the exact Windows executable")
    args = parser.parse_args()
    if args.qa:
        require(re.fullmatch(r"LP[0-9]+-[A-Za-z0-9-]+", args.qa) and args.binary, "Falta la copia de prueba.")
    if args.binary:
        image = args.binary.read_bytes()
    else:
        archive = ROOT / "dist" / (PACKAGE + ".zip")
        expected = archive.with_suffix(".zip.sha256").read_text().split()[0]
        require(hashlib.sha256(archive.read_bytes()).hexdigest() == expected, "El ZIP no coincide.")
        with zipfile.ZipFile(archive) as package:
            image = package.read(PACKAGE + "/legion-panel.exe")
    digest = hashlib.sha256(image).hexdigest()
    if args.mode == "pair":
        require(run("status", digest, args.qa) == "absent", "Ya existe una clave. No se ha sustituido.")
        state = devices()
        require(not any(e.get("displayName") == NAME for group in ("paired", "pending") for e in state[group]),
                "Ya existe un dispositivo o una solicitud de Neo. Revisa el vínculo anterior.")
    if args.mode == "probe":
        require(run("check", digest, args.qa) == "ready", "Se ha omitido la consulta.")
    result = run(args.mode, digest, args.qa)
    require(result in {"absent", "present", "linked", "ready", "verified"}, "No se completó la operación.")
    print(result)


if __name__ == "__main__":
    try:
        main()
    except Stop as exc:
        sys.exit(str(exc))
    except (OSError, KeyError, TypeError, ValueError, subprocess.SubprocessError, zipfile.BadZipFile):
        sys.exit("Comprobación incompleta. Revisa el estado antes de volver a intentarlo.")
