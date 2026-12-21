#!/usr/bin/env python3
"""Coordenador unico da fila de execucoes com DDS na LAN (campanha 914).

As VMs do cluster se enxergam por multicast: duas execucoes com participantes
DDS ao mesmo tempo se contaminam, mesmo em VMs diferentes, e um lock local por
VM nao coordena a LAN. Este coordenador, na maquina do autor, e o unico
lancador das execucoes da campanha:

  - `run --dds` so entra se nao houver execucao ativa nem processo da campanha
    em nenhuma VM, e fica ativa ate o script acabar E os PIDs que ele registrou
    serem encerrados;
  - `run` sem `--dds` (fmt, clippy, build) passa fora da fila, mas fica no
    historial;
  - limite externo de seguranca (`--timeout`): ao estourar, mata o grupo do
    script e os PIDs registrados, e registra o estouro a parte.

Credenciais pelas variaveis de ambiente VM_USER e VM_PW (transientes; nada e
gravado em disco). NUNCA imprime usuario/senha. Hosts: VM_HOSTS (default .61-.64).

Uso (sempre na maquina do autor):
  python lan_coord.py status
  python lan_coord.py run --vm 62 --label X --timeout 1800 --dds --wait -- t01_run.sh ws dbg-ctrl "w64:d12:shared"
  python lan_coord.py run --vm 61 --label Y --wait -- build.sh ws dbg-ctrl debug -p agent --bin agent --features dds
  python lan_coord.py log --vm 62 --label X [--tail 40]
"""
import argparse
import json
import os
import shlex
import sys
import threading
import time
from datetime import datetime, timezone

import paramiko

BASE = os.path.dirname(os.path.abspath(__file__))
STATE = os.path.join(BASE, "lan_queue.json")
LOCK = os.path.join(BASE, "lan_queue.lock")
# Endereços das VMs vêm de VM_HOSTS (ips separados por vírgula): a LAN de
# cada um fica fora do repositório.
HOSTS = os.environ.get("VM_HOSTS", "").split(",")
if not HOSTS or not HOSTS[0]:
    raise SystemExit("defina VM_HOSTS com as VMs da campanha")
REMOTE = "dds-e2-2026-12-21"
# Processos da campanha capazes de abrir participante DDS (binarios dos alvos).
# O `[d]` inicial impede o padrao de casar com o proprio shell que o contem.
PROBE_RE = (
    r"[d]ds-e2-2026-12-21/(lib/)?target/[^ ]*/(deps|examples)/"
    r"|[d]ds-e2-2026-12-21/(lib/)?target/[^ ]*/(debug|release|profiling|test)/"
    r"(agent|dds-bench|orchestrator|llm-gateway|mcp-gateway|studio-node|policy-engine|"
    r"context-store|observability|control-panel|det-responder)( |$)"
)


def utc():
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def creds():
    user, pw = os.environ.get("VM_USER"), os.environ.get("VM_PW")
    if not user or not pw:
        raise SystemExit("credenciais ausentes: defina VM_USER e VM_PW")
    return user, pw


def host_of(vm):
    for h in HOSTS:
        if h.endswith("." + vm.lstrip(".")):
            return h
    raise SystemExit(f"VM .{vm} nao esta em VM_HOSTS")


def ssh(host, cmd, timeout=90):
    """Devolve (stdout+stderr, rc); rc=-1 quando a propria conexao falhou."""
    user, pw = creds()
    client = paramiko.SSHClient()
    client.set_missing_host_key_policy(paramiko.AutoAddPolicy())
    try:
        client.connect(
            host, username=user, password=pw, timeout=25, banner_timeout=25,
            auth_timeout=25, allow_agent=False, look_for_keys=False,
        )
        _, out, err = client.exec_command(cmd, timeout=timeout, get_pty=False)
        text = out.read().decode("utf-8", "replace")
        e = err.read().decode("utf-8", "replace")
        rc = out.channel.recv_exit_status()
        return text + (("\n" + e) if e.strip() else ""), rc
    except Exception as exc:  # conexao e retry do chamador
        return f"[ssh {host}: {type(exc).__name__}: {exc}]", -1
    finally:
        try:
            client.close()
        except Exception:
            pass


def state_load():
    try:
        with open(STATE, "r", encoding="utf-8") as fh:
            data = json.load(fh)
    except (OSError, ValueError):
        data = {}
    data.setdefault("active", None)
    data.setdefault("history", [])
    return data


def state_save(data):
    tmp = STATE + ".tmp"
    with open(tmp, "w", encoding="utf-8") as fh:
        json.dump(data, fh, indent=1, ensure_ascii=False)
    os.replace(tmp, STATE)


class Lock:
    def __enter__(self):
        for _ in range(60):
            try:
                self.fd = os.open(LOCK, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
                os.write(self.fd, str(os.getpid()).encode())
                return self
            except FileExistsError:
                time.sleep(1)
        raise SystemExit(f"lock ocupado: {LOCK} (apague so se nao houver coordenador rodando)")

    def __exit__(self, *exc):
        os.close(self.fd)
        os.remove(LOCK)


def probe():
    """Processos da campanha vivos por VM (dicionario host -> linhas)."""
    found = {}
    cmd = "pgrep -af '%s' || true" % PROBE_RE.replace("'", "'\\''")
    def work(host):
        for attempt in range(3):
            out, rc = ssh(host, cmd, 60)
            if rc >= 0:
                found[host] = [ln for ln in out.splitlines() if ln.strip()]
                return
        found[host] = ["[sonda falhou nesta VM]"]
    threads = [threading.Thread(target=work, args=(h,)) for h in HOSTS]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    return found


def show_probe(found):
    for host, lines in found.items():
        tag = host.rsplit(".", 1)[-1]
        for ln in lines:
            print(f"  .{tag}: {ln[:200]}")


def cmd_status(_args):
    st = state_load()
    print(f"UTC {utc()}")
    act = st["active"]
    if act:
        print(f"ATIVA: {act['label']} na .{act['vm']} desde {act['inicio_utc']} "
              f"(dds={act['dds']}, dominio={act['domain']}, timeout={act['timeout']}s, pid={act.get('pid')})")
    else:
        print("fila vazia: nenhuma execucao ativa")
    print("processos da campanha por VM:")
    show_probe(probe())
    print("ultimas execucoes:")
    for h in st["history"][-15:]:
        print(f"  {h.get('fim_utc', '-')}  .{h['vm']}  {h['label']}  dds={h['dds']}  "
              f"rc={h.get('rc', '?')}  estourado={h.get('estourado', False)}")


def cmd_run(a):
    host = host_of(a.vm)
    script, sargs = a.args[0], a.args[1:]
    with Lock():
        st = state_load()
        if a.dds and st["active"]:
            raise SystemExit(f"fila ocupada por {st['active']['label']} na .{st['active']['vm']} "
                             f"(desde {st['active']['inicio_utc']}); use `status`")
        if a.dds:
            found = probe()
            if any(found.values()):
                print("processos da campanha ainda vivos (nada foi lancado):")
                show_probe(found)
                if not a.force:
                    raise SystemExit("recusado: limpe os processos acima ou use --force")
        quoted = " ".join(shlex.quote(x) for x in [a.label, script] + sargs)
        out, rc = ssh(host, f"bash ~/{REMOTE}/scripts/launch.sh {quoted}")
        print(out.strip())
        if rc != 0:
            raise SystemExit(f"lancamento falhou (rc={rc})")
        entry = {
            "label": a.label, "vm": a.vm, "script": script, "args": sargs, "dds": a.dds,
            "domain": a.domain, "timeout": a.timeout, "inicio_utc": utc(), "pid": None,
        }
        for _ in range(15):
            out, rc = ssh(host, f"cat ~/{REMOTE}/runs/{shlex.quote(a.label)}/script.pid 2>/dev/null")
            if rc == 0 and out.strip().isdigit():
                entry["pid"] = int(out.strip())
                break
            time.sleep(1)
        st["active"] = entry
        state_save(st)
        if not a.wait:
            print(f"lançado e registrado: {entry}")
            return
        t0 = time.time()
        estourado, falhas = False, 0
        while True:
            out, rc = ssh(host, f"kill -0 {entry['pid']} 2>/dev/null && echo vivo || echo fim", 60)
            if rc < 0:
                falhas += 1
                if falhas >= 12:
                    print("conexao falhando repetidamente; a execucao segue na VM "
                          "(confira com `status`)")
                    return
            else:
                falhas = 0
                if "fim" in out:
                    break
                if time.time() - t0 > a.timeout:
                    estourado = True
                    ssh(host, f"kill -TERM -- -{entry['pid']} 2>/dev/null; sleep 5; "
                              f"kill -KILL -- -{entry['pid']} 2>/dev/null; true")
                    break
            time.sleep(a.poll)
        # Limpeza por PID (os que o script registrou) e conferencia na LAN inteira.
        lab = shlex.quote(a.label)
        ssh(host, f"P=~/{REMOTE}/runs/{lab}/pids; [ -f \"$P\" ] && "
                  f"{{ for p in $(cat \"$P\"); do kill -TERM $p 2>/dev/null; done; sleep 3; "
                  f"for p in $(cat \"$P\"); do kill -KILL $p 2>/dev/null; done; }}; true")
        time.sleep(2)
        left = probe()
        out, _ = ssh(host, f"grep '^rc=' ~/{REMOTE}/runs/{lab}/manifest.txt 2>/dev/null | tail -n 1; "
                           f"grep '^resultado=' ~/{REMOTE}/runs/{lab}/manifest.txt 2>/dev/null | tail -n 1")
        entry["fim_utc"] = utc()
        entry["estourado"] = estourado
        entry["rc"] = next((ln[3:].strip() for ln in out.splitlines() if ln.startswith("rc=")), "?")
        entry["resultado"] = next((ln[10:].strip() for ln in out.splitlines() if ln.startswith("resultado=")), "")
        entry["sobras"] = {h.rsplit(".", 1)[-1]: v for h, v in left.items() if v}
        st["active"] = None
        st["history"].append(entry)
        state_save(st)
        print(f"\n{a.label}: {'ESTOURADO (limite externo de ' + str(a.timeout) + ' s)' if estourado else 'encerrado'} "
              f"em {int(time.time() - t0)} s; rc={entry['rc']}; {entry['resultado']}")
        if any(left.values()):
            print("processos da campanha AINDA VIVOS depois da limpeza:")
            show_probe(left)
        out, _ = ssh(host, f"tail -n {a.tail} ~/{REMOTE}/logs/{lab}.log")
        print(out.rstrip())


def cmd_log(a):
    host = host_of(a.vm)
    out, rc = ssh(host, f"tail -n {a.tail} ~/{REMOTE}/logs/{shlex.quote(a.label)}.log")
    print(out.rstrip())


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("status")
    r = sub.add_parser("run")
    r.add_argument("--vm", required=True)
    r.add_argument("--label", required=True)
    r.add_argument("--dds", action="store_true", help="a execucao abre participantes DDS: entra na fila da LAN")
    r.add_argument("--domain", default="-")
    r.add_argument("--timeout", type=int, default=3600, help="limite externo de seguranca, em segundos")
    r.add_argument("--poll", type=float, default=10.0)
    r.add_argument("--wait", action="store_true")
    r.add_argument("--force", action="store_true", help="lanca mesmo com processos da campanha vivos")
    r.add_argument("--tail", type=int, default=30)
    r.add_argument("args", nargs=argparse.REMAINDER)
    l = sub.add_parser("log")
    l.add_argument("--vm", required=True)
    l.add_argument("--label", required=True)
    l.add_argument("--tail", type=int, default=40)
    a = ap.parse_args()
    if a.cmd == "status":
        cmd_status(a)
    elif a.cmd == "log":
        cmd_log(a)
    else:
        if a.args and a.args[0] == "--":
            a.args = a.args[1:]
        if not a.args:
            raise SystemExit("informe o script e os argumentos depois de --")
        if a.dds and not a.wait:
            a.wait = True  # execucao com DDS sem acompanhamento deixa a fila presa
        cmd_run(a)


if __name__ == "__main__":
    main()
