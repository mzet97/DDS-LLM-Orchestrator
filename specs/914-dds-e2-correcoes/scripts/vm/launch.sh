#!/usr/bin/env bash
# Lanca destacado um script da campanha 914: launch.sh <label> <script> [args...]
# O `&` recai sobre um comando simples (sobre uma cadeia de `&&`, a subshell
# ficaria segurando o canal do SSH e a sessao nao fecha). O script roda em
# sessao propria (setsid): o coordenador mata o grupo inteiro pelo PID impresso.
R="${R914:-$HOME/dds-e2-2026-12-21}"
label="${1:?label}"; script="${2:?script}"; shift 2
mkdir -p "$R/logs" "$R/runs/$label"
cd "$R" || exit 3
LABEL914="$label" setsid nohup bash "$R/scripts/$script" "$@" > "$R/logs/$label.log" 2>&1 < /dev/null &
sleep 1
echo "lancado $script ($label): pid $(cat "$R/runs/$label/script.pid" 2>/dev/null || echo '?')"
