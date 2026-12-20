#!/usr/bin/env bash
# Controle positivo do LSan com o mesmo nightly e as mesmas flags de sanitizer do
# gate: dois programas que vazam 1 MB de proposito, sem ponteiro sobrando.
#   probe 1: pergunta ao LSan em tempo de execucao (__lsan_do_recoverable_leak_check)
#   probe 2: so deixa a checagem do fim do processo rodar (o que os passos leakw_* fazem)
set -uo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd /tmp || exit 3
for p in lsan_probe lsan_probe2; do
  rustc +nightly -Zsanitizer=address --target x86_64-unknown-linux-gnu -o "/tmp/${p}_v2" "/tmp/$p.rs" > "/tmp/${p}_build.log" 2>&1
  echo "build $p RC=$? $(grep -c '^error' /tmp/${p}_build.log) erros"
done
echo "rustc: $(rustc +nightly -vV | grep -m1 release)"
echo "== probe 1 (chamada explicita)"
ASAN_OPTIONS=detect_leaks=1:halt_on_error=0 /tmp/lsan_probe_v2 > /tmp/lsan_probe_v2.out 2>&1; rc=$?
grep -E "__lsan_do_recoverable_leak_check|ERROR: LeakSanitizer|SUMMARY|direct leak|indirect leak" /tmp/lsan_probe_v2.out | cut -c1-150 | head -n 6
echo "rc=$rc"
echo "== probe 2 (so a checagem de saida)"
ASAN_OPTIONS=detect_leaks=1:halt_on_error=0 /tmp/lsan_probe2_v2 > /tmp/lsan_probe2_v2.out 2>&1; rc=$?
grep -E "ERROR: LeakSanitizer|SUMMARY|direct leak|indirect leak|fim;" /tmp/lsan_probe2_v2.out | cut -c1-150 | head -n 6
echo "rc=$rc"
echo "== flags do runtime num binario de teste do gate (client)"
W="$HOME/tese-review-2026-12-20"
f="$(grep -m1 '^     Running' "$W/logs/leakw_client.log" | grep -oE '\(/home[^)]*\)' | tr -d '()')"
[ -x "$f" ] || f="$(find "$W/target-san" -type f -name 'client-*' -perm -u+x | head -n 1)"
echo "binario: ${f##*/}"
ASAN_OPTIONS=help=1 "$f" --list 2>&1 | grep -n -E "detect_leaks|leak_check_at_exit" | head -n 4 | cut -c1-140
echo "NEEDED ddsc: $(objdump -p "$f" | grep NEEDED | grep -c ddsc) (0 = estatico)"
echo "LSAN_PROBE_DONE"
