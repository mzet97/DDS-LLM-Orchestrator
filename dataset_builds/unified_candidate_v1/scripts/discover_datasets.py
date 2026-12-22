
import os,json,sys; sys.path.insert(0,os.path.dirname(__file__))
from common import sha_file
ROOTS=["src/laya_t900_handoff","src/rust/specs/912-dose-capabilities","campaign_data","benchmarks"]
def main(out="_dataset_builds/unified_candidate_v1/data/discovered.json"):
 rows=[]
 for r in ROOTS:
  for dp,_,fs in os.walk(r):
   for f in fs:
    if f.endswith((".jsonl",".tsv",".csv",".parquet")):
     p=os.path.join(dp,f); kind="train" if "train" in f else "dev" if "dev" in f else "cal" if "cal" in f else "sealed" if "sealed" in f else "other"
     rows.append({"path":p,"bytes":os.path.getsize(p),"kind":kind,"sha256":sha_file(p) if os.path.getsize(p)<30_000_000 else None})
 json.dump(rows,open(out,"w"),indent=1); print(len(rows),"files ->",out)
if __name__=="__main__": main()
