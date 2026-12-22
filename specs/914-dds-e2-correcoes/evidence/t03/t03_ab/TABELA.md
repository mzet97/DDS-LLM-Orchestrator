# Antes e depois, alternado — T03 (agente de 8822048 puro x agente da T03)

Gerado por `tabela_e2.py` sobre as seis pastas abaixo (3 rodadas alternadas, .62, debug, domínio 231, seed 7, 12 s de envio por célula). `ctrl_rN` = agente sha `77a88b1f…` (build de `ws-t03c`, árvore limpa em `8822048`); `t03_rN` = agente sha `ce25492a…` (build de `ws-dev`, `8822048` + patch da T03). O `dds-bench` é o mesmo binário nas duas pontas (sha `09005cfe…`). A janela é a do bench (do início ao fim da medição): no controle das células de 128 workers ela passa dos 12 s de envio porque o bench espera as respostas atrasadas.

| Célula | Rodada | Registros | OK | Falhas | Janela (s) | Vazão útil (ok/s) | CPU agente (s) | CPU cliente (s) | RSS máx. agente (MiB) | RSS máx. cliente (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 128 × 12 per-worker | `ctrl_r1` | 2585 | 2585 | 0 | 21.9 | 118 | 12.33 | 41.89 | 143.6 | 284.3 |
| 128 × 12 per-worker | `t03_r1` | 5697 | 5697 | 0 | 14.7 | 387 | 15.57 | 54.96 | 201.9 | 352.0 |
| 128 × 12 per-worker | `ctrl_r2` | 2577 | 2577 | 0 | 20.8 | 124 | 12.04 | 40.07 | 143.0 | 281.3 |
| 128 × 12 per-worker | `t03_r2` | 5586 | 5586 | 0 | 14.7 | 379 | 14.91 | 52.43 | 198.0 | 345.9 |
| 128 × 12 per-worker | `ctrl_r3` | 2530 | 2530 | 0 | 22.4 | 113 | 12.07 | 43.23 | 140.7 | 283.8 |
| 128 × 12 per-worker | `t03_r3` | 5710 | 5710 | 0 | 14.7 | 388 | 15.45 | 52.22 | 202.0 | 352.2 |
| 128 × 12 shared | `ctrl_r1` | 4034 | 4034 | 0 | 16.4 | 246 | 16.56 | 16.04 | 194.3 | 89.0 |
| 128 × 12 shared | `t03_r1` | 5933 | 5933 | 0 | 14.7 | 403 | 15.66 | 10.08 | 206.1 | 99.9 |
| 128 × 12 shared | `ctrl_r2` | 3992 | 3992 | 0 | 15.9 | 251 | 14.93 | 14.69 | 191.7 | 87.3 |
| 128 × 12 shared | `t03_r2` | 5910 | 5910 | 0 | 14.7 | 401 | 14.93 | 9.77 | 204.9 | 100.1 |
| 128 × 12 shared | `ctrl_r3` | 4047 | 4047 | 0 | 16.1 | 252 | 15.72 | 15.52 | 195.6 | 99.0 |
| 128 × 12 shared | `t03_r3` | 5943 | 5943 | 0 | 14.7 | 404 | 14.77 | 9.76 | 206.7 | 100.6 |
| 64 × 12 shared | `ctrl_r1` | 2976 | 2976 | 0 | 14.7 | 202 | 8.78 | 6.73 | 130.7 | 64.0 |
| 64 × 12 shared | `t03_r1` | 3008 | 3008 | 0 | 14.7 | 205 | 8.26 | 5.62 | 128.5 | 63.5 |
| 64 × 12 shared | `ctrl_r2` | 2945 | 2945 | 0 | 14.6 | 201 | 8.49 | 6.64 | 130.1 | 64.2 |
| 64 × 12 shared | `t03_r2` | 2967 | 2967 | 0 | 14.7 | 202 | 8.28 | 5.61 | 127.2 | 62.7 |
| 64 × 12 shared | `ctrl_r3` | 2752 | 2752 | 0 | 14.5 | 189 | 6.66 | 4.77 | 121.2 | 60.6 |
| 64 × 12 shared | `t03_r3` | 3008 | 3008 | 0 | 14.7 | 205 | 8.37 | 5.65 | 128.2 | 63.4 |
