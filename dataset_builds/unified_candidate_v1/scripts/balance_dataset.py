
import os,sys,collections,json; sys.path.insert(0,os.path.dirname(__file__))
from common import *
def census(rows):
 c={"qos":collections.Counter(),"complexity":collections.Counter(),"urgency":collections.Counter(),"planning":collections.Counter(),"caps":{}}
 for r in rows:
  g=r["gold"]; c["qos"][g["qos_profile"]]+=1; c["complexity"][g["complexity"]]+=1; c["urgency"][g["urgency"]]+=1; c["planning"][g["needs_planning"]]+=1
 for cap in CAPS: c["caps"][cap]=sum(1 for r in rows if r["gold"][f"cap__{cap}"])
 return {k:(dict(v) if isinstance(v,collections.Counter) else v) for k,v in c.items()}
def main(real="_dataset_builds/unified_candidate_v1/data/train_dedup.jsonl",syn="_dataset_builds/unified_candidate_v1/data/train_synthetic.jsonl",out="_dataset_builds/unified_candidate_v1/data/train_unified.jsonl"):
 a=load(real); b=load(syn); before=census(a)
 rows=[]; seen=set(); dropped=0
 for r in a+b:
  n=norm(r["state"]["text"])
  if n in seen: dropped+=1; continue
  seen.add(n); rows.append(r)
 after=census(rows); print(f"final dedup dropped={dropped}")
 weights={}
 for k in ["qos","complexity","urgency"]:
  tot=sum(after[k].values()); weights[k]={kk:round(tot/(len(after[k])*max(1,v)),4) for kk,v in after[k].items()}
 dump(rows,out); json.dump({"before":before,"after":after,"class_weights_recommended":weights,"strategy":"preserve all real + synthetic fill by construction (no mechanical duplication, no discarding real); use class weights for residual imbalance"},open("_dataset_builds/unified_candidate_v1/data/balance_report.json","w"),indent=1)
 print(json.dumps(after,indent=1)); return rows
if __name__=="__main__": main()
