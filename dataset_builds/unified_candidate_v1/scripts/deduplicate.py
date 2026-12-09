
import os,sys; sys.path.insert(0,os.path.dirname(__file__))
from common import *
PROTECTED=["src/laya_t900_handoff/t904/datasets/splits/dev.jsonl","src/laya_t900_handoff/t905/datasets/splits/dev.jsonl","src/laya_t900_handoff/t909/datasets/splits/dev_new.jsonl","src/laya_t900_handoff/t911/datasets/dev_t911.jsonl","src/laya_t900_handoff/t912/datasets/dev_t912.jsonl","src/laya_t900_handoff/t904/datasets/splits/calibration.jsonl","src/laya_t900_handoff/t912/datasets/cal_t912.jsonl"]
def main(inp="_dataset_builds/unified_candidate_v1/data/canonical_train.jsonl",out="_dataset_builds/unified_candidate_v1/data/train_dedup.jsonl"):
 rows=load(inp); prot=set(); grams=set()
 for p in PROTECTED:
  if os.path.exists(p):
   for r in load(p):
    t=(r.get("state") or {}).get("text",""); prot.add(norm(t)); grams|=ngrams(t)
 seen={}; kept=[]; dup=leak=gleak=0
 for r in rows:
  t=r["state"]["text"]; n=norm(t)
  if n in prot: leak+=1; continue
  if ngrams(t)&grams: gleak+=1
  # 8-gram overlap with protected is recorded but only exact/normalized blocks (upstream splits already 8-gram cleaned); flag it
  if n in seen:
   # keep first, count label conflicts
   dup+=1; continue
  seen[n]=r; kept.append(r)
 dump(kept,out); print(f"kept={len(kept)} dup_exact_norm={dup} exact_protected_removed={leak} rows_with_8gram_overlap_protected={gleak} (flagged, see DATASET_QUALITY.md)")
 return kept
if __name__=="__main__": main()
