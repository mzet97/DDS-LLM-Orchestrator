#!/usr/bin/env bash
# netem_guard.sh — Emulacao controlada de rede (tc netem) para EXP5 Etapa 3 e EXT4.
#
# Seguranca operacional:
# - Nunca aplica perda/atraso na porta SSH (TCP 22): usa prio band 1 para SSH
#   (sem degradacao) e band 3 com netem para o trafego DDS/UDP.
# - Sempre dispara um watchdog em background que remove o qdisc automaticamente
#   apos --timeout-s (default 120 s) para impedir perda permanente de acesso.
#
# Uso:
#   sudo ./netem_guard.sh apply --iface eth0 --delay-ms 30 --jitter-ms 5 --loss-pct 2 --timeout-s 120
#   sudo ./netem_guard.sh clear --iface eth0
#   ./netem_guard.sh status --iface eth0

set -euo pipefail

CMD="${1:-}"
shift || true

IFACE=""
DELAY_MS="0"
JITTER_MS="0"
LOSS_PCT="0"
TIMEOUT_S="120"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --iface) IFACE="$2"; shift 2 ;;
    --delay-ms) DELAY_MS="$2"; shift 2 ;;
    --jitter-ms) JITTER_MS="$2"; shift 2 ;;
    --loss-pct) LOSS_PCT="$2"; shift 2 ;;
    --timeout-s) TIMEOUT_S="$2"; shift 2 ;;
    *) echo "arg desconhecido: $1" >&2; exit 2 ;;
  esac
done

if [[ -z "$IFACE" ]]; then
  IFACE="$(ip route show default 2>/dev/null | awk '/default/{print $5; exit}')"
  IFACE="${IFACE:-lo}"
fi

PID_FILE="/tmp/netem_watchdog_${IFACE}.pid"

clear_netem() {
  if [[ -f "$PID_FILE" ]]; then
    old_pid="$(cat "$PID_FILE" 2>/dev/null || true)"
    if [[ -n "$old_pid" ]] && kill -0 "$old_pid" 2>/dev/null; then
      kill "$old_pid" 2>/dev/null || true
    fi
    rm -f "$PID_FILE"
  fi
  tc qdisc del dev "$IFACE" root 2>/dev/null || true
}

case "$CMD" in
  clear)
    clear_netem
    echo "netem_guard: cleared dev=${IFACE}"
    ;;
  status)
    tc qdisc show dev "$IFACE"
    ;;
  apply)
    clear_netem
    NETEM_ARGS=()
    if [[ "$DELAY_MS" != "0" ]]; then
      if [[ "$JITTER_MS" != "0" ]]; then
        NETEM_ARGS+=(delay "${DELAY_MS}ms" "${JITTER_MS}ms")
      else
        NETEM_ARGS+=(delay "${DELAY_MS}ms")
      fi
    fi
    if [[ "$LOSS_PCT" != "0" ]]; then
      NETEM_ARGS+=(loss "${LOSS_PCT}%")
    fi
    if [[ ${#NETEM_ARGS[@]} -eq 0 ]]; then
      NETEM_ARGS+=(delay 0ms)
    fi
    if [[ "$IFACE" == "lo" ]]; then
      # Loopback nunca carrega SSH externo: aplica netem diretamente sem prio/u32.
      tc qdisc add dev lo root netem "${NETEM_ARGS[@]}"
    else
      # Interface de rede real:
      # - priomap todo em 1 (banda 1:2, limpa) garante que nenhum TCP/ICMP (mesmo com TOS != 0)
      #   caia acidentalmente na banda 1:3 (netem).
      # - SSH (TCP 22) vai explicitamente para a banda prioritaria 1:1 (limpa).
      # - Apenas trafego experimental UDP/RTPS (ip protocol 17) vai para a banda 1:3 (netem).
      tc qdisc add dev "$IFACE" root handle 1: prio bands 3 priomap 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1
      tc qdisc add dev "$IFACE" parent 1:3 handle 30: netem "${NETEM_ARGS[@]}"
      tc filter add dev "$IFACE" protocol ip parent 1:0 prio 1 u32 match ip protocol 6 0xff match ip sport 22 0xffff flowid 1:1
      tc filter add dev "$IFACE" protocol ip parent 1:0 prio 1 u32 match ip protocol 6 0xff match ip dport 22 0xffff flowid 1:1
      tc filter add dev "$IFACE" protocol ip parent 1:0 prio 2 u32 match ip protocol 17 0xff flowid 1:3
    fi

    # Watchdog automatico de seguranca
    (
      sleep "$TIMEOUT_S"
      tc qdisc del dev "$IFACE" root 2>/dev/null || true
      rm -f "$PID_FILE"
    ) >/dev/null 2>&1 &
    echo $! > "$PID_FILE"
    echo "netem_guard: applied dev=${IFACE} delay=${DELAY_MS}ms jitter=${JITTER_MS}ms loss=${LOSS_PCT}% watchdog=${TIMEOUT_S}s"
    ;;
  *)
    echo "uso: $0 <apply|clear|status> [--iface IF] [--delay-ms D] [--jitter-ms J] [--loss-pct P] [--timeout-s T]" >&2
    exit 2
    ;;
esac
