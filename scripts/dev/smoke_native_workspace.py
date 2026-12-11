#!/usr/bin/env python3
"""Exercise Codex, OpenCode, SFTP and Git over OpenSSH with an isolated home."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
from contextlib import asynccontextmanager, nullcontext

import asyncssh  # Only needed on the fixture host.
from native_responses import model


ROOT = Path(__file__).resolve().parents[2]


async def run(home, real_codex, api, calls, approval):
    project = home / "Boat's checkout"
    project.mkdir()
    remote_only = home / "Remote only"
    remote_only.mkdir()
    binary = home / ".local/bin"
    binary.mkdir(parents=True)
    remote = {"HOME": str(home), "PATH": f"{binary}:/usr/bin:/bin", "LANG": "C",
              "XDG_DATA_HOME": str(home / "data"), "XDG_CONFIG_HOME": str(home / "config"),
              "XDG_CACHE_HOME": str(home / "cache"), "XDG_STATE_HOME": str(home / "state")}
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        remote["CAELUM_CODEX_PORT"] = str(sock.getsockname()[1])
    for name in ("caelum", "opencode"):
        assert shutil.which(name, path=remote["PATH"]) is None, f"{name} is available on the fixture VM"
    if real_codex:
        (binary / "codex").symlink_to(Path(real_codex).resolve())
        config = home / ".codex"
        config.mkdir()
        (config / "config.toml").write_text(f'''model_provider = "fixture"
model = "gpt-5"
cli_auth_credentials_store = "file"
[model_providers.fixture]
name = "SSH fixture"
base_url = "{api}"
wire_api = "responses"
env_key = "CAELUM_TEST_KEY"
''')
        remote.update(CODEX_HOME=str(config), CAELUM_TEST_KEY="test-key")
        subprocess.run([binary / "codex", "login", "--with-api-key"], env=remote, input=b"test-key\n", check=True)
    else:
        fake_server = ROOT / "scripts/dev/fixtures/fake_native_codex.py"
        (binary / "codex").write_text(
            "#!/bin/sh\n"
            'if [ "$1 $2" = "login status" ]; then exit 0; fi\n'
            f"python3 '{fake_server}'\n"
        )
        (binary / "codex").chmod(0o700)
        remote["CAELUM_CODEX_FIXTURE_LOG"] = str(home / "codex-events.log")

    def git(*args, cwd=project):
        subprocess.run(["git", *args], cwd=cwd, env=remote, check=True, stdout=subprocess.DEVNULL)

    git("init", "-b", "feat/native")
    git("remote", "add", "origin", "https://github.com/example/project.git")
    (project / "note.txt").write_text("base\n")
    git("add", "note.txt")
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.org", "commit", "-m", "fixture")
    (project / "note.txt").write_text("VM edit\n")

    # A personal checkout needs no origin, GitHub slug or published ref.
    git("init", "-b", "main", cwd=remote_only)
    (remote_only / "note.txt").write_text("remote only\n")
    git("add", "note.txt", cwd=remote_only)
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.org",
        "commit", "-m", "remote only", cwd=remote_only)
    (project / "outside").symlink_to(home)
    commands = project / ".caelum/commands"
    commands.mkdir(parents=True)
    (commands / "vm-note.md").write_text("From the VM: $1")
    (commands / "outside-note.md").symlink_to(home / "endpoint.json")
    (binary / "gh").write_text('#!/bin/sh\n[ "$1 $2" = "pr list" ] && test -f ssh-smoke || exit 1\nprintf "[]" \n')
    (binary / "gh").chmod(0o700)
    (project / "ssh-smoke").touch()

    login = asyncssh.generate_private_key("ssh-ed25519")
    login.write_private_key(home / "client")
    (home / "client").chmod(0o600)
    login.write_public_key(home / "client.pub")
    host = asyncssh.generate_private_key("ssh-ed25519")
    phases = (
        ["native_new_session_over_openssh", "native_resume_after_vm_stop"]
        if real_codex
        else [
            "native_workspace_over_openssh",
            "native_terminal_over_openssh",
            "native_fake_codex_over_openssh",
        ]
    )
    if approval:
        phases = ["native_pending_approval_over_openssh"]
    phases.append("native_ssh_")
    phases.append("native_personal_opencode_over_openssh")
    if not real_codex:
        phases.append("native_personal_provider_turn")
    service = start_opencode(home, remote)
    try:
        for phase in phases:
            await exercise(home, project, remote_only, remote, host, phase)
            if real_codex:
                assert calls == ["turn"], f"expected one explicit turn and no replay, got {calls}"
            if approval:
                assert not (project / "approval-fixture").exists()
    finally:
        service.terminate()
        try:
            service.wait(timeout=5)
        except subprocess.TimeoutExpired:
            service.kill()
            service.wait()


def test_environment(home, project, remote_only):
    endpoint = json.loads((home / "endpoint.json").read_text())["sshEndpoint"]
    env = {
        **os.environ,
        "HOME": str(home),
        "CAELUM_NATIVE_SSH_FIXTURE": str(home),
        "CAELUM_NATIVE_SSH_ROOT": str(project),
        "CAELUM_NATIVE_SSH_REMOTE_ROOT": str(remote_only),
        "CAELUM_NATIVE_SSH_PORT": endpoint.rsplit(":", 1)[1],
        "CAELUM_NATIVE_SSH_CONFIG": str(home / ".ssh/config"),
        "CAELUM_NATIVE_SSH_MASTER_PID_FILE": str(home / "ssh-master.pid"),
    }
    inherited = os.environ.get("HOME")
    for name, default in (("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")):
        if name not in env and inherited:
            env[name] = str(Path(inherited) / default)
    env.pop("SSH_AUTH_SOCK", None)
    env.pop("XDG_STATE_HOME", None)
    return env


def start_opencode(home, remote):
    fixture = ROOT / "scripts/dev/fixtures/fake_native_opencode.py"
    sentinel = home / "local-credential-read"
    service = subprocess.Popen(
        [sys.executable, str(fixture)],
        env={**remote, "CAELUM_OPENCODE_SENTINEL": str(sentinel)},
        stdout=subprocess.PIPE,
        text=True,
    )
    url = service.stdout.readline().strip()
    if not url.startswith("http://127.0.0.1:"):
        service.kill()
        raise RuntimeError(f"OpenCode fixture did not start: {url!r}")
    local = home / ".local/state/opencode"
    local.mkdir(parents=True, mode=0o700)
    registration = local / "service.json"
    registration.write_text(json.dumps({
        "url": url,
        "password": "fixture-secret",
    }))
    os.chmod(registration, 0o600)
    return service


async def exercise(home, project, remote_only, remote, host, phase):
    async with ssh_endpoint(home, remote, host):
        args = ["cargo", "test", "--locked", "-p", "caelum-core", phase, "--", "--ignored"]
        if phase == "native_terminal_over_openssh":
            args.append("--nocapture")
        test = await asyncio.create_subprocess_exec(
            *args,
            cwd=ROOT,
            env=test_environment(home, project, remote_only),
        )
        if await test.wait():
            raise RuntimeError("native workspace smoke failed")


def configure_personal(home, port, host):
    """Give the test process an isolated OpenSSH config and known_hosts."""
    directory = home / ".ssh"
    directory.mkdir(mode=0o700, exist_ok=True)
    os.chmod(directory, 0o700)
    fingerprint = host.export_public_key().decode().strip()
    trusted = directory / "known_hosts"
    trusted.write_text(f"[127.0.0.1]:{port} {fingerprint}\n")
    os.chmod(trusted, 0o600)
    untrusted = directory / "untrusted_known_hosts"
    untrusted.write_text("")
    os.chmod(untrusted, 0o600)
    other = asyncssh.generate_private_key("ssh-ed25519")
    changed = directory / "changed_known_hosts"
    changed.write_text(
        f"[127.0.0.1]:{port} {other.export_public_key().decode().strip()}\n")
    os.chmod(changed, 0o600)
    settings = f'''  IdentityFile "{home}/client"
  IdentitiesOnly yes
  GlobalKnownHostsFile /dev/null
  StrictHostKeyChecking yes
'''
    config = directory / "config"
    config.write_text(
        f'''Host caelum-fixture
  HostName 127.0.0.1
  Port {port}
  User user
  UserKnownHostsFile "{trusted}"
{settings}
Host 127.0.0.1
  User user
  UserKnownHostsFile "{trusted}"
{settings}
Host caelum-untrusted
  HostName 127.0.0.1
  Port {port}
  User user
  UserKnownHostsFile "{untrusted}"
{settings}
Host caelum-changed
  HostName 127.0.0.1
  Port {port}
  User user
  UserKnownHostsFile "{changed}"
{settings}''')
    os.chmod(config, 0o600)


@asynccontextmanager
async def ssh_endpoint(home, remote, host):
    groups = set()
    async def attach(channel):
        child = await asyncio.create_subprocess_exec(
            "/bin/sh", "-c", channel.command, cwd=home, env=remote,
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE, start_new_session=True,
        )
        if "nohup " in channel.command:
            groups.add(child.pid)
        async def input_stream():
            try:
                while data := await channel.stdin.read(65536):
                    child.stdin.write(data)
                    await child.stdin.drain()
            finally:
                child.stdin.close()

        incoming = asyncio.create_task(input_stream())
        try:
            while data := await child.stdout.read(65536):
                channel.stdout.write(data)
                await channel.stdout.drain()
            channel.exit(await child.wait())
        finally:
            incoming.cancel()
            await asyncio.gather(incoming, return_exceptions=True)
            if child.returncode is None:
                child.kill()
                await child.wait()

    class VM(asyncssh.SSHServer):
        def connection_requested(self, dest_host, dest_port, orig_host, orig_port):
            return dest_host in ("127.0.0.1", "::1")

    server = await asyncssh.create_server(
        VM, "127.0.0.1", 0, server_host_keys=[host],
        authorized_client_keys=str(home / "client.pub"), process_factory=attach, encoding=None,
        sftp_factory=asyncssh.SFTPServer,
    )
    port = server.sockets[0].getsockname()[1]
    (home / "endpoint.json").write_text(json.dumps({
        "ok": True, "type": "sshkey", "sshEndpoint": f"127.0.0.1:{port}",
        "sshUser": "user", "hostKey": host.export_public_key().decode().strip(),
    }))
    configure_personal(home, port, host)
    try:
        yield
    finally:
        server.close()
        await server.wait_closed()
        # Simulate a stopped VM: keep the disk, terminate only fixture processes.
        for pgid in groups:
            try:
                os.killpg(pgid, signal.SIGTERM)
            except ProcessLookupError:
                pass


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--approval", action="store_true", help="interrupt SSH while Codex awaits permission")
    parser.add_argument("--real-codex", metavar="BINARY", help="stream and cold-resume a real Codex thread using a loopback Responses fixture")
    args = parser.parse_args()
    if args.approval and not args.real_codex:
        parser.error("--approval requires --real-codex BINARY")
    parent = Path(tempfile.gettempdir()).resolve()
    with tempfile.TemporaryDirectory(prefix="cw-", dir=parent) as temp:
        with model(args.approval, Path(temp) / "Boat's checkout") if args.real_codex else nullcontext((None, [])) as (api, calls):
            asyncio.run(run(Path(temp).resolve(), args.real_codex, api, calls, args.approval))
