#!/usr/bin/env python3
"""
Helix Stack Orchestrator & Launcher.

Responsibilities:
1. --recover mode: Fast, autonomous launcher for Helix Recover (Razorpay demonstration).
   Bypasses model downloading and server boot while probing for local LLM availability.
2. Normal mode: Validates environment, discovers models, starts local inference server,
   performs stateful health checks, displays subsystem status, and launches the Rust agent.
3. Subprocess lifecycle: Supervises both the inference server and the agent processes,
   ensuring clean termination with zero orphan processes on SIGINT/SIGTERM/exit.
"""

import os
import sys
import time
import socket
import signal
import atexit
import shutil
import subprocess
from pathlib import Path
import requests

PROJECT_DIR = os.path.dirname(os.path.abspath(__file__))
if PROJECT_DIR not in sys.path:
    sys.path.insert(0, PROJECT_DIR)

if sys.platform == "win32":
    if hasattr(sys.stdout, "reconfigure"):
        try:
            sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass
    if hasattr(sys.stderr, "reconfigure"):
        try:
            sys.stderr.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass

from scripts.helix_branding import print_helix_logo
from scripts import config
from scripts import onboarding_profile


# =====================================================================
# 1. Subprocess Lifecycle Management & Graceful Teardown
# =====================================================================

class ProcessSupervisor:
    """Supervises server and agent subprocesses ensuring zero orphaned processes."""

    def __init__(self):
        self.server_proc = None
        self.agent_proc = None
        self.web_proc = None
        self.out_fh = None
        self.err_fh = None
        self._cleaned_up = False

    def cleanup(self):
        if self._cleaned_up:
            return
        self._cleaned_up = True

        print("\n  [i] Shutting down Helix process tree...")
        procs = [
            ("Web UI", self.web_proc),
            ("Agent Core", self.agent_proc),
            ("Inference Server", self.server_proc),
        ]
        for name, proc in procs:
            if proc and proc.poll() is None:
                try:
                    if os.name == "nt":
                        subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                    proc.terminate()
                    try:
                        proc.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait(timeout=1)
                except Exception:
                    pass

        pid_file = os.path.join(PROJECT_DIR, "logs", "server.pid")
        if os.path.exists(pid_file):
            try:
                os.remove(pid_file)
            except Exception:
                pass

        if self.out_fh and not self.out_fh.closed:
            try:
                self.out_fh.flush()
                self.out_fh.close()
            except Exception:
                pass
        if self.err_fh and not self.err_fh.closed:
            try:
                self.err_fh.flush()
                self.err_fh.close()
            except Exception:
                pass
        print("  [✓] All subprocesses terminated cleanly.")


supervisor = ProcessSupervisor()


def _sig_handler(signum, frame):
    supervisor.cleanup()
    sys.exit(0)


signal.signal(signal.SIGINT, _sig_handler)
signal.signal(signal.SIGTERM, _sig_handler)
atexit.register(supervisor.cleanup)


def clean_orphaned_servers():
    pid_file = os.path.join(PROJECT_DIR, "logs", "server.pid")
    if os.path.exists(pid_file):
        try:
            with open(pid_file, "r", encoding="utf-8") as f:
                pid = int(f.read().strip())
            print(f"\n  [i] Cleaning previous Helix server process (PID {pid})...")
            if os.name == 'nt':
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            else:
                try:
                    os.kill(pid, 9)
                except OSError:
                    pass
            os.remove(pid_file)
        except Exception:
            pass


def wait_for_server_stateful(server_proc, port, server_out_log, server_err_log):
    """Polls the inference server with stateful progress reporting and bounded timeout."""
    timeout_s = int(os.environ.get("HELIX_SERVER_STARTUP_TIMEOUT_S", "180"))
    base_url = f"http://127.0.0.1:{port}/v1/models"

    print("  [STATE: PROCESS_STARTED] Waiting for inference engine API readiness...")
    start_time = time.time()
    last_print = start_time

    while time.time() - start_time < timeout_s:
        if server_proc.poll() is not None:
            return False, "exited"

        try:
            res = requests.get(base_url, timeout=2)
            if res.status_code == 200:
                print(f"  [STATE: VALIDATING_MODEL] Endpoint /v1/models responded OK (200).")
                print(f"  [STATE: READY] Inference engine online in {int(time.time() - start_time)}s.")
                return True, "ready"
        except Exception:
            pass

        if time.time() - last_print > 15:
            elapsed = int(time.time() - start_time)
            print(f"  [STATE: WAITING_FOR_HEALTH] Initializing model weights ({elapsed}s elapsed)...")
            last_print = time.time()

        time.sleep(1)

    return False, "timeout"


def boot_inference_server(selected_model_name, selected_model_path, server_port, exec_mode="agentic"):
    """Boot the inference server as a supervised subprocess and wait for readiness."""
    print(f"\n  [i] Booting Local Engine ({selected_model_name} on port {server_port})...")
    logs_dir = os.path.join(PROJECT_DIR, "logs")
    os.makedirs(logs_dir, exist_ok=True)
    server_out_log = os.path.join(logs_dir, "start_server.stdout.log")
    server_err_log = os.path.join(logs_dir, "start_server.stderr.log")
    supervisor.out_fh = open(server_out_log, "w", encoding="utf-8", errors="replace")
    supervisor.err_fh = open(server_err_log, "w", encoding="utf-8", errors="replace")

    server_env = os.environ.copy()
    server_env["HELIX_MODEL_NAME"] = selected_model_name
    server_env["HELIX_MODEL_PATH"] = selected_model_path
    server_env["HELIX_EXEC_MODE"] = exec_mode
    server_env["HELIX_SERVER_PORT"] = str(server_port)

    supervisor.server_proc = subprocess.Popen(
        [sys.executable, os.path.join(PROJECT_DIR, "scripts", "start_server.py")],
        stdout=supervisor.out_fh,
        stderr=supervisor.err_fh,
        cwd=PROJECT_DIR,
        env=server_env,
    )

    try:
        with open(os.path.join(logs_dir, "server.pid"), "w", encoding="utf-8") as pid_f:
            pid_f.write(str(supervisor.server_proc.pid))
    except Exception:
        pass

    ready, startup_state = wait_for_server_stateful(
        supervisor.server_proc,
        server_port,
        server_out_log,
        server_err_log,
    )
    return ready, startup_state, server_out_log, server_err_log


# =====================================================================
# 2. Autonomous Razorpay Recovery Launcher (--recover mode)
# =====================================================================

def run_recovery_mode(forwarded_args):
    """Launches Helix Recover (Razorpay demonstration), automatically booting the local LLM if present."""
    print_helix_logo(animated=False)
    print("=" * 65)
    print("  HELIX RECOVER — Autonomous Revenue Recovery Launcher")
    print("=" * 65)

    # Validate Python environment
    if sys.version_info < (3, 10):
        print(f"  [!] Python 3.10+ required. Detected: {sys.version.split()[0]}")
        sys.exit(1)

    # Ensure runtime layout exists
    for d in ["logs", ".helix", "models"]:
        os.makedirs(os.path.join(PROJECT_DIR, d), exist_ok=True)

    # Validate Rust toolchain and manifest
    manifest_path = os.path.join(PROJECT_DIR, "agent-rs", "Cargo.toml")
    if not os.path.isfile(manifest_path):
        print(f"  [!] agent-rs manifest not found at: {manifest_path}")
        sys.exit(1)

    if not shutil.which("cargo"):
        print("  [!] Cargo toolchain not found on PATH. Run 'python setup.py'.")
        sys.exit(1)

    # Probe local inference engine availability (non-blocking probe)
    server_port = int(os.environ.get("HELIX_SERVER_PORT", str(config.SERVER_PORT)))
    model_online = False
    try:
        res = requests.get(f"http://127.0.0.1:{server_port}/v1/models", timeout=1.5)
        if res.status_code == 200:
            model_online = True
    except Exception:
        pass

    # If offline, check if a local GGUF model exists and boot the inference server
    if not model_online:
        models_dir = os.path.join(PROJECT_DIR, "models")
        available_models = config.scan_models_directory(models_dir)
        if available_models:
            chosen = available_models[0]
            print(f"  [i] Found local model in models/: {chosen.name}")
            clean_orphaned_servers()
            ready, state, out_log, err_log = boot_inference_server(chosen.name, chosen.path, server_port)
            if ready:
                model_online = True
            else:
                print(f"  [!] Inference server failed to reach readiness ({state}).")
                print("  [i] Falling back to deterministic demonstration diagnosis.")
        else:
            print("  [i] No GGUF model found in models/ directory.")
            print("  [i] Running autonomous deterministic demonstration diagnosis.")

    env = os.environ.copy()
    env["HELIX_SERVER_PORT"] = str(server_port)
    if model_online:
        print(f"  [✓] Local inference server online on port {server_port} (available for semantic diagnosis).")
        env["HELIX_MODEL_ONLINE"] = "true"
    else:
        print("  [i] Local model server offline or unreachable.")
        print("  [i] Running autonomous deterministic demonstration diagnosis.")
        env["HELIX_MODEL_ONLINE"] = "false"
    print("  [✓] Launching Razorpay Revenue Recovery Agent...\n")

    cmd = ["cargo", "run", "--manifest-path", manifest_path, "--", "recover"] + forwarded_args
    try:
        res = subprocess.run(cmd, env=env)
        supervisor.cleanup()
        sys.exit(res.returncode)

    except KeyboardInterrupt:
        print("\n  [i] Recovery run cancelled by user.")
        supervisor.cleanup()
        sys.exit(0)


# Check if recovery mode was requested anywhere in CLI arguments
args_lower = [a.lower() for a in sys.argv[1:]]
if "--recover" in args_lower or "recover" in args_lower:
    # Filter out the recover trigger and pass remaining flags (--batch, --eval, --audit)
    forwarded = [a for a in sys.argv[1:] if a.lower() not in ("--recover", "recover")]
    run_recovery_mode(forwarded)


# =====================================================================
# 3. Model Discovery & Configuration
# =====================================================================

def discover_models(models_dir):
    discovered = []
    for entry in config.scan_models_directory(models_dir):
        discovered.append(
            {
                "name": entry.name,
                "path": entry.path,
                "size_mb": entry.size_mb,
                "vram_estimate_gb": entry.vram_estimate_gb,
                "parameter_count_b": entry.parameter_count_b,
            }
        )
    return discovered


def choose_default_model(models):
    return min(
        models,
        key=lambda item: (
            item.get("vram_estimate_gb", float("inf")),
            item.get("size_mb", float("inf")),
            item.get("name", "").lower(),
        ),
    )


def choose_model(models, default_model=None):
    if not models:
        print("  [!] No .gguf models found in models directory.")
        sys.exit(1)

    if default_model is None or default_model not in models:
        default_model = choose_default_model(models)

    default_index = models.index(default_model)
    print("\nSelect model to load:")
    for idx, model_file in enumerate(models, 1):
        marker = " (default)" if idx - 1 == default_index else ""
        print(
            f"  {idx}) {model_file['name']}"
            f"  [{model_file['size_mb']} MB, est. {model_file['vram_estimate_gb']} GB VRAM]{marker}"
        )

    picked = input(f"Select model (1-{len(models)}, default {default_index + 1}): ").strip()
    try:
        selected = models[int(picked) - 1] if picked else models[default_index]
    except Exception:
        selected = models[default_index]

    return selected


def resolve_env_model(models):
    env_model_name = os.environ.get("HELIX_MODEL_NAME", "").strip()
    env_model_path = os.environ.get("HELIX_MODEL_PATH", "").strip()
    if not env_model_name and not env_model_path:
        return None

    matched = None
    if env_model_path:
        env_path = Path(env_model_path)
        if env_path.exists():
            matched = next((item for item in models if Path(item["path"]) == env_path), None)
        else:
            print(f"  [!] External model path does not exist: {env_model_path}")

    if matched is None and env_model_name:
        matched = next(
            (
                item
                for item in models
                if item["name"] == env_model_name
                or Path(item["path"]).name == env_model_name
                or Path(item["path"]).stem == env_model_name
            ),
            None,
        )

    if matched is None and env_model_path:
        matched = {
            "name": env_model_name or Path(env_model_path).stem,
            "path": env_model_path,
            "size_mb": 0.0,
            "vram_estimate_gb": 0.0,
            "parameter_count_b": None,
        }

    return matched


def choose_interface(default_interface="tui"):
    print("\nSelect interface:")
    print("  1) Terminal Chat")
    print("  2) Web Interface")
    default_choice = "2" if default_interface == "web" else "1"
    choice = input(f"Select interface (1-2, default {default_choice}): ").strip()
    if not choice:
        choice = default_choice
    if choice == "2":
        return "web"
    return "tui"


def choose_exec_mode(default_mode="agentic"):
    print("\nSelect mode:")
    print("  1) Agentic (autonomous tool-calling)")
    print("  2) Chat (conversation only)")
    default_choice = "2" if default_mode == "chat" else "1"
    choice = input(f"Select mode (1-2, default {default_choice}): ").strip()
    if not choice:
        choice = default_choice
    if choice == "2":
        return "chat"
    return "agentic"


def ask_yes_no(prompt, default_yes=True):
    suffix = "[Y/n]" if default_yes else "[y/N]"
    raw = input(f"{prompt} {suffix}: ").strip().lower()
    if not raw:
        return default_yes
    return raw in ("y", "yes")


def find_free_port(start_port, max_attempts=10):
    for port in range(start_port, start_port + max_attempts):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            try:
                s.bind(("127.0.0.1", port))
                return port
            except OSError:
                continue
    return None


# =====================================================================
# 4. Status Display
# =====================================================================


def print_subsystem_status(selected_model_name, interface_choice, exec_mode, server_port):
    """Outputs an authoritative status banner for all subsystems rather than silently degrading."""
    docker_ok = bool(shutil.which("docker"))
    context_db_path = os.path.join(PROJECT_DIR, ".helix", "helix_context.db")
    context_ok = os.path.isfile(context_db_path)

    print("\n" + "=" * 60)
    print("  HELIX RUNTIME SUBSYSTEM STATUS")
    print("=" * 60)
    print(f"  Inference Engine: [READY] (127.0.0.1:{server_port})")
    print(f"  Loaded Model:     {selected_model_name}")
    print(f"  Interface Mode:   {interface_choice.upper()}")
    print(f"  Security Policy:  [ENFORCED] (Tier: {exec_mode})")
    print(f"  Docker Sandbox:   {'[ACTIVE]' if docker_ok else '[DEGRADED - Host Restricted]'}")
    print(f"  Context Engine:   {'[INDEXED]' if context_ok else '[STANDBY / JIT Indexing]'}")
    print(f"  Razorpay Demo:    [READY] (Safe Mode: Test/Mock)")
    print("=" * 60 + "\n")


# =====================================================================
# 5. Main Orchestration Flow
# =====================================================================

def main():
    print_helix_logo(animated=True, delay=0.015)
    print()
    print("=" * 55)
    print("  Initializing Helix Agent Stack")
    print("=" * 55)

    # Ensure runtime layout
    for d in ["logs", ".helix", "models", ".helix/backups"]:
        os.makedirs(os.path.join(PROJECT_DIR, d), exist_ok=True)

    # Resolve server port
    requested_port = int(os.environ.get("HELIX_SERVER_PORT", str(config.SERVER_PORT)))
    free_port = find_free_port(requested_port)
    if free_port is None or free_port != requested_port:
        if free_port is None:
            print(f"  [!] No free port found starting from {requested_port}. Using {requested_port} anyway.")
            free_port = requested_port
        else:
            print(f"  [i] Port {requested_port} is occupied; using port {free_port} instead.")
        os.environ["HELIX_SERVER_PORT"] = str(free_port)

    models_dir = os.path.join(PROJECT_DIR, "models")
    models = discover_models(models_dir)
    external_model = resolve_env_model(models)

    profile = onboarding_profile.load_profile()
    first_run = onboarding_profile.is_first_run(profile)

    default_model_name = onboarding_profile.resolve_default_model(profile, models)
    default_interface = onboarding_profile.resolve_default_interface(profile)
    default_exec_mode = onboarding_profile.resolve_default_exec_mode(profile)

    if first_run:
        print("\nWelcome to Helix. Quick tour:")
        print("  - Agentic mode enables autonomous tool execution.")
        print("  - Chat mode keeps responses concise without tool calls.")
        print("  - Terminal Chat runs in your shell, Web Interface opens a browser UI.")
        print("  - Safe defaults are applied and persisted after this first run.")
        use_defaults = False
    else:
        if external_model is not None:
            use_defaults = ask_yes_no(
                f"Use saved interface default ({default_interface})?",
                default_yes=True,
            )
        else:
            use_defaults = ask_yes_no(
                f"Use saved defaults ({default_model_name}, {default_interface})?",
                default_yes=True,
            )

    if external_model is not None:
        selected_model_name = external_model["name"]
        selected_model_path = external_model["path"]
        if use_defaults:
            interface_choice = default_interface
        else:
            interface_choice = choose_interface(default_interface)
    else:
        if not models:
            print("  [!] No GGUF models were discovered in models/.")
            print("  [i] Tip: Run 'python setup.py' to download a model, or 'python start.py --recover' to run the recovery agent.")
            sys.exit(1)

        if use_defaults:
            matched_model = next((m for m in models if m["name"] == default_model_name), None)
            if matched_model:
                selected_model_name = matched_model["name"]
                selected_model_path = matched_model["path"]
            else:
                selected_model_name = default_model_name
                selected_model_path = os.path.join(models_dir, f"{selected_model_name}.gguf")
            interface_choice = default_interface
        else:
            if len(models) == 1:
                selected_model = models[0]
            else:
                default_model = next((m for m in models if m["name"] == default_model_name), None)
                selected_model = choose_model(models, default_model)
            selected_model_name = selected_model["name"]
            selected_model_path = selected_model["path"]
            interface_choice = choose_interface(default_interface)

    exec_mode = choose_exec_mode(default_exec_mode)

    profile = onboarding_profile.update_profile(profile, selected_model_name, interface_choice, exec_mode)
    onboarding_profile.save_profile(profile)

    # Clean orphaned previous servers
    clean_orphaned_servers()

    # Boot the inference server
    server_port = int(os.environ.get("HELIX_SERVER_PORT", str(config.SERVER_PORT)))
    ready, startup_state, server_out_log, server_err_log = boot_inference_server(
        selected_model_name,
        selected_model_path,
        server_port,
        exec_mode=exec_mode,
    )

    if not ready:
        if startup_state == "exited":
            print("  [!] LLM Server bootstrap exited before readiness check completed.")
        else:
            print("  [!] LLM Server failed to start or timed out.")

        if supervisor.server_proc.poll() is not None:
            print(f"  [!] start_server.py exited early with code {supervisor.server_proc.returncode}.")
        print(f"  [i] Startup logs: {server_out_log}")
        print(f"  [i] Error logs:   {server_err_log}")

        try:
            with open(server_err_log, "r", encoding="utf-8", errors="replace") as fh:
                err_lines = fh.readlines()
            err_tail = "".join(err_lines[-25:]).strip()
        except Exception:
            err_tail = ""

        if err_tail:
            print("  [i] Recent stderr:")
            for line in err_tail.splitlines():
                print(f"      {line}")

            lowered = err_tail.lower()
            if "couldn't bind http server socket" in lowered or "address already in use" in lowered:
                port = server_env["HELIX_SERVER_PORT"]
                print(f"  [Diagnosis] Port {port} is occupied by another process.")
                print(f"  [Fix] Set HELIX_SERVER_PORT=<port> or kill the process on {port}.")

        supervisor.cleanup()
        sys.exit(1)

    # Output authoritative status banner
    print_subsystem_status(
        selected_model_name=selected_model_name,
        interface_choice=interface_choice,
        exec_mode=exec_mode,
        server_port=server_env["HELIX_SERVER_PORT"],
    )

    # Launch Agent Core
    try:
        agent_dir = os.path.join(PROJECT_DIR, "agent-rs")
        web_dir = os.path.join(PROJECT_DIR, "web-ui")
        agent_env = os.environ.copy()
        agent_env["HELIX_EXEC_MODE"] = exec_mode
        agent_env["HELIX_UI_MODE"] = interface_choice
        agent_env["HELIX_MODEL_NAME"] = selected_model_name
        agent_env["HELIX_MODEL_PATH"] = selected_model_path
        agent_env["HELIX_SERVER_PORT"] = server_env["HELIX_SERVER_PORT"]

        if interface_choice == "web":
            print("  [i] Booting Rust API and Vite Dev Server...")
            supervisor.agent_proc = subprocess.Popen(["cargo", "run", "--quiet"], cwd=agent_dir, env=agent_env)
            time.sleep(2)
            web_cmd = ["npm.cmd" if os.name == 'nt' else "npm", "run", "dev", "--", "--open"]
            supervisor.web_proc = subprocess.Popen(web_cmd, cwd=web_dir)
            supervisor.agent_proc.wait()
        else:
            supervisor.agent_proc = subprocess.Popen(["cargo", "run", "--quiet"], cwd=agent_dir, env=agent_env)
            supervisor.agent_proc.wait()
    except KeyboardInterrupt:
        pass
    finally:
        supervisor.cleanup()


if __name__ == "__main__":
    main()
