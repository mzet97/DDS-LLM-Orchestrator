"""Verificador equivalente de scripts/ci/check-security-workflows.sh.

O host Windows nao tem Git Bash para Z:, entao este verificador reproduz a
semantica do script em Python. `grep -Eq` opera por linha: por isso as
ancoras `^` e `$` sao avaliadas com re.MULTILINE.
"""
import re
import sys
import pathlib

WORKFLOW = pathlib.Path(".github/workflows/security.yml")
SCRIPT = pathlib.Path("scripts/ci/check-security-workflows.sh")


def required_patterns(script_text):
    m = re.search(r"required=\((.*?)\n\)", script_text, re.S)
    return re.findall(r"'([^']+)'", m.group(1)) if m else []


def check(workflow_text, script_text):
    problems = []
    patterns = required_patterns(script_text)
    for p in patterns:
        py_pattern = p.replace("[[:space:]]", r"\s")
        try:
            # grep -E e por linha: ^ e $ ancoram em cada linha do arquivo
            if not re.search(py_pattern, workflow_text, re.M):
                problems.append(f"padrao ausente: {p}")
        except re.error as exc:
            problems.append(f"regex invalida {p}: {exc}")

    # o shell so considera `uses:` que contenha `@`
    for use in re.findall(r"uses:\s+(\S+@\S+)", workflow_text):
        ref = use.split("@")[-1]
        if not re.fullmatch(r"[0-9a-f]{40}", ref):
            problems.append(f"action mutavel: {use}")

    cache_uses = len(re.findall(r"uses:\s+Swatinem/rust-cache@", workflow_text))
    uncached = len(re.findall(r"cache-targets:\s+false", workflow_text))
    if cache_uses != uncached:
        problems.append(
            f"cache-targets: {cache_uses} caches x {uncached} cache-targets:false"
        )

    if re.search(r"continue-on-error:\s*true", workflow_text):
        problems.append("continue-on-error nao permitido")

    return patterns, problems


def self_test(workflow_text, script_text):
    """Controles negativos: cada mutacao precisa ser detectada."""
    cases = []

    def expect(name, mutated, fragment):
        _, problems = check(mutated, script_text)
        cases.append((name, any(fragment in p for p in problems)))

    expect(
        "sem permissions",
        workflow_text.replace("permissions:", "permissoes:", 1),
        "padrao ausente: ^permissions:",
    )
    expect(
        "action mutavel",
        workflow_text.replace("11d5960a326750d5838078e36cf38b85af677262", "v4", 1),
        "action mutavel",
    )
    expect(
        "continue-on-error",
        workflow_text + "\n      - run: echo\n        continue-on-error: true\n",
        "continue-on-error nao permitido",
    )
    expect(
        "cache sem cache-targets",
        workflow_text.replace("cache-targets: false", "cache-targets: true", 1),
        "cache-targets:",
    )
    expect(
        "sem ws_test",
        workflow_text.replace("bash tools/ws_test.sh", "bash tools/ws_test_x.sh", 1),
        "padrao ausente: bash tools/ws_test.sh",
    )
    return cases


def main(argv):
    workflow_text = WORKFLOW.read_text(encoding="utf-8")
    script_text = SCRIPT.read_text(encoding="utf-8")
    patterns, problems = check(workflow_text, script_text)

    print(f"padroes exigidos: {len(patterns)}")
    for p in problems:
        print("PROBLEMA:", p)
    ok = not problems
    print("politica: OK" if ok else f"politica: {len(problems)} problema(s)")

    if "--self-test" in argv:
        cases = self_test(workflow_text, script_text)
        for name, detected in cases:
            print(f"controle {name}: {'detectado' if detected else 'NAO DETECTADO'}")
        if not all(detected for _, detected in cases):
            ok = False

    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
