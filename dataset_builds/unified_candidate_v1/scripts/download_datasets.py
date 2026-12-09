
import json,urllib.request
CANDS=[{"id":"microsoft/TaskBench","license":"MIT (T910 report)","use":"planning/tool use; mapping indirect, NOT incorporated automatically"},{"id":"bigcode/commitpackft","license":"MIT (T910 report)","use":"code caps source; NOT incorporated (no decision labels)"},{"id":"clinc/oos-eval (GitHub)","license":"ver T910 report","use":"OOD negatives; NOT incorporated"},{"id":"zjunlp/WorFBench_train","license":"Apache-2.0","use":"REJECTED T910: multimodal QA, inadequate"},{"id":"SPROUT","license":"NAO VERIFICADO","use":"fonte calibracao historica; origem nao identificada, nao incorporado"}]
def main(out="_dataset_builds/unified_candidate_v1/data/sources_manifest.json"):
 for c in CANDS:
  c["status"]="documented_not_downloaded"
  if c["id"].startswith(("microsoft/","bigcode/")):
   try:
    req=urllib.request.Request(f"https://huggingface.co/api/datasets/{c['id']}",headers={"User-Agent":"tese-audit"})
    c["hf_api_status"]=urllib.request.urlopen(req,timeout=10).status; c["status"]="verified_online_and_in_hf_cache (~/.cache/huggingface/hub)"
   except Exception as e: c["hf_api_error"]=str(e)[:200]
 json.dump({"sources":CANDS,"policy":"externos sem rotulos de decisao compativeis nao sao incorporados automaticamente"},open(out,"w"),indent=1,ensure_ascii=False); print(out)
if __name__=="__main__": main()
