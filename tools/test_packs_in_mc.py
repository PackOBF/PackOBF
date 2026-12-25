#!/usr/bin/env python3
"""Run PackOBF on generated (or custom) resource packs and verify them in Minecraft.

Optimized for high throughput across large suites of resource packs:
- Parallel PackOBF execution with per-pack cache reuse and duplicate-run elimination
- O(1) tail-seek ZIP Central Directory validation + C-accelerated SHA-256 deduplication
- One-time Minecraft version & JDK preparation (no repeated Mojang manifest/hash checks)
- Parallel persistent hot-reload Minecraft workers via PackReloadAgent.java (reloads packs
  in ~0.2-0.5s with exact CompletableFuture completion instead of 15-25s cold JVM boots)
- Automatic fallback to fast parallel isolated launches if --no-reuse-client or a custom
  --mc-tester script is used.
"""
from __future__ import annotations

import argparse
import atexit
import concurrent.futures
import datetime
import hashlib
import json
import os
import queue
import re
import shlex
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
import zipfile
from collections import defaultdict
from dataclasses import asdict, dataclass, field
from functools import cached_property
from pathlib import Path
from typing import Any

TOOLS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TOOLS_DIR.parent
DEFAULT_PACKS_DIR = TOOLS_DIR / "generated_packs"
DEFAULT_WORK_DIR = TOOLS_DIR / "test_runs"
DEFAULT_MC_TESTER = TOOLS_DIR / "mc-test-resource-pack" / "script.py"
DEFAULT_AGENT_SRC = TOOLS_DIR / "mc-test-resource-pack" / "PackReloadAgent.java"
DEFAULT_GENERATOR = TOOLS_DIR / "generate_test_packs.py"

if __package__:
    from .mc_versions import MC_TO_TARGET, VERSIONS, versions_in_range
else:
    from mc_versions import MC_TO_TARGET, VERSIONS, versions_in_range

# Built-in PackOBF CLI option profiles.
# "{target}" is replaced dynamically with the packobf --target-version for the MC version.
PROFILES: dict[str, list[str]] = {
    "fast": ["-c", "fast"],
    "normal": ["-c", "normal"],
    "rename": ["-c", "fast", "-r"],
    "best-fast": ["-c", "fast", "-r", "-b", "-C"],
    "best": ["-p", "best"],
    "ultra": ["-p", "ultra"],
    "obf-shaders": ["-c", "fast", "-r", "-b", "-C", "-S", "balanced"],
    "obf-shaders-aggressive": ["-c", "fast", "-r", "-b", "-C", "-S", "aggressive"],
    "target": ["-c", "fast", "-r", "-b", "-C", "-S", "balanced", "-t", "{target}"],
}

# Pre-compiled combined regexes for fast single-pass log scanning
ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]|\r")

MC_FATAL_RE = re.compile(
    r"Caught error loading resourcepacks"
    r"|Resource Pack failed to load"
    r"|mc-test-resource-pack:.*(?:timed out|exited with status|failed)"
    r"|@@PACKOBF_END \S+ (?:REJECTED|ERROR)",
    re.IGNORECASE,
)

MC_ASSET_ERROR_RE = re.compile(
    r"Unable to load model:"
    r"|Unable to resolve texture reference:"
    r"|Missing textures in model"
    r"|Missing sprite:|Unable to find texture\b|Invalid frame index on sprite"
    r"|Using missing texture, file .* not found"
    r"|Couldn't load (?:texture|model|font|glyph|sprite|shader|sound|atlas)"
    r"|Failed to load (?:texture|model|font|glyph|sprite|shader|sound|atlas|pack|resource)"
    r"|Couldn't parse (?:metadata|sound|font|atlas|model|blockstate|item|pack)"
    r"|Failed to read pack .* metadata|Failed to parse"
    r"|Couldn't compile|Failed to compile|Error compiling|Shader .* failed|Link error"
    r"|File .* does not exist, cannot add it to event"
    r"|Unable to load (?:sound|font|atlas|sprite)"
    r"|Invalid (?:png|sound|texture|model|font|atlas|pack|format|json)"
    r"|Non \[a-z0-9/._-\] character in path of location"
    r"|Ignored non-lowercase namespace"
    r"|Exception loading (?:blockstate|model|item|texture|sound|font|atlas|shader)"
    r"|JsonSyntaxException|JsonParseException"
    r"|Unsupported format|Pack .* declared support for versions",
    re.IGNORECASE,
)

MC_ERROR_LEVEL_RE = re.compile(r"\[[^\]]+/ERROR\]:")
MC_WARN_LEVEL_RE = re.compile(r"\[[^\]]+/WARN\]:")

MC_IGNORED_RE = re.compile(
    r"Yggdrasil|Failed to verify authentication|Invalid session|UserApiService|Failed to fetch user properties"
    r"|Realms(?!:)|Telemetry|narrator|flite|libttspico"
    r"|OpenAL|ALC_|AL lib:|Error starting SoundSystem|Failed to initialize OpenAL|Failed to load sound library"
    r"|Failed to load userbanlist|Failed to load ipbanlist"
    r"|Unable to play empty soundEvent"
    r"|Signature is missing from Property textures"
    r"|X11:\s*Standard cursor shape unavailable",
    re.IGNORECASE,
)

MC_PACK_RELOADED_DEFAULT_RE = re.compile(r"Reloading ResourceManager:.*file/pack(?:_[^,\s]+)?\.zip")

DEFAULT_RELOAD_SYMBOLS: dict[str, str] = {
    "mcClass": "net.minecraft.client.Minecraft",
    "getInstance": "getInstance",
    "getOverlay": "getOverlay",
    "isGameLoadFinished": "isGameLoadFinished",
    "getRepo": "getResourcePackRepository",
    "reload": "reloadResourcePacks",
    "execute": "execute",
    "repoReload": "reload",
    "repoSetSelected": "setSelected",
    "repoGetSelectedIds": "getSelectedIds",
}

PRINT_LOCK = threading.Lock()
ACTIVE_PROCS_LOCK = threading.Lock()
ACTIVE_PROCS: set[subprocess.Popen[Any]] = set()
_SHUTDOWN_REQUESTED = False


def safe_print(*args: Any, **kwargs: Any) -> None:
    with PRINT_LOCK:
        print(*args, **kwargs, flush=True)


def _popen_group_kwargs() -> dict[str, Any]:
    if os.name == "nt":
        return {"creationflags": getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)}
    return {"start_new_session": True}


def _close_pipes(proc: subprocess.Popen[Any]) -> None:
    for stream in (proc.stdin, proc.stdout, proc.stderr):
        if stream is not None:
            try:
                stream.close()
            except Exception:
                pass


def _signal_process_group(proc: subprocess.Popen[Any], *, force: bool) -> None:
    """Terminate or kill proc and any child processes in its process group."""
    if os.name == "nt":
        if force:
            try:
                subprocess.run(
                    ["taskkill", "/F", "/T", "/PID", str(proc.pid)],
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                    timeout=5,
                    check=False,
                )
            except Exception:
                pass
            try:
                proc.kill()
            except OSError:
                pass
        else:
            try:
                proc.terminate()
            except OSError:
                pass
        return

    sig = signal.SIGKILL if force else signal.SIGTERM
    # Only signal the process group while proc has not yet been reaped so PID reuse is impossible.
    if proc.returncode is None:
        try:
            os.killpg(proc.pid, sig)
            return
        except ProcessLookupError:
            return
        except OSError:
            pass
    try:
        if force:
            proc.kill()
        else:
            proc.terminate()
    except OSError:
        pass


def register_process(proc: subprocess.Popen[Any]) -> None:
    """Track a spawned subprocess globally; immediately kill it if shutdown already started."""
    with ACTIVE_PROCS_LOCK:
        if _SHUTDOWN_REQUESTED:
            should_kill = True
        else:
            ACTIVE_PROCS.add(proc)
            should_kill = False
    if should_kill:
        terminate_process(proc, grace_seconds=1.0)
        raise InterruptedError("Shutdown in progress")


def unregister_process(proc: subprocess.Popen[Any]) -> None:
    with ACTIVE_PROCS_LOCK:
        ACTIVE_PROCS.discard(proc)


def terminate_process(
    proc: subprocess.Popen[Any],
    *,
    grace_seconds: float = 3.0,
) -> None:
    """Reliably terminate proc (and its process group), close its pipes, and unregister it."""
    if proc.stdin is not None:
        try:
            proc.stdin.close()
        except Exception:
            pass

    try:
        if proc.returncode is None:
            _signal_process_group(proc, force=False)
            try:
                proc.wait(timeout=grace_seconds)
            except subprocess.TimeoutExpired:
                _signal_process_group(proc, force=True)
                try:
                    proc.wait(timeout=3.0)
                except subprocess.TimeoutExpired:
                    pass
    finally:
        _close_pipes(proc)
        unregister_process(proc)


def terminate_all_processes(*, mark_shutdown: bool = True, grace_seconds: float = 2.5) -> None:
    """Terminate all active child process groups in parallel."""
    global _SHUTDOWN_REQUESTED
    with ACTIVE_PROCS_LOCK:
        if mark_shutdown:
            _SHUTDOWN_REQUESTED = True
        procs = list(ACTIVE_PROCS)

    if not procs:
        return

    # Phase 1: close stdin (triggers immediate PackReloadAgent EOF exit) and send SIGTERM to all groups.
    for proc in procs:
        if proc.stdin is not None:
            try:
                proc.stdin.close()
            except Exception:
                pass
        if proc.returncode is None:
            _signal_process_group(proc, force=False)

    # Phase 2: wait up to grace_seconds total across all processes.
    deadline = time.monotonic() + grace_seconds
    while time.monotonic() < deadline:
        if all(p.poll() is not None for p in procs):
            break
        time.sleep(0.05)

    # Phase 3: force-kill any stragglers and reap/cleanup.
    for proc in procs:
        if proc.poll() is None:
            _signal_process_group(proc, force=True)
    kill_deadline = time.monotonic() + 2.0
    while time.monotonic() < kill_deadline:
        if all(p.poll() is not None for p in procs):
            break
        time.sleep(0.05)

    for proc in procs:
        _close_pipes(proc)
        unregister_process(proc)


def _force_kill_active_processes_now() -> None:
    """Best-effort lock-free SIGKILL of all tracked process groups (used on repeated Ctrl-C)."""
    for proc in list(ACTIVE_PROCS):
        try:
            if proc.returncode is None:
                _signal_process_group(proc, force=True)
        except Exception:
            pass


atexit.register(terminate_all_processes)


@dataclass
class PackInfo:
    name: str
    path: Path
    mc_versions: list[str]
    default_mc_version: str
    size_tier: str = "unknown"
    size_bytes: int = 0
    features: list[str] = field(default_factory=list)

    @cached_property
    def artifact_id(self) -> str:
        # A manifest label or file stem may be shared by unrelated inputs.
        path_hash = hashlib.blake2b(os.fsencode(self.path.resolve()), digest_size=8).hexdigest()
        return f"{self.path.stem}__{path_hash}"

    def supports(self, version: str) -> bool:
        if version in self.mc_versions:
            return True
        target = MC_TO_TARGET.get(version)
        return target is not None and any(MC_TO_TARGET.get(v) == target for v in self.mc_versions)


@dataclass
class PreparedVersion:
    mc_version: str
    mc_root: Path
    java: Path
    javac: Path
    jar: Path
    version_json: Path
    base_command: list[str]
    reload_symbols: dict[str, str]
    agent_jar: Path | None = None


@dataclass
class PackObfOutcome:
    ok: bool
    output_zip: Path
    input_bytes: int
    output_bytes: int = 0
    output_sha256: str = ""
    cd_entries: int = 0
    elapsed_seconds: float = 0.0
    warnings: list[str] = field(default_factory=list)
    errors: list[str] = field(default_factory=list)
    log_text: str = ""
    stage: str = "packobf"
    reason: str = ""
    obf_args: list[str] = field(default_factory=list)


@dataclass
class McOutcome:
    ok: bool
    returncode: int
    elapsed_seconds: float
    log_text: str
    issues: list[str] = field(default_factory=list)
    mode: str = "reuse"


@dataclass
class CaseResult:
    pack_name: str
    input_path: str
    profile: str
    mc_version: str
    stage: str  # "packobf" | "zip_check" | "original_mc" | "minecraft" | "done"
    passed: bool
    input_bytes: int = 0
    output_bytes: int = 0
    packobf_seconds: float = 0.0
    mc_seconds: float = 0.0
    packobf_warnings: int = 0
    packobf_errors: int = 0
    mc_errors: list[str] = field(default_factory=list)
    deduped_mc: bool = False
    deduped_obf: bool = False
    reason: str = ""
    log_file: str = ""


def strip_ansi(text: str) -> str:
    return ANSI_RE.sub("", text)


def human_size(num_bytes: int) -> str:
    value = float(num_bytes)
    for unit in ("B", "KB", "MB", "GB"):
        if value < 1024 or unit == "GB":
            return f"{value:.1f} {unit}" if unit != "B" else f"{int(value)} B"
        value /= 1024.0
    return f"{num_bytes} B"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def link_or_copy(src: Path, dst: Path) -> None:
    """Zero-copy hardlink when on the same filesystem, falling back to shutil.copy2."""
    dst.parent.mkdir(parents=True, exist_ok=True)
    if dst.exists() or dst.is_symlink():
        dst.unlink()
    try:
        os.link(src, dst)
    except OSError:
        shutil.copy2(src, dst)


def _parse_fmt_val(val: Any) -> int | None:
    if isinstance(val, int):
        return val
    if isinstance(val, list) and val and isinstance(val[0], int):
        return val[0]
    return None


def detect_versions_from_zip(zip_path: Path) -> list[str]:
    """Fallback MC version detection from pack.mcmeta inside an arbitrary ZIP."""
    try:
        with zipfile.ZipFile(zip_path, "r") as zf:
            raw = zf.read("pack.mcmeta")
        doc = json.loads(raw.decode("utf-8"))
        pack = doc.get("pack", {})
    except Exception:
        return ["26.4.1"]

    min_fmt = _parse_fmt_val(pack.get("min_format"))
    max_fmt = _parse_fmt_val(pack.get("max_format"))

    if min_fmt is None or max_fmt is None:
        sf = pack.get("supported_formats")
        if isinstance(sf, int):
            min_fmt = max_fmt = sf
        elif isinstance(sf, list) and len(sf) == 2:
            min_fmt, max_fmt = _parse_fmt_val(sf[0]), _parse_fmt_val(sf[1])
        elif isinstance(sf, dict):
            min_fmt = _parse_fmt_val(sf.get("min_inclusive"))
            max_fmt = _parse_fmt_val(sf.get("max_inclusive"))

    if min_fmt is None or max_fmt is None:
        pf = _parse_fmt_val(pack.get("pack_format"))
        if pf is not None:
            min_fmt = max_fmt = pf

    if min_fmt is None or max_fmt is None:
        return ["26.4.1"]

    matched = versions_in_range(min_fmt, max_fmt)
    if matched:
        return matched
    nearest = min(VERSIONS.values(), key=lambda spec: abs(spec.pack_format - max_fmt))
    return [nearest.mc_version]


def discover_packs(packs_dir: Path, explicit_paths: list[Path]) -> list[PackInfo]:
    """Load pack definitions from manifest.json or discover ZIP files directly."""
    if explicit_paths:
        results: list[PackInfo] = []
        for p in explicit_paths:
            p = p.expanduser().resolve()
            if p.is_dir():
                results.extend(discover_packs(p, []))
            elif p.is_file() and p.suffix.lower() == ".zip":
                versions = detect_versions_from_zip(p)
                results.append(
                    PackInfo(
                        name=p.stem,
                        path=p,
                        mc_versions=versions,
                        default_mc_version=versions[-1],
                        size_bytes=p.stat().st_size,
                    )
                )
            else:
                raise FileNotFoundError(f"Pack path not found or not a .zip: {p}")
        return results

    manifest_path = packs_dir / "manifest.json"
    if manifest_path.is_file():
        data = json.loads(manifest_path.read_text(encoding="utf-8"))
        infos: list[PackInfo] = []
        for entry in data.get("packs", []):
            zpath = packs_dir / entry["file"]
            if not zpath.is_file():
                continue
            mc_versions = entry.get("mc_versions") or detect_versions_from_zip(zpath)
            infos.append(
                PackInfo(
                    name=entry["name"],
                    path=zpath,
                    mc_versions=mc_versions,
                    default_mc_version=entry.get("default_mc_version") or mc_versions[-1],
                    size_tier=entry.get("size_tier", "unknown"),
                    size_bytes=entry.get("size_bytes") or zpath.stat().st_size,
                    features=entry.get("features", []),
                )
            )
        return infos

    infos = []
    for zpath in sorted(packs_dir.glob("*.zip")):
        versions = detect_versions_from_zip(zpath)
        infos.append(
            PackInfo(
                name=zpath.stem,
                path=zpath,
                mc_versions=versions,
                default_mc_version=versions[-1],
                size_bytes=zpath.stat().st_size,
            )
        )
    return infos


def find_or_build_packobf(explicit_bin: Path | None, force_build: bool, debug_build: bool) -> Path:
    exe_suffix = ".exe" if os.name == "nt" else ""
    if explicit_bin is not None:
        resolved = explicit_bin.expanduser().resolve()
        if not resolved.is_file():
            raise FileNotFoundError(f"Specified packobf_cli binary does not exist: {resolved}")
        return resolved

    release_bin = REPO_ROOT / "target" / "release" / f"packobf_cli{exe_suffix}"
    debug_bin = REPO_ROOT / "target" / "debug" / f"packobf_cli{exe_suffix}"

    if not force_build:
        if not debug_build and release_bin.is_file():
            return release_bin
        if debug_bin.is_file():
            if not debug_build:
                print(
                    "Note: using debug packobf_cli (pass --build to compile release for faster PackOBF runs).",
                    flush=True,
                )
            return debug_bin
        if release_bin.is_file():
            return release_bin

    cmd = ["cargo", "build", "-p", "packobf_cli"]
    if not debug_build:
        cmd.append("--release")
    print(f"Building packobf_cli ({' '.join(cmd)}) ...", flush=True)
    env = os.environ.copy()
    cargo_bin = str(Path.home() / ".cargo" / "bin")
    if cargo_bin not in env.get("PATH", ""):
        env["PATH"] = cargo_bin + os.pathsep + env.get("PATH", "")
    subprocess.run(cmd, cwd=REPO_ROOT, env=env, check=True)
    target = debug_bin if debug_build else release_bin
    if not target.is_file():
        raise RuntimeError(f"Expected packobf_cli binary after build at {target}")
    return target


def verify_optimized_zip_structure(zip_path: Path) -> tuple[bool, str, int, str]:
    """Validate EOCD, Central Directory, and LFH bounds, returning a canonical order-independent digest.

    Because PackOBF adds files in parallel (Rayon), identical outputs across profiles may list
    Central Directory entries in different orders. Sorting entries by filename and hashing each
    unique compressed payload gives an exact canonical digest for deduplicating Minecraft runs.
    """
    file_size = zip_path.stat().st_size
    if file_size < 22:
        return False, "Output file is smaller than minimum ZIP EOCD (22 bytes)", 0, ""

    with zip_path.open("rb") as fh:
        tail_size = min(file_size, 65557)
        fh.seek(file_size - tail_size)
        tail = fh.read(tail_size)

        rel_eocd = tail.rfind(b"PK\x05\x06")
        if rel_eocd < 0 or rel_eocd + 22 > len(tail):
            return False, "Missing ZIP End-Of-Central-Directory signature", 0, ""

        eocd_abs = (file_size - tail_size) + rel_eocd
        _, _, _, _total_entries, cd_size, cd_offset, _ = struct.unpack_from("<HHHHIIH", tail, rel_eocd + 4)
        cd_end_abs = cd_offset + cd_size
        if cd_size == 0 or cd_end_abs > eocd_abs:
            return False, f"Corrupt ZIP central directory bounds (offset={cd_offset}, size={cd_size})", 0, ""

        fh.seek(cd_offset)
        cd = fh.read(cd_size)

        if len(cd) != cd_size:
            return False, f"Short read on Central Directory ({len(cd)} != {cd_size})", 0, ""

        pos = 0
        has_mcmeta = False
        entries: list[tuple[bytes, int, int, int]] = []
        while pos < cd_size:
            if pos + 46 > cd_size or cd[pos : pos + 4] != b"PK\x01\x02":
                return False, f"Invalid Central Directory header at entry #{len(entries)}", len(entries), ""
            comp_method = struct.unpack_from("<H", cd, pos + 10)[0]
            comp_size = struct.unpack_from("<I", cd, pos + 20)[0]
            name_len, extra_len, comment_len = struct.unpack_from("<HHH", cd, pos + 28)
            lfh_offset = struct.unpack_from("<I", cd, pos + 42)[0]
            name_start = pos + 46
            name_end = name_start + name_len
            if name_end > cd_size:
                return False, f"Truncated Central Directory entry name at entry #{len(entries)}", len(entries), ""
            name_bytes = cd[name_start:name_end]
            if name_bytes == b"pack.mcmeta":
                has_mcmeta = True
            entries.append((name_bytes, comp_method, comp_size, lfh_offset))
            pos = name_end + extra_len + comment_len

        if pos != cd_size:
            return False, f"Central Directory ended at {pos}, expected {cd_size}", len(entries), ""
        if not has_mcmeta:
            return False, "Output ZIP Central Directory is missing pack.mcmeta", len(entries), ""

        # Compute canonical order-independent digest (hash each unique payload offset once)
        payload_digests: dict[tuple[int, int], bytes] = {}
        entries.sort(key=lambda e: e[0])
        canon = hashlib.sha256()
        for name_bytes, comp_method, comp_size, lfh_offset in entries:
            pkey = (lfh_offset, comp_size)
            pdig = payload_digests.get(pkey)
            if pdig is None:
                if lfh_offset + 30 > cd_offset:
                    return False, f"LFH offset out of bounds for {name_bytes!r}", len(entries), ""
                fh.seek(lfh_offset)
                lfh = fh.read(30)
                if len(lfh) < 30 or lfh[:4] != b"PK\x03\x04":
                    return False, f"Invalid LFH signature for {name_bytes!r}", len(entries), ""
                lfh_nlen, lfh_elen = struct.unpack_from("<HH", lfh, 26)
                data_start = lfh_offset + 30 + lfh_nlen + lfh_elen
                if data_start + comp_size > cd_offset:
                    return False, f"Payload out of bounds for {name_bytes!r}", len(entries), ""
                if lfh_nlen or lfh_elen:
                    fh.seek(data_start)
                h = hashlib.blake2b(digest_size=16)
                rem = comp_size
                while rem > 0:
                    chunk = fh.read(min(rem, 65536))
                    if not chunk:
                        return False, f"Unexpected EOF reading payload for {name_bytes!r}", len(entries), ""
                    h.update(chunk)
                    rem -= len(chunk)
                pdig = h.digest()
                payload_digests[pkey] = pdig
            canon.update(struct.pack("<IHI", len(name_bytes), comp_method, comp_size))
            canon.update(name_bytes)
            canon.update(pdig)

    return True, "", len(entries), canon.hexdigest()


def ensure_empty_packobf_cache(cache_file: Path) -> None:
    """Create a valid empty PACKOBF001 cache file so cold runs emit zero 'Invalid cache file' warnings."""
    if not cache_file.is_file():
        cache_file.parent.mkdir(parents=True, exist_ok=True)
        cache_file.write_bytes(b"PACKOBF001" + struct.pack("<Q", 0))


def run_packobf(
    packobf_bin: Path,
    input_zip: Path,
    output_zip: Path,
    extra_args: list[str],
    *,
    cache_file: Path | None = None,
    num_threads: int | None = None,
    timeout: int = 300,
) -> tuple[int, str, float, list[str], list[str]]:
    """Run packobf_cli and return (returncode, clean_log, elapsed_s, errors, warnings)."""
    output_zip.parent.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(packobf_bin),
        "-i",
        str(input_zip),
        "-o",
        str(output_zip),
        "-l",
        "info",
    ]
    if cache_file is not None:
        ensure_empty_packobf_cache(cache_file)
        cmd.extend(["--cache-file", str(cache_file)])
    # clap makes every option in the Options group (including -n) conflict with a preset.
    has_thread_or_preset = any(
        arg.startswith(("-p", "-n")) or arg.partition("=")[0] in ("--preset", "--num-threads")
        for arg in extra_args
    )
    if num_threads is not None and not has_thread_or_preset:
        cmd.extend(["-n", str(num_threads)])
    cmd.extend(extra_args)

    start = time.monotonic()
    proc = subprocess.run(
        cmd,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
        timeout=timeout,
    )
    elapsed = time.monotonic() - start
    clean = strip_ansi(proc.stdout or "")
    errors: list[str] = []
    warnings: list[str] = []
    for line in clean.splitlines():
        s = line.strip()
        if "✘ Error:" in s or s.startswith("Error:"):
            errors.append(s)
        elif "⚠ Warning:" in s or s.startswith("Warning:"):
            warnings.append(s)
    return proc.returncode, clean, elapsed, errors, warnings


def resolve_profile_args(profile: str, mc_version: str, custom_args: list[str]) -> list[str]:
    if profile == "custom":
        return list(custom_args)
    if profile not in PROFILES:
        raise ValueError(f"Unknown profile '{profile}'. Available: {', '.join(PROFILES)}")
    target = MC_TO_TARGET.get(mc_version)
    resolved: list[str] = []
    for token in PROFILES[profile]:
        if token == "{target}":
            if not target:
                raise ValueError(f"No PackOBF --target-version mapping known for Minecraft {mc_version}")
            resolved.append(target)
        else:
            resolved.append(token)
    return resolved


# ---------------------------------------------------------------------------
# Minecraft log analysis
# ---------------------------------------------------------------------------

def analyze_minecraft_output(
    returncode: int,
    output: str,
    strict_warnings: bool = False,
    expected_pack_id: str | None = None,
) -> tuple[bool, list[str]]:
    """Inspect Minecraft client logs for resource-pack failures or asset errors."""
    issues: list[str] = []
    pending_gl_error: list[str] = []
    saw_pack_reload = False
    pack_re = (
        re.compile(rf"Reloading ResourceManager:.*{re.escape(expected_pack_id)}")
        if expected_pack_id
        else MC_PACK_RELOADED_DEFAULT_RE
    )

    def flush_pending_gl_error() -> None:
        for gl_line in pending_gl_error:
            issues.append(f"ERROR: {gl_line}")
        pending_gl_error.clear()

    for raw_line in output.splitlines():
        line = strip_ansi(raw_line).strip()
        if not line:
            continue

        if pack_re.search(line):
            saw_pack_reload = True

        if MC_IGNORED_RE.search(line):
            if pending_gl_error and MC_ERROR_LEVEL_RE.search(line):
                pending_gl_error.clear()
            continue

        if MC_FATAL_RE.search(line):
            issues.append(f"FATAL: {line}")
            continue

        if MC_ASSET_ERROR_RE.search(line):
            issues.append(f"ASSET: {line}")
            continue

        if MC_ERROR_LEVEL_RE.search(line):
            if "########## GL ERROR ##########" in line:
                flush_pending_gl_error()
                pending_gl_error.append(line)
                continue
            if len(pending_gl_error) == 1 and line.partition("]:")[2].strip().startswith("@ "):
                pending_gl_error.append(line)
                continue
            flush_pending_gl_error()
            issues.append(f"ERROR: {line}")
            continue

        if strict_warnings and MC_WARN_LEVEL_RE.search(line):
            issues.append(f"WARN: {line}")

    flush_pending_gl_error()

    if returncode != 0:
        issues.insert(0, f"EXIT: Minecraft test runner exited with code {returncode}")

    if not saw_pack_reload:
        label = expected_pack_id or "file/pack.zip"
        issues.insert(0, f"LOAD: Minecraft never logged Reloading ResourceManager with {label}")

    seen: set[str] = set()
    unique_issues: list[str] = []
    for item in issues:
        if item not in seen:
            seen.add(item)
            unique_issues.append(item)

    return len(unique_issues) == 0, unique_issues


# ---------------------------------------------------------------------------
# One-time Minecraft version preparation, Mojang mappings, and agent compilation
# ---------------------------------------------------------------------------

def parse_reload_symbols_from_mappings(mappings_text: str) -> dict[str, str]:
    """Extract obfuscated class/method names for PackReloadAgent from Mojang client_mappings."""
    symbols = dict(DEFAULT_RELOAD_SYMBOLS)
    cur_class = ""
    for raw in mappings_text.splitlines():
        if not raw or raw.startswith("#"):
            continue
        if not raw.startswith(" "):
            if raw.startswith("net.minecraft.client.Minecraft -> "):
                cur_class = "mc"
                symbols["mcClass"] = raw.split(" -> ", 1)[1].rstrip(":").strip()
            elif raw.startswith("net.minecraft.server.packs.repository.PackRepository -> "):
                cur_class = "repo"
            elif raw.startswith("net.minecraft.util.thread.BlockableEventLoop -> "):
                cur_class = "loop"
            else:
                cur_class = ""
            continue

        if not cur_class or " -> " not in raw:
            continue
        lhs, rhs = raw.strip().rsplit(" -> ", 1)
        obf_name = rhs.strip()
        # Strip optional leading line numbers like "1032:1032:"
        if ":" in lhs.split(" ", 1)[0]:
            lhs = lhs.split(":", 2)[-1]

        if cur_class == "mc":
            if lhs == "net.minecraft.client.Minecraft getInstance()":
                symbols["getInstance"] = obf_name
            elif lhs == "net.minecraft.client.gui.screens.Overlay getOverlay()":
                symbols["getOverlay"] = obf_name
            elif lhs == "boolean isGameLoadFinished()":
                symbols["isGameLoadFinished"] = obf_name
            elif lhs == "net.minecraft.server.packs.repository.PackRepository getResourcePackRepository()":
                symbols["getRepo"] = obf_name
            elif lhs == "java.util.concurrent.CompletableFuture reloadResourcePacks()":
                symbols["reload"] = obf_name
        elif cur_class == "repo":
            if lhs == "void reload()":
                symbols["repoReload"] = obf_name
            elif lhs == "void setSelected(java.util.Collection)":
                symbols["repoSetSelected"] = obf_name
            elif lhs == "java.util.Collection getSelectedIds()":
                symbols["repoGetSelectedIds"] = obf_name
        elif cur_class == "loop":
            if lhs == "void execute(java.lang.Runnable)":
                symbols["execute"] = obf_name
    return symbols


def resolve_reload_symbols(version_json_path: Path) -> dict[str, str]:
    """Resolve reload class/method names (unobfuscated for 26.1+, cached client_mappings for 1.21.x)."""
    cache_path = version_json_path.parent / "packobf_reload_map.json"
    if cache_path.is_file():
        try:
            cached = json.loads(cache_path.read_text(encoding="utf-8"))
            if "isGameLoadFinished" in cached:
                return cached
        except Exception:
            pass

    meta = json.loads(version_json_path.read_text(encoding="utf-8"))
    cm = meta.get("downloads", {}).get("client_mappings")
    if not cm or not cm.get("url"):
        symbols = dict(DEFAULT_RELOAD_SYMBOLS)
    else:
        req = urllib.request.Request(cm["url"], headers={"User-Agent": "packobf-test-runner/1.0"})
        with urllib.request.urlopen(req, timeout=30) as resp:
            mappings_text = resp.read().decode("utf-8")
        symbols = parse_reload_symbols_from_mappings(mappings_text)

    cache_path.write_text(json.dumps(symbols, indent=2) + "\n", encoding="utf-8")
    return symbols


AGENT_BUILD_LOCK = threading.Lock()


def ensure_agent_jar(mc_root: Path, javac: Path, jar_tool: Path) -> Path | None:
    """Compile tools/mc-test-resource-pack/PackReloadAgent.java once into a cached agent JAR."""
    if not DEFAULT_AGENT_SRC.is_file() or not javac.is_file() or not jar_tool.is_file():
        return None
    with AGENT_BUILD_LOCK:
        agent_jar = mc_root / "packobf-reload-agent.jar"
        if agent_jar.is_file() and agent_jar.stat().st_mtime >= DEFAULT_AGENT_SRC.stat().st_mtime:
            return agent_jar

        with tempfile.TemporaryDirectory(prefix="packobf_agent_") as td:
            tmp = Path(td)
            manifest = tmp / "MANIFEST.MF"
            manifest.write_text(
                "Manifest-Version: 1.0\nPremain-Class: packobf.harness.PackReloadAgent\n",
                encoding="utf-8",
            )
            compile_proc = subprocess.run(
                [str(javac), "--release", "17", "-d", str(tmp), str(DEFAULT_AGENT_SRC)],
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                errors="replace",
            )
            if compile_proc.returncode != 0:
                raise RuntimeError(
                    f"Failed compiling {DEFAULT_AGENT_SRC} with {javac} (rc={compile_proc.returncode}):\n"
                    f"{compile_proc.stdout}"
                )
            tmp_jar = mc_root / f".packobf-reload-agent.{os.getpid()}.jar"
            jar_proc = subprocess.run(
                [str(jar_tool), "cfm", str(tmp_jar), str(manifest), "-C", str(tmp), "packobf"],
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                errors="replace",
            )
            if jar_proc.returncode != 0:
                raise RuntimeError(
                    f"Failed packaging {tmp_jar} with {jar_tool} (rc={jar_proc.returncode}):\n"
                    f"{jar_proc.stdout}"
                )
            os.replace(tmp_jar, agent_jar)
        return agent_jar


def prepare_minecraft_version(
    mc_tester: Path,
    mc_version: str,
    *,
    verify_install: bool = False,
    compile_agent: bool = True,
) -> PreparedVersion:
    """Prepare a Minecraft version once via mc-test-resource-pack --prepare-only."""
    cmd = [sys.executable, str(mc_tester), "--prepare-only", "--version", mc_version]
    if verify_install:
        cmd.append("--verify-install")
    proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    if proc.returncode != 0:
        raise RuntimeError(f"Failed preparing Minecraft {mc_version} (rc={proc.returncode}):\n{proc.stdout}")

    payload: dict[str, Any] | None = None
    for line in (proc.stdout or "").splitlines():
        if line.startswith("@@PREPARE_JSON@@"):
            payload = json.loads(line[len("@@PREPARE_JSON@@") :])
            break
    if payload is None:
        raise RuntimeError(f"mc-test-resource-pack --prepare-only did not emit metadata:\n{proc.stdout}")

    mc_root = Path(payload["mc_root"])
    java = Path(payload["java"])
    javac = Path(payload["javac"])
    jar_tool = Path(payload["jar"])
    version_json = Path(payload["version_json"])
    symbols = dict(DEFAULT_RELOAD_SYMBOLS)
    agent_jar = None
    if compile_agent:
        try:
            candidate = ensure_agent_jar(mc_root, javac, jar_tool)
            if candidate is not None:
                symbols = resolve_reload_symbols(version_json)
                agent_jar = candidate
        except Exception as exc:
            safe_print(f"  [MC {mc_version}] Could not prepare hot reload ({exc}). Using isolated launches.")

    return PreparedVersion(
        mc_version=mc_version,
        mc_root=mc_root,
        java=java,
        javac=javac,
        jar=jar_tool,
        version_json=version_json,
        base_command=list(payload["base_command"]),
        reload_symbols=symbols,
        agent_jar=agent_jar,
    )


# ---------------------------------------------------------------------------
# Fast isolated gameDir + persistent hot-reload Minecraft worker
# ---------------------------------------------------------------------------

def write_fast_options(game_dir: Path, resource_packs: list[str]) -> None:
    """Write minimal options.txt disabling narrator/tutorial/audio overhead."""
    lines = [
        "resourcePacks:" + json.dumps(resource_packs, separators=(",", ":")),
        "narrator:0",
        "tutorialStep:none",
        "soundCategory_master:0.0",
        "pauseOnLostFocus:false",
        "skipMultiplayerWarning:true",
        "onboardAccessibility:false",
    ]
    (game_dir / "options.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def customize_mc_command(
    base_command: list[str],
    game_dir: Path,
    *,
    extra_jvm_args: list[str] | None = None,
) -> list[str]:
    """Clone base_command with an isolated --gameDir and optional JVM args."""
    cmd = list(base_command)
    replaced = False
    for idx in range(len(cmd) - 1):
        if cmd[idx] == "--gameDir":
            cmd[idx + 1] = str(game_dir)
            replaced = True
            break
    if not replaced:
        cmd.extend(["--gameDir", str(game_dir)])
    if extra_jvm_args:
        cmd[1:1] = extra_jvm_args
    return cmd


def run_oneshot_isolated_mc(
    prep: PreparedVersion,
    pack_zip: Path,
    worker_dir: Path,
    *,
    timeout: int = 120,
    settle_seconds: float = 1.0,
    strict_warnings: bool = False,
    verbose: bool = False,
    stop_event: threading.Event | None = None,
) -> McOutcome:
    """Fast isolated one-shot Minecraft launch (no .venv re-exec, no install_game check)."""
    rp_dir = worker_dir / "resourcepacks"
    rp_dir.mkdir(parents=True, exist_ok=True)
    staged = rp_dir / "pack.zip"
    link_or_copy(pack_zip, staged)
    write_fast_options(worker_dir, ["vanilla", "file/pack.zip"])

    cmd = customize_mc_command(prep.base_command, worker_dir)
    start = time.monotonic()
    proc = subprocess.Popen(
        cmd,
        cwd=worker_dir,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        bufsize=0,
        **_popen_group_kwargs(),
    )
    t: threading.Thread | None = None
    lines: list[str] = []
    saw_pack = False
    saw_atlas = False
    eof_seen = False
    last_output = start
    pack_re = re.compile(r"Reloading ResourceManager:.*file/pack\.zip")
    rc = 0

    try:
        register_process(proc)
        out_q: queue.Queue[str | None] = queue.Queue()

        def _reader() -> None:
            assert proc.stdout is not None
            try:
                for raw in proc.stdout:
                    out_q.put(raw.decode(errors="replace"))
            except ValueError:
                pass
            finally:
                out_q.put(None)

        t = threading.Thread(target=_reader, daemon=True)
        t.start()

        while True:
            if stop_event is not None and stop_event.is_set():
                rc = 130
                break
            try:
                line = out_q.get(timeout=0.05)
            except queue.Empty:
                line = ""
            if line is None:
                eof_seen = True
                if proc.poll() is not None:
                    rc = proc.returncode or 1
                    break
                continue
            if line:
                if pack_re.search(line):
                    saw_pack = True
                    saw_atlas = False
                if "Caught error loading resourcepacks, removing all selected resourcepacks" in line:
                    lines.append(line)
                    rc = 1
                    break
                if saw_pack:
                    lines.append(line)
                    if verbose:
                        safe_print(f"    | {line.rstrip()}")
                    if "Created:" in line and "atlas/blocks.png" in line:
                        saw_atlas = True
                    last_output = time.monotonic()
            if eof_seen and proc.poll() is not None:
                rc = proc.returncode or 1
                break
            now = time.monotonic()
            if now - start > timeout:
                stage_desc = "for pack load to settle" if saw_pack else "waiting for pack load"
                lines.append(f"mc-test-resource-pack: timed out after {timeout}s {stage_desc}\n")
                rc = 124
                break
            if saw_atlas and now - last_output >= settle_seconds:
                rc = 0
                break
    except InterruptedError:
        rc = 130
    finally:
        terminate_process(proc)
        if t is not None:
            t.join(timeout=2)
        staged.unlink(missing_ok=True)

    elapsed = time.monotonic() - start
    log_text = "".join(lines)
    ok, issues = analyze_minecraft_output(rc, log_text, strict_warnings=strict_warnings, expected_pack_id="file/pack.zip")
    return McOutcome(ok=ok, returncode=rc, elapsed_seconds=elapsed, log_text=log_text, issues=issues, mode="oneshot")


def run_custom_mc_tester(
    mc_tester: Path,
    pack_zip: Path,
    mc_version: str,
    *,
    timeout: int = 300,
    strict_warnings: bool = False,
    verbose: bool = False,
    stop_event: threading.Event | None = None,
) -> McOutcome:
    """Invoke a custom --mc-tester script directly in its own process group."""
    cmd = [sys.executable, str(mc_tester), str(pack_zip), "--version", mc_version]
    start = time.monotonic()
    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
        bufsize=1,
        **_popen_group_kwargs(),
    )
    out_lines: list[str] = []
    t: threading.Thread | None = None
    rc = 0

    try:
        register_process(proc)

        def _reader() -> None:
            assert proc.stdout is not None
            try:
                for line in proc.stdout:
                    out_lines.append(line)
                    if verbose:
                        safe_print(f"    | {line.rstrip()}")
            except ValueError:
                pass

        t = threading.Thread(target=_reader, daemon=True)
        t.start()

        deadline = start + timeout
        while True:
            polled = proc.poll()
            if polled is not None:
                rc = polled
                break
            if stop_event is not None and stop_event.is_set():
                rc = 130
                break
            if time.monotonic() >= deadline:
                rc = 124
                out_lines.append(f"\nmc-test-resource-pack: timed out after {timeout}s\n")
                break
            time.sleep(0.05)
    except InterruptedError:
        rc = 130
    finally:
        terminate_process(proc)
        if t is not None:
            t.join(timeout=2)

    out = "".join(out_lines)
    elapsed = time.monotonic() - start
    ok, issues = analyze_minecraft_output(rc, out, strict_warnings=strict_warnings)
    return McOutcome(ok=ok, returncode=rc, elapsed_seconds=elapsed, log_text=out, issues=issues, mode="custom")


class PersistentMcWorker:
    """Single long-lived Minecraft JVM that tests many resource packs via hot-reload."""

    def __init__(
        self,
        prep: PreparedVersion,
        worker_dir: Path,
        *,
        boot_timeout: int = 120,
        reload_timeout: int = 60,
        verbose: bool = False,
        stop_event: threading.Event | None = None,
    ) -> None:
        self.prep = prep
        self.worker_dir = worker_dir
        self.boot_timeout = boot_timeout
        self.reload_timeout = reload_timeout
        self.verbose = verbose
        self.stop_event = stop_event
        self._lock = threading.Lock()
        self.proc: subprocess.Popen[str] | None = None
        self.out_q: queue.Queue[str | None] = queue.Queue()
        self.reader_thread: threading.Thread | None = None
        self.unsupported_reason: str | None = None
        self._seq = 0
        self._prev_staged: Path | None = None

    def start(self) -> bool:
        """Boot Minecraft once until @@PACKOBF_READY@@. Returns False if agent is unsupported."""
        assert self.prep.agent_jar is not None
        self.close()
        if self.stop_event is not None and self.stop_event.is_set():
            return False

        rp_dir = self.worker_dir / "resourcepacks"
        if rp_dir.exists():
            shutil.rmtree(rp_dir, ignore_errors=True)
        rp_dir.mkdir(parents=True, exist_ok=True)
        write_fast_options(self.worker_dir, ["vanilla"])

        jvm_args = [
            f"-javaagent:{self.prep.agent_jar}",
            f"-Dpackobf.reloadTimeoutSec={self.reload_timeout}",
        ]
        for key, val in self.prep.reload_symbols.items():
            jvm_args.append(f"-Dpackobf.{key}={val}")

        cmd = customize_mc_command(self.prep.base_command, self.worker_dir, extra_jvm_args=jvm_args)
        out_q: queue.Queue[str | None] = queue.Queue()
        proc = subprocess.Popen(
            cmd,
            cwd=self.worker_dir,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
            bufsize=1,
            **_popen_group_kwargs(),
        )
        with self._lock:
            self.out_q = out_q
            self.proc = proc

        try:
            register_process(proc)

            def _reader() -> None:
                assert proc.stdout is not None
                try:
                    for line in proc.stdout:
                        out_q.put(line)
                except ValueError:
                    pass
                finally:
                    out_q.put(None)

            reader = threading.Thread(target=_reader, daemon=True)
            with self._lock:
                self.reader_thread = reader
            reader.start()

            deadline = time.monotonic() + self.boot_timeout
            boot_lines: list[str] = []
            while time.monotonic() < deadline:
                if self.stop_event is not None and self.stop_event.is_set():
                    self.close()
                    return False
                remaining = max(0.05, min(0.25, deadline - time.monotonic()))
                try:
                    line = out_q.get(timeout=remaining)
                except queue.Empty:
                    if proc.poll() is not None:
                        self.unsupported_reason = f"Minecraft exited early during boot (rc={proc.returncode})"
                        self.close()
                        return False
                    continue

                if line is None:
                    rc = proc.poll()
                    self.unsupported_reason = f"Minecraft closed before ready (rc={rc}): " + "".join(boot_lines[-10:])
                    self.close()
                    return False

                boot_lines.append(line)
                if "@@PACKOBF_READY@@" in line:
                    return True
                if "@@PACKOBF_UNSUPPORTED" in line:
                    self.unsupported_reason = line.strip()
                    self.close()
                    return False

            self.unsupported_reason = f"Timed out after {self.boot_timeout}s waiting for Minecraft boot"
            self.close()
            return False
        except InterruptedError:
            self.close()
            return False
        except BaseException:
            self.close()
            raise

    def is_alive(self) -> bool:
        with self._lock:
            proc = self.proc
        return proc is not None and proc.poll() is None

    def test_pack(self, pack_zip: Path, *, strict_warnings: bool = False) -> McOutcome:
        """Hot-reload pack_zip inside the running Minecraft client and return its isolated McOutcome."""
        with self._lock:
            proc = self.proc
            out_q = self.out_q
        assert proc is not None and proc.stdin is not None
        self._seq += 1
        token = f"t{self._seq}"
        staged_name = f"pack_{token}.zip"
        pack_id = f"file/{staged_name}"
        staged_path = self.worker_dir / "resourcepacks" / staged_name
        link_or_copy(pack_zip, staged_path)

        # Remove the previous iteration's staged pack now that Minecraft has moved off it
        if self._prev_staged is not None and self._prev_staged != staged_path:
            self._prev_staged.unlink(missing_ok=True)
        self._prev_staged = staged_path

        # Drain any stale lines emitted between tests
        while True:
            try:
                out_q.get_nowait()
            except queue.Empty:
                break

        start = time.monotonic()
        try:
            proc.stdin.write(f"TEST {token} {pack_id}\n")
            proc.stdin.flush()
        except OSError as exc:
            self.close()
            return McOutcome(
                ok=False,
                returncode=1,
                elapsed_seconds=time.monotonic() - start,
                log_text=f"Failed writing to Minecraft worker stdin: {exc}\n",
                issues=[f"EXIT: Minecraft worker stdin closed ({exc})"],
                mode="reuse",
            )

        begin_marker = f"@@PACKOBF_BEGIN {token}@@"
        end_prefix = f"@@PACKOBF_END {token} "
        capturing = False
        rollback_seen = False
        captured: list[str] = []
        deadline = start + self.reload_timeout
        rc = 0

        while time.monotonic() < deadline:
            if self.stop_event is not None and self.stop_event.is_set():
                rc = 130
                self.close()
                break
            remaining = max(0.02, min(0.2, deadline - time.monotonic()))
            try:
                line = out_q.get(timeout=remaining)
            except queue.Empty:
                if proc.poll() is not None:
                    rc = proc.returncode or 1
                    captured.append(f"mc-test-resource-pack: Minecraft exited with status {rc}\n")
                    self.close()
                    break
                continue

            if line is None:
                rc = proc.poll() or 1
                captured.append(f"mc-test-resource-pack: Minecraft exited with status {rc}\n")
                self.close()
                break

            if begin_marker in line:
                capturing = True
                continue

            if end_prefix in line:
                if "REJECTED" in line or "ERROR" in line:
                    captured.append(line)
                    rc = 1
                if "ERROR timeout" in line:
                    self.close()
                break

            if capturing:
                captured.append(line)
                if self.verbose:
                    safe_print(f"    | {line.rstrip()}")
                if (
                    not rollback_seen
                    and "Caught error loading resourcepacks, removing all selected resourcepacks" in line
                ):
                    # PackReloadAgent detects rollback and emits @@PACKOBF_END ... ERROR rollback@@
                    # after vanilla recovery completes (~1-3s). Cap the wait as a fallback in case
                    # recovery itself stalls so Minecraft never stays hung for the full reload_timeout.
                    rollback_seen = True
                    deadline = min(deadline, time.monotonic() + 20.0)
        else:
            rc = 1 if rollback_seen else 124
            if rollback_seen:
                captured.append("mc-test-resource-pack: timed out waiting for rollback recovery; closing client\n")
            else:
                captured.append(f"mc-test-resource-pack: timed out after {self.reload_timeout}s reloading {pack_id}\n")
            self.close()

        elapsed = time.monotonic() - start
        log_text = "".join(captured)
        ok, issues = analyze_minecraft_output(
            rc, log_text, strict_warnings=strict_warnings, expected_pack_id=pack_id
        )
        return McOutcome(ok=ok, returncode=rc, elapsed_seconds=elapsed, log_text=log_text, issues=issues, mode="reuse")

    def close(self) -> None:
        with self._lock:
            proc = self.proc
            self.proc = None
            reader = self.reader_thread
            self.reader_thread = None

        if proc is not None:
            if proc.poll() is None and proc.stdin is not None:
                try:
                    proc.stdin.write("QUIT\n")
                    proc.stdin.flush()
                except Exception:
                    pass
                try:
                    proc.stdin.close()
                except Exception:
                    pass
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    pass
            terminate_process(proc)

        if reader is not None and reader is not threading.current_thread():
            reader.join(timeout=2)
        if self._prev_staged is not None:
            self._prev_staged.unlink(missing_ok=True)
            self._prev_staged = None


def run_mc_shard(
    shard_id: int,
    prep: PreparedVersion,
    jobs: list[tuple[str, Path, str]],  # (dedup_key, zip_path, display_label)
    workers_root: Path,
    *,
    reuse_client: bool,
    timeout: int,
    strict_warnings: bool,
    verbose: bool,
    stop_event: threading.Event,
    stop_on_fail: bool,
) -> dict[str, McOutcome]:
    """Execute a shard of unique packs for a single Minecraft version."""
    worker_dir = workers_root / f"w_{shard_id}_{prep.mc_version.replace('.', '_')}"
    worker_dir.mkdir(parents=True, exist_ok=True)
    outcomes: dict[str, McOutcome] = {}

    use_persistent = reuse_client and prep.agent_jar is not None
    worker: PersistentMcWorker | None = None

    try:
        if use_persistent:
            worker = PersistentMcWorker(
                prep,
                worker_dir,
                boot_timeout=timeout,
                reload_timeout=min(timeout, 90),
                verbose=verbose,
                stop_event=stop_event,
            )
            if not worker.start():
                if stop_event.is_set():
                    return outcomes
                safe_print(
                    f"  [MC {prep.mc_version} w{shard_id}] Hot-reload agent unavailable "
                    f"({worker.unsupported_reason}); falling back to fast one-shot launches."
                )
                worker = None
                use_persistent = False

        for dedup_key, zip_path, label in jobs:
            if stop_event.is_set():
                break

            if use_persistent and worker is not None:
                if not worker.is_alive():
                    if not worker.start():
                        if stop_event.is_set():
                            break
                        worker = None
                        use_persistent = False
                if use_persistent and worker is not None:
                    res = worker.test_pack(zip_path, strict_warnings=strict_warnings)
                    if stop_event.is_set() and res.returncode == 130:
                        break
                    outcomes[dedup_key] = res
                    if not res.ok and stop_on_fail:
                        stop_event.set()
                    continue

            res = run_oneshot_isolated_mc(
                prep,
                zip_path,
                worker_dir,
                timeout=timeout,
                strict_warnings=strict_warnings,
                verbose=verbose,
                stop_event=stop_event,
            )
            if stop_event.is_set() and res.returncode == 130:
                break
            outcomes[dedup_key] = res
            if not res.ok and stop_on_fail:
                stop_event.set()
    finally:
        if worker is not None:
            worker.close()
        shutil.rmtree(worker_dir, ignore_errors=True)

    return outcomes


# ---------------------------------------------------------------------------
# CLI & main orchestration
# ---------------------------------------------------------------------------

def parse_args() -> argparse.Namespace:
    cpu = os.cpu_count() or 4
    default_mc_jobs = min(4, max(1, cpu // 2))
    parser = argparse.ArgumentParser(
        description="Run PackOBF on resource packs in parallel and verify them rapidly in Minecraft.",
    )
    parser.add_argument(
        "packs",
        nargs="*",
        type=Path,
        help="optional explicit resource pack ZIP file(s) or directories (default: use --packs-dir)",
    )
    parser.add_argument(
        "--packs-dir",
        type=Path,
        default=DEFAULT_PACKS_DIR,
        help=f"directory containing generated packs & manifest.json (default: {DEFAULT_PACKS_DIR})",
    )
    parser.add_argument(
        "--work-dir",
        type=Path,
        default=DEFAULT_WORK_DIR,
        help=f"directory for obfuscated outputs, cache, logs, and report.json (default: {DEFAULT_WORK_DIR})",
    )
    parser.add_argument(
        "--generate",
        action="store_true",
        help="run tools/generate_test_packs.py before testing (also auto-runs if default --packs-dir is empty)",
    )
    parser.add_argument(
        "--extra-random",
        type=int,
        default=0,
        help="pass --extra-random N when invoking generate_test_packs.py",
    )
    parser.add_argument(
        "--packobf-bin",
        type=Path,
        default=None,
        help="path to packobf_cli executable (default: auto-detect target/release or target/debug)",
    )
    parser.add_argument(
        "--build",
        action="store_true",
        help="build packobf_cli with cargo before running tests",
    )
    parser.add_argument(
        "--debug-build",
        action="store_true",
        help="prefer/build debug packobf_cli instead of release",
    )
    parser.add_argument(
        "--mc-tester",
        type=Path,
        default=DEFAULT_MC_TESTER,
        help=f"path to mc-test-resource-pack/script.py (default: {DEFAULT_MC_TESTER})",
    )
    parser.add_argument(
        "--profiles",
        default="obf-shaders,target",
        help=f"comma-separated PackOBF option profiles to test (default: obf-shaders,target; available: {', '.join(PROFILES)})",
    )
    parser.add_argument(
        "--packobf-args",
        default="",
        help="custom packobf_cli flags (overrides --profiles with a single 'custom' profile)",
    )
    parser.add_argument(
        "--mc-versions",
        default="",
        help="comma-separated Minecraft versions to test (filters packs to those compatible with these versions, e.g. '26.4.1')",
    )
    parser.add_argument(
        "--all-versions",
        action="store_true",
        help="test multi-version packs against every Minecraft version they declare (default: test each pack's default_mc_version)",
    )
    parser.add_argument(
        "--filter",
        default="",
        help="only test packs whose name contains this substring",
    )
    parser.add_argument(
        "--size-tier",
        default="",
        help="only test packs matching this size tier (tiny, small, medium, large)",
    )
    parser.add_argument(
        "--packobf-jobs",
        type=int,
        default=0,
        help="parallel PackOBF workers (default: auto based on CPU cores & pack count)",
    )
    parser.add_argument(
        "--mc-jobs",
        type=int,
        default=default_mc_jobs,
        help=f"parallel Minecraft client workers (default: {default_mc_jobs})",
    )
    parser.add_argument(
        "--no-reuse-client",
        action="store_true",
        help="disable persistent hot-reload Minecraft workers and boot a fresh client per pack",
    )
    parser.add_argument(
        "--no-cache",
        action="store_true",
        help="disable per-pack PackOBF --cache-file reuse across profiles",
    )
    parser.add_argument(
        "--no-dedup",
        action="store_true",
        help="disable SHA-256 deduplication of identical obfuscated packs before Minecraft testing",
    )
    parser.add_argument(
        "--verify-install",
        action="store_true",
        help="force Mojang version/file verification even when Minecraft versions are already installed",
    )
    parser.add_argument(
        "--also-test-original",
        action="store_true",
        help="also verify each un-obfuscated pack in Minecraft as a baseline check",
    )
    parser.add_argument(
        "--skip-minecraft",
        action="store_true",
        help="only run PackOBF and ZIP Central Directory validation without launching Minecraft",
    )
    parser.add_argument(
        "--fail-on-packobf-warnings",
        action="store_true",
        help="treat PackOBF warnings (e.g. unused/broken references) as test failures",
    )
    parser.add_argument(
        "--strict-mc-warnings",
        action="store_true",
        help="treat any non-ignored Minecraft WARN log line as a failure",
    )
    parser.add_argument(
        "--timeout",
        type=int,
        default=180,
        help="timeout in seconds for Minecraft boot / PackOBF execution (default: 180)",
    )
    parser.add_argument(
        "--keep-outputs",
        action="store_true",
        help="keep obfuscated ZIP files in work-dir/obfuscated/ after testing",
    )
    parser.add_argument(
        "--stop-on-fail",
        action="store_true",
        help="stop scheduling remaining tests after the first failure",
    )
    parser.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="stream Minecraft client logs to stdout while running",
    )
    return parser.parse_args()


def main() -> int:
    global _SHUTDOWN_REQUESTED
    with ACTIVE_PROCS_LOCK:
        _SHUTDOWN_REQUESTED = False

    stop_event = threading.Event()
    interrupted_signals: list[int] = []
    old_handlers: dict[int, Any] = {}

    def _signal_handler(signum: int, _frame: Any) -> None:
        if interrupted_signals:
            _force_kill_active_processes_now()
        else:
            interrupted_signals.append(signum)
            stop_event.set()
        if signum == signal.SIGINT:
            raise KeyboardInterrupt
        raise SystemExit(128 + signum)

    for sig_name in ("SIGINT", "SIGTERM", "SIGHUP"):
        sig = getattr(signal, sig_name, None)
        if sig is not None:
            try:
                old_handlers[sig] = signal.signal(sig, _signal_handler)
            except (OSError, ValueError):
                pass

    try:
        return _run_main(stop_event)
    except KeyboardInterrupt:
        stop_event.set()
        terminate_all_processes()
        print("\nInterrupted; closed all running Minecraft instances.", file=sys.stderr, flush=True)
        return 130
    except SystemExit as exc:
        stop_event.set()
        terminate_all_processes()
        code = exc.code if isinstance(exc.code, int) else 1
        if interrupted_signals:
            print(f"\nTerminated (signal {interrupted_signals[0]}); closed all running Minecraft instances.", file=sys.stderr, flush=True)
        return code
    finally:
        stop_event.set()
        terminate_all_processes()
        for sig, old in old_handlers.items():
            try:
                signal.signal(sig, old)
            except (OSError, ValueError):
                pass


def _run_main(stop_event: threading.Event) -> int:
    total_start = time.monotonic()
    args = parse_args()

    packs_dir = args.packs_dir.expanduser().resolve()
    work_dir = args.work_dir.expanduser().resolve()
    mc_tester = args.mc_tester.expanduser().resolve()
    is_default_tester = mc_tester == DEFAULT_MC_TESTER.resolve()

    if not args.skip_minecraft and not mc_tester.is_file():
        print(f"Error: mc-test-resource-pack script not found at {mc_tester}", file=sys.stderr)
        return 2

    should_generate = args.generate or (
        not args.packs
        and packs_dir == DEFAULT_PACKS_DIR.resolve()
        and (not packs_dir.exists() or not any(packs_dir.glob("*.zip")))
    )
    if should_generate:
        gen_cmd = [sys.executable, str(DEFAULT_GENERATOR), "-o", str(packs_dir)]
        if args.extra_random > 0:
            gen_cmd.extend(["--extra-random", str(args.extra_random)])
        print(f"Running pack generator: {' '.join(gen_cmd)}", flush=True)
        subprocess.run(gen_cmd, check=True)

    pack_infos = discover_packs(packs_dir, args.packs)
    if not pack_infos:
        print(f"No resource pack ZIPs found in {packs_dir}. Run tools/generate_test_packs.py first.", file=sys.stderr)
        return 2

    if args.filter:
        pack_infos = [p for p in pack_infos if args.filter.lower() in p.name.lower()]
    if args.size_tier:
        pack_infos = [p for p in pack_infos if p.size_tier == args.size_tier]

    requested_mc_versions = [v.strip() for v in args.mc_versions.split(",") if v.strip()]
    custom_args = shlex.split(args.packobf_args) if args.packobf_args else []
    profiles = ["custom"] if custom_args else [p.strip() for p in args.profiles.split(",") if p.strip()]
    for prof in profiles:
        if prof != "custom" and prof not in PROFILES:
            print(f"Unknown profile '{prof}'. Available: {', '.join(PROFILES)}", file=sys.stderr)
            return 2

    packobf_bin = find_or_build_packobf(args.packobf_bin, args.build, args.debug_build)
    print(f"Using PackOBF binary: {packobf_bin}")
    if not args.skip_minecraft:
        mode_desc = (
            "custom script"
            if not is_default_tester
            else ("persistent hot-reload" if not args.no_reuse_client else "isolated one-shot")
        )
        print(f"Using MC tester:      {mc_tester} ({mode_desc}, mc_jobs={args.mc_jobs})")

    # Build concrete test matrix: (PackInfo, mc_version, profile, obf_args)
    cases: list[tuple[PackInfo, str, str, list[str]]] = []
    for info in pack_infos:
        if requested_mc_versions:
            versions_to_test = [v for v in requested_mc_versions if info.supports(v)]
        elif args.all_versions:
            versions_to_test = list(info.mc_versions)
        else:
            versions_to_test = [info.default_mc_version]

        for mc_ver in versions_to_test:
            for profile in profiles:
                if profile == "target" and mc_ver not in MC_TO_TARGET:
                    continue
                obf_args = resolve_profile_args(profile, mc_ver, custom_args)
                cases.append((info, mc_ver, profile, obf_args))

    if not cases:
        print("No test cases matched your filters (--filter / --size-tier / --mc-versions).", file=sys.stderr)
        return 2

    logs_dir = work_dir / "logs"
    obf_dir = work_dir / "obfuscated"
    cache_dir = work_dir / "cache"
    workers_dir = work_dir / "mc_workers"
    logs_dir.mkdir(parents=True, exist_ok=True)
    obf_dir.mkdir(parents=True, exist_ok=True)

    # -----------------------------------------------------------------------
    # Stage 1: Deduplicated, parallel PackOBF execution with per-pack caching
    # -----------------------------------------------------------------------
    # Unique PackOBF jobs keyed by input archive and CLI arguments.
    unique_obf_by_pack: dict[str, list[tuple[tuple[str, tuple[str, ...]], PackInfo, list[str], Path]]] = defaultdict(list)
    seen_obf_keys: set[tuple[str, tuple[str, ...]]] = set()
    for info, _mc_ver, _profile, obf_args in cases:
        key = (info.artifact_id, tuple(obf_args))
        if key in seen_obf_keys:
            continue
        seen_obf_keys.add(key)
        args_hash = hashlib.blake2b(" ".join(obf_args).encode(), digest_size=4).hexdigest()
        out_zip = obf_dir / f"{info.artifact_id}__{args_hash}.zip"
        unique_obf_by_pack[info.artifact_id].append((key, info, obf_args, out_zip))

    # Largest packs first so long poles start immediately (LPT scheduling)
    pack_groups = sorted(
        unique_obf_by_pack.values(),
        key=lambda grp: grp[0][1].size_bytes,
        reverse=True,
    )

    cpu_count = os.cpu_count() or 4
    default_packobf_jobs = min(max(2, cpu_count // 2), len(pack_groups), 6)
    packobf_jobs = args.packobf_jobs if args.packobf_jobs > 0 else default_packobf_jobs
    packobf_jobs = max(1, packobf_jobs)
    threads_per_worker = max(2, cpu_count // packobf_jobs)

    obf_start = time.monotonic()
    print(
        f"\n[Stage 1] Running PackOBF: {len(seen_obf_keys)} unique build(s) for {len(cases)} case(s) "
        f"(workers={packobf_jobs}, threads/worker={threads_per_worker}, cache={'off' if args.no_cache else 'on'})...",
        flush=True,
    )

    obf_outcomes: dict[tuple[str, tuple[str, ...]], PackObfOutcome] = {}

    def _run_pack_group(
        group: list[tuple[tuple[str, tuple[str, ...]], PackInfo, list[str], Path]]
    ) -> list[tuple[tuple[str, tuple[str, ...]], PackObfOutcome]]:
        pack_id = group[0][1].artifact_id
        cache_file = None if args.no_cache else (cache_dir / f"{pack_id}.cache")
        group_results: list[tuple[tuple[str, tuple[str, ...]], PackObfOutcome]] = []

        for key, info, obf_args, out_zip in group:
            if stop_event.is_set():
                break
            in_size = info.size_bytes or info.path.stat().st_size
            # Give large multi-MB packs more internal threads so they don't become single-core stragglers
            worker_threads = max(threads_per_worker, cpu_count // 2) if in_size >= 512_000 else threads_per_worker
            outcome = PackObfOutcome(
                ok=False,
                output_zip=out_zip,
                input_bytes=in_size,
                obf_args=obf_args,
            )
            try:
                rc, clean_log, dt, errs, warns = run_packobf(
                    packobf_bin,
                    info.path,
                    out_zip,
                    obf_args,
                    cache_file=cache_file,
                    num_threads=worker_threads,
                    timeout=args.timeout,
                )
            except Exception as exc:
                outcome.reason = f"PackOBF execution error: {exc}"
                outcome.log_text = f"--- PACKOBF EXCEPTION ---\n{exc}\n"
                group_results.append((key, outcome))
                if args.stop_on_fail:
                    stop_event.set()
                continue

            outcome.elapsed_seconds = dt
            outcome.errors = errs
            outcome.warnings = warns
            outcome.log_text = f"--- PACKOBF ({' '.join(obf_args)}) ({dt:.2f}s, rc={rc}) ---\n{clean_log}\n"

            if rc != 0:
                outcome.reason = f"packobf_cli exited with code {rc}"
            elif not out_zip.is_file() or out_zip.stat().st_size == 0:
                outcome.reason = "packobf_cli produced no output ZIP"
            elif errs:
                outcome.reason = f"PackOBF logged {len(errs)} error(s): {errs[0]}"
            elif args.fail_on_packobf_warnings and warns:
                outcome.reason = f"PackOBF logged {len(warns)} warning(s): {warns[0]}"

            if outcome.reason:
                group_results.append((key, outcome))
                if args.stop_on_fail:
                    stop_event.set()
                continue

            outcome.output_bytes = out_zip.stat().st_size
            outcome.stage = "zip_check"
            zip_ok, zip_err, cd_count, canon_digest = verify_optimized_zip_structure(out_zip)
            outcome.cd_entries = cd_count
            outcome.log_text += f"\n--- ZIP CENTRAL DIRECTORY CHECK: ok={zip_ok}, entries={cd_count}, err={zip_err!r} ---\n"
            if not zip_ok:
                outcome.reason = f"ZIP check failed: {zip_err}"
                group_results.append((key, outcome))
                if args.stop_on_fail:
                    stop_event.set()
                continue

            outcome.output_sha256 = canon_digest
            outcome.stage = "done"
            outcome.ok = True
            group_results.append((key, outcome))

        return group_results

    pool = concurrent.futures.ThreadPoolExecutor(max_workers=packobf_jobs)
    try:
        futs = [pool.submit(_run_pack_group, grp) for grp in pack_groups]
        for fut in concurrent.futures.as_completed(futs):
            for key, outcome in fut.result():
                obf_outcomes[key] = outcome
    except BaseException:
        stop_event.set()
        terminate_all_processes()
        raise
    finally:
        pool.shutdown(wait=True, cancel_futures=True)

    obf_wall = time.monotonic() - obf_start
    obf_ok_count = sum(1 for o in obf_outcomes.values() if o.ok)
    print(
        f"[Stage 1] Completed {len(obf_outcomes)} unique PackOBF build(s) "
        f"({obf_ok_count} ok, {len(obf_outcomes) - obf_ok_count} failed) in {obf_wall:.2f}s.",
        flush=True,
    )

    # -----------------------------------------------------------------------
    # Stage 2: Deduplicated, parallel Minecraft verification
    # -----------------------------------------------------------------------
    mc_outcomes: dict[str, McOutcome] = {}
    orig_outcomes: dict[str, McOutcome] = {}
    case_mc_keys: dict[int, str] = {}
    case_orig_keys: dict[int, str] = {}
    dedup_seen_keys: set[str] = set()
    first_case_for_mc_key: dict[str, int] = {}

    if not args.skip_minecraft and not (args.stop_on_fail and stop_event.is_set()):
        # Collect unique (mc_version, sha256) Minecraft test jobs
        mc_jobs_by_ver: dict[str, list[tuple[str, Path, str, bool]]] = defaultdict(list)

        for idx, (info, mc_ver, profile, obf_args) in enumerate(cases):
            obf_key = (info.artifact_id, tuple(obf_args))
            obf_res = obf_outcomes.get(obf_key)
            if obf_res is None or not obf_res.ok:
                continue

            if args.also_test_original:
                orig_hash = sha256_file(info.path) if not args.no_dedup else f"orig_{idx}"
                okey = f"orig::{mc_ver}::{orig_hash}"
                case_orig_keys[idx] = okey
                if okey not in dedup_seen_keys:
                    dedup_seen_keys.add(okey)
                    mc_jobs_by_ver[mc_ver].append((okey, info.path, f"{info.name} (original)", True))

            mkey = f"obf::{mc_ver}::{obf_res.output_sha256}" if not args.no_dedup else f"obf::{mc_ver}::{idx}"
            case_mc_keys[idx] = mkey
            if mkey not in dedup_seen_keys:
                dedup_seen_keys.add(mkey)
                first_case_for_mc_key[mkey] = idx
                mc_jobs_by_ver[mc_ver].append((mkey, obf_res.output_zip, f"{info.name} [{profile}]", False))

        total_unique_mc = sum(len(v) for v in mc_jobs_by_ver.values())
        unique_versions = sorted(mc_jobs_by_ver.keys())
        dedup_saved = sum(1 for i in case_mc_keys if first_case_for_mc_key.get(case_mc_keys[i]) != i)

        mc_start = time.monotonic()
        print(
            f"\n[Stage 2] Testing {total_unique_mc} unique pack(s) across {len(unique_versions)} MC version(s) "
            f"(deduped {dedup_saved} identical output(s), workers={args.mc_jobs})...",
            flush=True,
        )

        if not is_default_tester:
            # Custom external --mc-tester script: run in parallel across mc_jobs
            flat_jobs = [
                (mc_ver, key, zpath, is_orig)
                for mc_ver, jobs in mc_jobs_by_ver.items()
                for key, zpath, _label, is_orig in jobs
            ]

            def run_custom_job(zpath: Path, mc_ver: str) -> McOutcome | None:
                # Check in the worker so queued jobs cannot launch after the first failure.
                if stop_event.is_set():
                    return None
                result = run_custom_mc_tester(
                    mc_tester, zpath, mc_ver,
                    timeout=args.timeout,
                    strict_warnings=args.strict_mc_warnings,
                    verbose=args.verbose,
                    stop_event=stop_event,
                )
                if args.stop_on_fail and not result.ok:
                    stop_event.set()
                return result

            pool = concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.mc_jobs))
            try:
                futs = {
                    pool.submit(run_custom_job, zpath, mc_ver): (key, is_orig)
                    for mc_ver, key, zpath, is_orig in flat_jobs
                }
                for fut in concurrent.futures.as_completed(futs):
                    key, is_orig = futs[fut]
                    res = fut.result()
                    if res is None:
                        continue
                    if is_orig:
                        orig_outcomes[key] = res
                    else:
                        mc_outcomes[key] = res
            except BaseException:
                stop_event.set()
                terminate_all_processes()
                raise
            finally:
                pool.shutdown(wait=True, cancel_futures=True)
        elif total_unique_mc > 0:
            # The launcher installs shared JDKs, libraries and assets into a single root.
            # Finish each installation before starting another. Client runs stay parallel.
            prep_start = time.monotonic()
            prepared = {
                ver: prepare_minecraft_version(
                    mc_tester, ver, verify_install=args.verify_install, compile_agent=not args.no_reuse_client
                )
                for ver in unique_versions
            }
            print(
                f"  Prepared {len(prepared)} MC version(s) in {time.monotonic() - prep_start:.2f}s.",
                flush=True,
            )

            # Allocate worker shards across versions proportional to job count
            mc_jobs = max(1, min(args.mc_jobs, total_unique_mc))
            shards: list[tuple[PreparedVersion, list[tuple[str, Path, str, bool]]]] = []
            # Give every version at least 1 shard; split heavy versions when extra worker slots exist
            extra_slots = max(0, mc_jobs - len(unique_versions))
            shards_per_ver = {ver: 1 for ver in unique_versions}
            while extra_slots > 0:
                # Pick version with largest jobs-per-shard that has at least 4 jobs per shard
                best_ver = max(
                    unique_versions,
                    key=lambda v: len(mc_jobs_by_ver[v]) / shards_per_ver[v]
                    if len(mc_jobs_by_ver[v]) >= (shards_per_ver[v] + 1) * 2
                    else 0.0,
                )
                if len(mc_jobs_by_ver[best_ver]) < (shards_per_ver[best_ver] + 1) * 2:
                    break
                shards_per_ver[best_ver] += 1
                extra_slots -= 1

            for ver in unique_versions:
                jobs = mc_jobs_by_ver[ver]
                n_shards = shards_per_ver[ver]
                for s_idx in range(n_shards):
                    slice_jobs = jobs[s_idx::n_shards]
                    if slice_jobs:
                        shards.append((prepared[ver], slice_jobs))

            workers_dir.mkdir(parents=True, exist_ok=True)
            mc_pool = concurrent.futures.ThreadPoolExecutor(max_workers=mc_jobs)
            try:
                futs = {
                    mc_pool.submit(
                        run_mc_shard,
                        shard_idx,
                        prep,
                        [(k, p, lbl) for k, p, lbl, _ in shard_jobs],
                        workers_dir,
                        reuse_client=not args.no_reuse_client,
                        timeout=args.timeout,
                        strict_warnings=args.strict_mc_warnings,
                        verbose=args.verbose,
                        stop_event=stop_event,
                        stop_on_fail=args.stop_on_fail,
                    ): shard_jobs
                    for shard_idx, (prep, shard_jobs) in enumerate(shards)
                }
                for fut in concurrent.futures.as_completed(futs):
                    shard_jobs = futs[fut]
                    is_orig_map = {k: is_orig for k, _p, _lbl, is_orig in shard_jobs}
                    shard_res = fut.result()
                    for key, outcome in shard_res.items():
                        if is_orig_map.get(key):
                            orig_outcomes[key] = outcome
                        else:
                            mc_outcomes[key] = outcome
            except BaseException:
                stop_event.set()
                terminate_all_processes()
                raise
            finally:
                mc_pool.shutdown(wait=True, cancel_futures=True)
                shutil.rmtree(workers_dir, ignore_errors=True)

        print(f"[Stage 2] Completed Minecraft verification in {time.monotonic() - mc_start:.2f}s.\n", flush=True)

    # -----------------------------------------------------------------------
    # Stage 3: Assemble per-case results, write logs, print summary & report
    # -----------------------------------------------------------------------
    results: list[CaseResult] = []
    seen_obf_logged: set[tuple[str, tuple[str, ...]]] = set()

    for idx, (info, mc_ver, profile, obf_args) in enumerate(cases):
        case_id = f"{info.artifact_id}__{profile}__mc{mc_ver.replace('.', '_')}"
        log_path = logs_dir / f"{case_id}.log"
        obf_key = (info.artifact_id, tuple(obf_args))
        obf_res = obf_outcomes.get(obf_key)

        deduped_obf = obf_key in seen_obf_logged
        seen_obf_logged.add(obf_key)

        res = CaseResult(
            pack_name=info.name,
            input_path=str(info.path),
            profile=profile,
            mc_version=mc_ver,
            stage="packobf",
            passed=False,
            input_bytes=info.size_bytes or info.path.stat().st_size,
            deduped_obf=deduped_obf,
            log_file=str(log_path),
        )
        log_parts = [f"=== {info.name} | profile={profile} | MC {mc_ver} ==="]

        if obf_res is None:
            res.reason = "Skipped (stopped early)"
            log_path.write_text("\n".join(log_parts) + "\nSkipped.\n", encoding="utf-8")
            results.append(res)
            continue

        res.packobf_seconds = 0.0 if deduped_obf else obf_res.elapsed_seconds
        res.packobf_errors = len(obf_res.errors)
        res.packobf_warnings = len(obf_res.warnings)
        res.output_bytes = obf_res.output_bytes
        log_parts.append(obf_res.log_text)

        if not obf_res.ok:
            res.stage = obf_res.stage
            res.reason = obf_res.reason
            log_path.write_text("\n".join(log_parts), encoding="utf-8")
            print(f"  FAIL  {info.name:38s} [{profile:11s} MC {mc_ver:7s}] ({res.stage}): {res.reason}")
            results.append(res)
            continue

        if not args.skip_minecraft:
            okey = case_orig_keys.get(idx)
            if okey and okey in orig_outcomes:
                orig_res = orig_outcomes[okey]
                log_parts.append(
                    f"\n--- ORIGINAL PACK MINECRAFT {mc_ver} ({orig_res.elapsed_seconds:.2f}s, mode={orig_res.mode}) ---\n"
                    f"{orig_res.log_text}"
                )
                if not orig_res.ok:
                    res.stage = "original_mc"
                    res.mc_seconds = orig_res.elapsed_seconds
                    res.mc_errors = orig_res.issues
                    res.reason = f"Original pack failed in MC {mc_ver}: {orig_res.issues[0]}"
                    log_path.write_text("\n".join(log_parts), encoding="utf-8")
                    print(f"  FAIL  {info.name:38s} [{profile:11s} MC {mc_ver:7s}] (original_mc): {res.reason}")
                    results.append(res)
                    continue

            mkey = case_mc_keys.get(idx)
            mc_res = mc_outcomes.get(mkey) if mkey else None
            if mc_res is None:
                res.stage = "minecraft"
                res.reason = "Skipped (stopped early)"
                log_path.write_text("\n".join(log_parts) + "\nMinecraft skipped.\n", encoding="utf-8")
                results.append(res)
                continue

            is_deduped_mc = mkey is not None and first_case_for_mc_key.get(mkey) != idx
            res.deduped_mc = is_deduped_mc
            res.mc_seconds = 0.0 if is_deduped_mc else mc_res.elapsed_seconds
            res.mc_errors = mc_res.issues
            log_parts.append(
                f"\n--- MINECRAFT {mc_ver} ({mc_res.elapsed_seconds:.2f}s, mode={mc_res.mode}, dedup={is_deduped_mc}) ---\n"
                f"{mc_res.log_text}"
            )
            if not mc_res.ok:
                res.stage = "minecraft"
                res.reason = mc_res.issues[0]
                log_path.write_text("\n".join(log_parts), encoding="utf-8")
                print(f"  FAIL  {info.name:38s} [{profile:11s} MC {mc_ver:7s}] (minecraft): {res.reason}")
                results.append(res)
                continue

        res.stage = "done"
        res.passed = True
        log_path.write_text("\n".join(log_parts), encoding="utf-8")

        delta_pct = ((res.output_bytes - res.input_bytes) / max(1, res.input_bytes)) * 100.0
        obf_tag = "cached" if deduped_obf else f"{res.packobf_seconds:.2f}s"
        if args.skip_minecraft:
            mc_tag = "MC skipped"
        elif res.deduped_mc:
            mc_tag = "MC deduped"
        else:
            mc_tag = f"MC {res.mc_seconds:.2f}s"
        warn_tag = f" | {res.packobf_warnings}w" if res.packobf_warnings else ""
        print(
            f"  PASS  {info.name:38s} [{profile:11s} MC {mc_ver:7s}] "
            f"{human_size(res.input_bytes):>8s} -> {human_size(res.output_bytes):>8s} ({delta_pct:+5.1f}%) "
            f"| obf {obf_tag:>6s} | {mc_tag}{warn_tag}"
        )
        results.append(res)

    if not args.keep_outputs:
        for outcome in obf_outcomes.values():
            outcome.output_zip.unlink(missing_ok=True)

    total_wall = time.monotonic() - total_start
    passed = sum(1 for r in results if r.passed)
    failed = len(results) - passed

    report = {
        "timestamp": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "packobf_bin": str(packobf_bin),
        "skip_minecraft": args.skip_minecraft,
        "reuse_client": not args.no_reuse_client,
        "profiles": profiles,
        "wall_seconds": round(total_wall, 3),
        "total": len(results),
        "passed": passed,
        "failed": failed,
        "results": [asdict(r) for r in results],
    }
    report_path = work_dir / "report.json"
    report_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    print("\n" + "=" * 86)
    print(f"Summary: {passed}/{len(results)} passed, {failed} failed in {total_wall:.2f}s")
    print(f"Report:  {report_path}")
    if failed > 0:
        print("\nFailures:")
        for r in results:
            if not r.passed:
                print(f"  - {r.pack_name} [{r.profile}, MC {r.mc_version}] ({r.stage}): {r.reason}")
                print(f"    Log: {r.log_file}")
    print("=" * 86)
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
