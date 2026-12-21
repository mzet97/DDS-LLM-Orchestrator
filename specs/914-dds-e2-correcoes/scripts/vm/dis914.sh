#!/usr/bin/env bash
# Compara o código de máquina de funções de dois binários (release ou bench):
# mesmo conjunto de instruções e outros alinhamentos ⇒ a diferença de tempo é
# de colocação, não de código gerado.
#   dis914.sh <binário A> <binário B> <padrão (regex) do símbolo demangled>
# Para cada função que casa o padrão: número de instruções, diff das
# instruções com endereços absolutos normalizados, alinhamento do começo e
# das voltas de laço (mod 32 — o detector de laços do Broadwell trabalha em
# fronteiras de 32 bytes) e quantos saltos condicionais cruzam ou terminam
# numa fronteira de 32 bytes. Sem DDS.
source "${R914:-$HOME/dds-e2-2026-12-21}/scripts/lib914.sh"
a="${1:?binário A}"; b="${2:?binário B}"; pat="${3:?padrão}"
# Caminho relativo = dentro de $R/bin (os argumentos chegam sem expansão).
case "$a" in /*) ;; *) a="$R/bin/$a" ;; esac
case "$b" in /*) ;; *) b="$R/bin/$b" ;; esac
manifest_begin - "disassembly de /$pat/ em $(basename "$a") x $(basename "$b")"
[ -x "$a" ] && [ -x "$b" ] || { manifest_end 4 "binário ausente: $a / $b"; exit 4; }
echo "a=$a sha256=$(sha256sum "$a" | cut -d' ' -f1)" | tee -a "$RUN/manifest.txt"
echo "b=$b sha256=$(sha256sum "$b" | cut -d' ' -f1)" | tee -a "$RUN/manifest.txt"
python3 - "$a" "$b" "$pat" "$RUN" <<'PY' 2>&1 | tee "$RUN/disassembly.txt"
import re
import subprocess
import sys

bin_a, bin_b, pat, run = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
rx = re.compile(pat)
HEAD = re.compile(r"^([0-9a-f]+) <(.+)>:$")
INSN = re.compile(r"^\s+([0-9a-f]+):\s+(\S.*)$")


def dump(binary):
    """{nome: [endereço, [(endereço, texto), ...]]} de um binário."""
    text = subprocess.run(
        ["objdump", "-d", "-C", "--no-show-raw-insn", binary],
        capture_output=True, text=True, check=True,
    ).stdout
    funcs = {}
    cur = None
    for line in text.splitlines():
        m = HEAD.match(line)
        if m:
            cur = [int(m.group(1), 16), []]
            funcs[m.group(2)] = cur
        elif cur is not None:
            m = INSN.match(line)
            if m:
                cur[1].append([int(m.group(1), 16), m.group(2).strip()])
    return funcs


def norm(op):
    """Texto da instrução sem endereços absolutos nem comentário do objdump."""
    op = re.sub(r"\s+# .*$", "", op)
    # Alvo com símbolo: fica o nome e o deslocamento dentro do símbolo.
    op = re.sub(r"^((?:call|j[a-z]+)\S*)\s+[0-9a-f]+ <(.+)>$", r"\1 <\2>", op)
    op = re.sub(r"0x[0-9a-f]+\(%rip\)", "RIP(%rip)", op)
    op = re.sub(r"\$0x[0-9a-f]{5,}", "$ADDR", op)
    op = re.sub(r"\b[0-9a-f]{5,}\b", "ADDR", op)
    return op


def sizes_of(insns):
    return [insns[i + 1][0] - insns[i][0] for i in range(len(insns) - 1)] + [0]


def calls(insns):
    """Multiset {alvo: n} dos `call` de uma função."""
    out = {}
    for addr, op in insns:
        m = re.match(r"^call\S*\s+(?:[0-9a-f]+ )?<(.+)>$", op)
        if m:
            out[m.group(1)] = out.get(m.group(1), 0) + 1
        elif op.startswith("call"):
            out[op] = out.get(op, 0) + 1
    return out


def report(name, fa, fb, run):
    print(f"\n== {name}")
    if name not in fa or name not in fb:
        which = fa if name in fa else fb
        print(f"   SÓ EM {'A' if name in fa else 'B'}: {len(which[name][1])} instruções")
        return
    ia, ib = fa[name][1], fb[name][1]
    arquivo = re.sub(r"[^A-Za-z0-9]+", "_", name)[-48:].strip("_")
    na = [norm(i[1]) for i in ia]
    nb = [norm(i[1]) for i in ib]
    print(f"   instruções: A={len(ia)} B={len(ib)}")
    if na == nb:
        print("   MESMO código gerado (mnemônicos e operandos normalizados)")
    else:
        dif = [i for i in range(min(len(na), len(nb))) if na[i] != nb[i]]
        print(f"   CÓDIGO DIFERENTE: {len(dif)} linhas distintas + {abs(len(na) - len(nb))} de diferença de tamanho")
        for i in dif[:10]:
            print(f"      A[{i}] {na[i]}\n      B[{i}] {nb[i]}")
        ca, cb = calls(ia), calls(ib)
        for alvo in sorted(set(ca) | set(cb)):
            if ca.get(alvo, 0) != cb.get(alvo, 0):
                print(f"      calls: A={ca.get(alvo, 0)} B={cb.get(alvo, 0)}  {alvo[:150]}")
        # Listagem completa (com endereços) para leitura lado a lado.
        for lado, base, insns in (("A", fa[name][0], ia), ("B", fb[name][0], ib)):
            with open(f"{run}/dump_{lado}_{arquivo}.txt", "w", encoding="utf-8") as fh:
                fh.write(f"{name} @ {base:#x} (mod 64 = {base % 64})\n")
                for addr, op in insns:
                    fh.write(f"+{addr - base:06x}  {addr % 64:02d}/{addr % 32:02d}  {op}\n")
    ba, bb = fa[name][0], fb[name][0]
    sa, sb = sizes_of(ia), sizes_of(ib)
    back_a, back_b, cross_a, cross_b = set(), set(), 0, 0
    for insns, sizes, base, backs in ((ia, sa, ba, back_a), (ib, sb, bb, back_b)):
        for i, (addr, op) in enumerate(insns):
            if not re.match(r"^j[a-z]+\s", op):
                continue
            m = re.match(r"^j[a-z]+\s+<(.+)\+(0x[0-9a-f]+)>$", op)
            if m and m.group(1) == name:
                target = base + int(m.group(2), 16)
                if target < addr:
                    backs.add(target % 32)
            size = sizes[i]
            if size and (addr // 32 != (addr + size - 1) // 32 or (addr + size) % 32 == 0):
                if insns is ia:
                    cross_a += 1
                else:
                    cross_b += 1
    print(f"   começo mod 64: A={ba % 64} B={bb % 64}")
    print(f"   voltas de laço (alvo mod 32): A={sorted(back_a)} B={sorted(back_b)}")
    print(f"   saltos cruzando/terminando em fronteira de 32 B: A={cross_a} B={cross_b}")


fa = dump(bin_a)
fb = dump(bin_b)
run = sys.argv[4]
na = sorted(n for n in fa if rx.search(n))
nb = sorted(n for n in fb if rx.search(n))
print(f"funções que casam: A={len(na)} B={len(nb)}")
for name in sorted(set(na) | set(nb)):
    report(name, fa, fb, run)
PY
rc=${PIPESTATUS[0]}
[ "$rc" -eq 0 ] || { manifest_end 5 "python rc=$rc"; exit 5; }
manifest_end 0 "disassembly ok"
