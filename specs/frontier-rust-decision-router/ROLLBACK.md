# ROLLBACK

Pré-condição: nenhum dado DDS muda de formato nesta migração.

1. Parar o `decision-router` (único publicador novo).
2. (Se estava active) remover `--calibration-pin` do `wf-run` ou restaurá-lo
   ao valor histórico — decisões novas voltam a shadow na hora.
3. Subir o worker histórico em shadow (comando em
   LEGACY_LAYA_INVENTORY.md) no mesmo domínio isolado.
4. Confirmar com `wf-observe`: decisões voltam com `producer_id` do worker
   e `tasks_seen=0` em shadow.

Rollback NÃO desbloqueia treino: T913/T914 continuam suspensos, e os
artefatos T900–T912 permanecem como estavam (hashes no manifesto).
Testado nesta entrega: o caminho de rollback é por configuração/processo;
o loopback valida o comportamento shadow que o rollback assume.
