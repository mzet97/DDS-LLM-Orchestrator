
import os,sys; sys.path.insert(0,os.path.dirname(__file__))
from common import *
def main(inp="_dataset_builds/unified_candidate_v1/data/train_unified.jsonl",out="_dataset_builds/unified_candidate_v1/data/train_laya.jsonl"):
 rows=[]
 for r in load(inp):
  rows.append({"state":r["state"],"questions":questions_laya(),"expected":r["gold"],"_meta":r["_meta"]})
 dump(rows,out); print(len(rows),"->",out)
if __name__=="__main__": main()
