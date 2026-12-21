#!/usr/bin/env bash
# Segura a fila de DDS por <segundos> sem abrir participante nenhum — só para
# conferir que o coordenador recusa uma segunda execução `--dds`.
#   hold914.sh <segundos>
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
manifest_begin - "ocupacao de teste da fila (sem DDS) por ${1:-10} s"
manifest_src "$R/ws"
sleep "${1:-10}"
manifest_end 0 "fila liberada"
