
import os,sys,re; sys.path.insert(0,os.path.dirname(__file__))
from common import *
def verify(r):
 t=r["state"]["text"].lower(); g=r["gold"]; reasons=[]
 # independent cue checker (different surface than generator params)
 if "production is down" in t or "producao esta fora" in t:
  if g["urgency"]!=2: reasons.append("urgency!=2 despite outage cue")
 if "by friday" in t or "ate sexta" in t:
  if g["urgency"]!=1: reasons.append("urgency!=1 despite friday cue")
 if "incrementally" in t or "incremental" in t:
  if g["qos_profile"]!="QI_STREAM_LIKE": reasons.append("stream cue but qos!=STREAM")
 steps=t.count("step ") + t.count("etapa ")
 if steps>=7 and g["complexity"]!=3: reasons.append("many steps but complexity!=3")
 if steps==1 and g["complexity"] not in (0,1): reasons.append("single step but complexity high")
 return reasons
def main(inp="_dataset_builds/unified_candidate_v1/data/synthetic_raw.jsonl",acc="_dataset_builds/unified_candidate_v1/data/train_synthetic.jsonl",rej="_dataset_builds/unified_candidate_v1/data/train_rejected.jsonl",rev="_dataset_builds/unified_candidate_v1/data/train_review_queue.jsonl"):
 a=[]; rj=[]; rv=[]
 for r in load(inp):
  reasons=verify(r)
  if reasons: r["_meta"]["reject_reasons"]=reasons; rj.append(r)
  elif "whenever it is ready" in r["state"]["text"] and r["gold"]["urgency"]==2: r["_meta"]["review_reason"]="ambiguous urgency"; rv.append(r)
  else: a.append(r)
 dump(a,acc); dump(rj,rej); dump(rv,rev); print(f"accepted={len(a)} rejected={len(rj)} review={len(rv)}"); return a,rj,rv
if __name__=="__main__": main()
