
import os,sys; sys.path.insert(0,os.path.dirname(__file__))
from common import *
def main(inp="_dataset_builds/unified_candidate_v1/data/train_unified.jsonl",out="_dataset_builds/unified_candidate_v1/data/train_qwen.jsonl"):
 rows=[{"state":r["state"],"questions":questions_q12(),"gold":r["gold"],"_meta":r["_meta"]} for r in load(inp)]
 dump(rows,out); print(len(rows),"->",out)
if __name__=="__main__": main()
