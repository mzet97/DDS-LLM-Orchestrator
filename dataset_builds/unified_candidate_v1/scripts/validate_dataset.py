
import os,sys,collections; sys.path.insert(0,os.path.dirname(__file__))
from common import *
def check(p,is_qwen=True):
 rows=load(p); errs=[]
 for i,r in enumerate(rows):
  g=r.get("gold") or r.get("expected") or {}
  missing=[k for k in GOLD12 if k not in g]
  if missing: errs.append(f"{p}:{i} missing {missing}")
  if g.get("qos_profile") not in QOS: errs.append(f"{p}:{i} bad qos {g.get('qos_profile')}")
  if g.get("complexity") not in (0,1,2,3): errs.append(f"{p}:{i} bad complexity")
  if g.get("urgency") not in (0,1,2): errs.append(f"{p}:{i} bad urgency")
 texts=[norm(r["state"]["text"]) for r in rows]
 if len(texts)!=len(set(texts)): errs.append(f"{p}: duplicate normalized texts")
 return rows,errs
def main():
 errs=[]; stats={}
 for p in ["_dataset_builds/unified_candidate_v1/data/train_qwen.jsonl","_dataset_builds/unified_candidate_v1/data/train_laya.jsonl","_dataset_builds/unified_candidate_v1/data/train_unified.jsonl"]:
  rows,e=check(p); errs+=e; stats[p]=len(rows)
  # supervision per question must be 100%
  for k in GOLD12:
   n=sum(1 for r in rows if k in (r.get("gold") or r.get("expected") or {}))
   if n!=len(rows): errs.append(f"{p}: question {k} supervised {n}/{len(rows)}")
 print(stats); print("ERRORS:",errs[:20] if errs else "none")
 if errs: raise SystemExit(1)
if __name__=="__main__": main()
