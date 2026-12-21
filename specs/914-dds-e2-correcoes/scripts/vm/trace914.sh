#!/usr/bin/env bash
# Roda outro script da campanha com o rastreamento do CycloneDDS ligado
# (diagnóstico pontual; não é caminho de gate). O traço vai para
# runs/<rótulo>/trace.log e a configuração para runs/<rótulo>/trace.xml; o
# restante da configuração do CycloneDDS fica no default.
#   trace914.sh <categorias|-> <script> <args...>
# Ex.: trace914.sh error,warning,info test914.sh -p dds-dataspace --features dds --test X
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
cats="${1:?categorias ou -}"; script="${2:?script}"; shift 2
cfg="$RUN/trace.xml"
{
  echo '<?xml version="1.0" encoding="UTF-8" ?>'
  echo '<CycloneDDS xmlns="https://cdds.io/config">'
  echo '  <Tracing>'
  echo '    <Verbosity>config</Verbosity>'
  echo "    <OutputFile>$RUN/trace.log</OutputFile>"
  [ "$cats" != "-" ] && echo "    <Category>$cats</Category>"
  echo '  </Tracing>'
  echo '</CycloneDDS>'
} > "$cfg"
export CYCLONEDDS_URI="file://$cfg"
exec bash "$R/scripts/$script" "$@"
