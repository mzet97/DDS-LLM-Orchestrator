
import os,sys,json,hashlib; sys.path.insert(0,os.path.dirname(__file__))
from common import *
ELIGIBLE=[("T904","src/laya_t900_handoff/t904/datasets/splits/train.jsonl"),("T905","src/laya_t900_handoff/t905/datasets/splits/train.jsonl"),("T906","src/laya_t900_handoff/t906/datasets/splits/train.jsonl"),("T907","src/laya_t900_handoff/t907/datasets/splits/train.jsonl"),("T908","src/laya_t900_handoff/t908/datasets/splits/train_t908.jsonl"),("T909","src/laya_t900_handoff/t909/datasets/splits/train.jsonl"),("T910","src/laya_t900_handoff/t909/datasets/splits_t910/train_t910.jsonl"),("T911","src/laya_t900_handoff/t911/datasets/train_t911.jsonl"),("T912","src/laya_t900_handoff/t912/datasets/train_t912.jsonl")]
def canon(r,camp,idx):
 text=(r.get("state") or {}).get("text","").strip()
 gold=r.get("gold") or r.get("expected") or {}
 if not text or not gold: return None
 g={}
 for k in GOLD12:
  if k in gold: g[k]=gold[k]
 # expand aggregated capabilities if present
 if "capabilities" in gold and isinstance(gold["capabilities"],(list,dict)):
  sel=gold["capabilities"] if isinstance(gold["capabilities"],list) else [k for k,v in gold["capabilities"].items() if v]
  for c in CAPS: g[f"cap__{c}"]=c in sel
 if any(k not in g for k in GOLD12): return None
 meta=r.get("_meta") or {}
 return {"state":{"text":text},"questions":questions_q12(),"gold":g,"_meta":{"example_id":"ex-"+sha_text(text)[:16],"source_dataset":camp,"source_campaign":camp,"source_record_id":meta.get("row_id",f"{camp}:{idx}"),"generation_method":meta.get("provenance","campaign_train_split"),"labeling_method":meta.get("tier","campaign_gold"),"label_confidence":meta.get("conf"),"review_status":"not_human_reviewed","split":"train","schema_version":"unified_candidate_v1","content_hash":sha_text(norm(text)),"partition_hint":meta.get("partition_hint"),"lang":meta.get("lang"),"domain":meta.get("domain")}}
def main(out="_dataset_builds/unified_candidate_v1/data/canonical_train.jsonl"):
 rows=[]; skipped=[]
 for camp,p in ELIGIBLE:
  if not os.path.exists(p): skipped.append(p); continue
  for i,r in enumerate(load(p)):
   if (r.get("_meta") or {}).get("partition_hint")=="excluded": continue
   c=canon(r,camp,i)
   if c: rows.append(c)
   else: skipped.append(f"{p}:{i}")
 dump(rows,out); print(len(rows),"canonical;",len(skipped),"skipped"); return rows
if __name__=="__main__": main()
