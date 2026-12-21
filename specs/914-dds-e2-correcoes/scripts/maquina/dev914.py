#!/usr/bin/env python3
"""Ajudante de desenvolvimento da campanha 914 (maquina do autor).

Edicao e git no Windows; fmt, clippy, testes e benchmarks so nas VMs (regra do
autor). Credenciais por VM_USER/VM_PW (transientes; nunca gravadas).

  dev914.py scripts                     envia vm914/*.sh para as VMs (scripts/)
  dev914.py push                        git diff HEAD do workspace -> scripts/wip.patch nas VMs
  dev914.py bundle [base]              bundle <base|origin/branch>..HEAD -> VMs; ws-dev no novo commit
                                       (base = commit em que as VMs estão, se houve push direto)
  dev914.py unwip                       remove scripts/wip.patch das VMs (conferir o commit limpo)
  dev914.py fmt-pull --vm 62 --label X  traz runs/X/fmt/* (arquivos ja formatados na VM) para o workspace
  dev914.py fetch <vm> <dir local> <remoto>...   vm_fetch.py (le da VM; caminhos absolutos)
  dev914.py run --vm 63 --label X -- <script> <args>   lanca e espera, FORA da fila: so alvo sem DDS
  dev914.py sh --vm 62 "<comando>"      comando remoto curto
"""
import io
import os
import shlex
import stat
import subprocess
import sys
import time

import paramiko

HERE = os.path.dirname(os.path.abspath(__file__))
WS = os.environ.get("WS914") or os.path.abspath(
    os.path.join(HERE, "..", "..", "..", "..")
)
SCRIPTS = os.path.join(HERE, "..", "vm")
# Endereços das VMs vêm de VM_HOSTS (ips separados por vírgula): a LAN de
# cada um fica fora do repositório.
HOSTS = os.environ.get("VM_HOSTS", "").split(",")
if not HOSTS or not HOSTS[0]:
    raise SystemExit("defina VM_HOSTS com as VMs da campanha")
REMOTE = "dds-e2-2026-12-21"
BRANCH = "fix/review-2026-12-18"


def home():
    """Diretório pessoal do usuário da campanha na VM (vem de VM_USER, nunca fixo no script)."""
    user = os.environ.get("VM_USER")
    if not user:
        raise SystemExit("credenciais ausentes: defina VM_USER e VM_PW")
    return f"/home/{user}"


def client(host):
    user, pw = os.environ.get("VM_USER"), os.environ.get("VM_PW")
    if not user or not pw:
        raise SystemExit("credenciais ausentes: defina VM_USER e VM_PW")
    c = paramiko.SSHClient()
    c.set_missing_host_key_policy(paramiko.AutoAddPolicy())
    c.connect(host, username=user, password=pw, timeout=25, banner_timeout=25,
              auth_timeout=25, allow_agent=False, look_for_keys=False)
    return c


def run(c, cmd, timeout=120):
    _, out, err = c.exec_command(cmd, timeout=timeout)
    text = out.read().decode("utf-8", "replace") + err.read().decode("utf-8", "replace")
    return out.channel.recv_exit_status(), text


def put_bytes(c, remote, data, mode=0o644):
    sftp = c.open_sftp()
    with sftp.open(remote, "wb") as fh:
        fh.write(data)
    sftp.chmod(remote, mode)
    sftp.close()


def get_tree(c, remote, local):
    sftp = c.open_sftp()
    os.makedirs(local, exist_ok=True)
    for entry in sftp.listdir_attr(remote):
        rpath, lpath = remote + "/" + entry.filename, os.path.join(local, entry.filename)
        if stat.S_ISDIR(entry.st_mode):
            get_tree(c, rpath, lpath)
        else:
            sftp.get(rpath, lpath)
    sftp.close()


def cmd_scripts(only=None):
    for host in HOSTS:
        if only and not host.endswith("." + only):
            continue
        c = client(host)
        try:
            for name in sorted(os.listdir(SCRIPTS)):
                path = os.path.join(SCRIPTS, name)
                if os.path.isfile(path):
                    with open(path, "rb") as fh:
                        data = fh.read().replace(b"\r\n", b"\n")
                    put_bytes(c, f"{home()}/{REMOTE}/scripts/{name}", data, 0o755)
            print(f"{host.rsplit('.', 1)[-1]}: scripts enviados")
        finally:
            c.close()


def cmd_push():
    diff = subprocess.run(["git", "-C", WS, "diff", "HEAD"], capture_output=True, check=True).stdout
    local = os.path.join(SCRIPTS, "wip.patch")
    with open(local, "wb") as fh:
        fh.write(diff)
    print(f"wip.patch: {len(diff)} bytes, {diff.count(b'diff --git')} arquivos")
    for host in HOSTS:
        c = client(host)
        try:
            put_bytes(c, f"{home()}/{REMOTE}/scripts/wip.patch", diff)
            print(f"{host.rsplit('.', 1)[-1]}: wip.patch enviado")
        finally:
            c.close()


def cmd_unwip():
    # Depois de commitar e fazer o bundle, o wip.patch já está dentro do commit:
    # sem removê-lo, check914.sh/test914.sh falham ao reaplicá-lo. Sem ele, os
    # scripts conferem o commit limpo (o manifest registra o SHA).
    local = os.path.join(SCRIPTS, "wip.patch")
    if os.path.exists(local):
        os.remove(local)
    for host in HOSTS:
        c = client(host)
        try:
            rc, text = run(c, f"rm -f ~/{REMOTE}/scripts/wip.patch && ls ~/{REMOTE}/scripts/wip.patch 2>&1 | head -1")
            print(f"{host.rsplit('.', 1)[-1]}: wip.patch removido")
        finally:
            c.close()


def cmd_bundle(base=None):
    head = subprocess.run(["git", "-C", WS, "rev-parse", "HEAD"], capture_output=True, check=True).stdout.decode().strip()
    tip = subprocess.run(["git", "-C", WS, "rev-parse", BRANCH], capture_output=True, check=True).stdout.decode().strip()
    # O bundle leva a ref pelo NOME da branch: `origin/b..HEAD` só grava `HEAD` e o
    # fetch914.sh não a acha pelo nome. A branch tem de ser o commit corrente.
    if tip != head:
        raise SystemExit(f"HEAD {head[:7]} != {BRANCH} {tip[:7]}: commitar na branch antes do bundle")
    # A base padrão é o origin; depois de um push direto (sem bundle) as VMs
    # ficaram no commit anterior e o bundle precisa partir dele — `bundle <base>`.
    base_arg = [base] if base else ["origin/" + BRANCH]
    base_commit = subprocess.run(["git", "-C", WS, "rev-parse", *base_arg], capture_output=True, check=True).stdout.decode().strip()
    if base_commit == head:
        print("HEAD igual à base: nada a enviar")
        return
    local = os.path.join(SCRIPTS, "head.bundle")
    r = subprocess.run(["git", "-C", WS, "bundle", "create", local, f"{base_commit}..{BRANCH}"],
                       capture_output=True, text=True)
    if r.returncode != 0:
        if "Refusing to create empty bundle" in r.stderr:
            print("HEAD igual ao origin: nada a enviar")
            return
        raise SystemExit(r.stderr)
    with open(local, "rb") as fh:
        data = fh.read()
    for host in HOSTS:
        c = client(host)
        try:
            run(c, f"mkdir -p ~/{REMOTE}/in")
            put_bytes(c, f"{home()}/{REMOTE}/in/head.bundle", data)
            rc, text = run(c, f"bash ~/{REMOTE}/scripts/fetch914.sh {head}")
            print(f"{host.rsplit('.', 1)[-1]}: rc={rc} {text.strip()[-300:]}")
        finally:
            c.close()


def cmd_fmt_pull(vm, label):
    for host in HOSTS:
        if host.endswith("." + vm):
            break
    else:
        raise SystemExit("VM nao encontrada")
    tmp = os.path.join(HERE, "fmt_pull")
    subprocess.run(["rm", "-rf", tmp], check=True)
    env = dict(os.environ)
    r = subprocess.run([sys.executable, os.path.join(HERE, "vm_fetch.py"), host, tmp,
                        f"{home()}/{REMOTE}/runs/{label}/fmt"], env=env, capture_output=True, text=True)
    print(r.stdout.strip()[-400:], r.stderr.strip()[-400:])
    src = os.path.join(tmp, "fmt")
    n = 0
    for root, _, files in os.walk(src):
        for name in files:
            rel = os.path.relpath(os.path.join(root, name), src)
            with open(os.path.join(root, name), "rb") as fh:
                data = fh.read()
            with open(os.path.join(WS, rel), "wb") as fh:
                fh.write(data.replace(b"\r\n", b"\n"))
            n += 1
    print(f"{n} arquivos formatados copiados para {WS}")


def main():
    a = sys.argv[1:]
    if not a:
        raise SystemExit(__doc__)
    cmd, rest = a[0], a[1:]
    if cmd == "scripts":
        only = rest[0] if rest else None
        cmd_scripts(only)
    elif cmd == "push":
        cmd_push()
    elif cmd == "bundle":
        cmd_bundle(rest[0] if rest else None)
    elif cmd == "unwip":
        cmd_unwip()
    elif cmd == "fmt-pull":
        cmd_fmt_pull(rest[1], rest[3])
    elif cmd == "fetch":
        env = dict(os.environ)
        r = subprocess.run([sys.executable, os.path.join(HERE, "vm_fetch.py")] + rest[1:], env=env)
        raise SystemExit(r.returncode)
    elif cmd == "sh":
        host = next(h for h in HOSTS if h.endswith("." + rest[1]))
        c = client(host)
        try:
            rc, text = run(c, rest[2], 600)
            print(text.rstrip())
            print(f"[exit={rc}]")
        finally:
            c.close()
    elif cmd == "run":
        # Fora da fila do coordenador: SÓ para alvo que não abre DDS (fmt,
        # clippy, teste unitário). Lança pelo launch.sh e espera a sentinela.
        #   run --vm 63 --label X -- <script> <args>
        opts, sep, sargs = rest[0:4], rest[4], rest[5:]
        if opts[0] != "--vm" or opts[2] != "--label" or sep != "--":
            raise SystemExit(__doc__)
        host = next(h for h in HOSTS if h.endswith("." + opts[1]))
        label, script = opts[3], sargs[0]
        sargs = sargs[1:]
        c = client(host)
        try:
            quoted = " ".join(shlex.quote(x) for x in [label, script] + sargs)
            rc, text = run(c, f"bash ~/{REMOTE}/scripts/launch.sh {quoted}")
            print(text.strip())
            if rc != 0:
                raise SystemExit(f"lançamento falhou (rc={rc})")
            t0 = time.time()
            while True:
                rc, text = run(c, f"P=~/{REMOTE}/runs/{shlex.quote(label)}/script.pid; "
                                  f"[ -f \"$P\" ] && kill -0 $(cat \"$P\") 2>/dev/null && echo vivo || echo fim")
                if "fim" in text or time.time() - t0 > 3600:
                    break
                time.sleep(5)
            rc, text = run(c, f"tail -n 25 ~/{REMOTE}/logs/{shlex.quote(label)}.log")
            print(text.rstrip())
            print(f"[{label}: {int(time.time() - t0)} s]")
        finally:
            c.close()
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
