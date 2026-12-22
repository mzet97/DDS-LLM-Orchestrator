
import json,hashlib,re,unicodedata,os
QOS=["QI_BALANCED","QI_CRITICAL","QI_STREAM_LIKE","QI_LOW_COST","QI_FAILOVER"]
CAPS=["rust_refactor","python_refactor","unit_testing","security_audit","code_review","research","summarization","translation"]
GOLD12=["qos_profile","needs_planning","complexity","urgency"]+[f"cap__{c}" for c in CAPS]
def sha_file(p):
 h=hashlib.sha256()
 with open(p,"rb") as f:
  for c in iter(lambda:f.read(1<<20),b""): h.update(c)
 return h.hexdigest()
def sha_text(t): return hashlib.sha256(t.encode()).hexdigest()
def norm(t): return re.sub(r"\s+"," ",unicodedata.normalize("NFKD",t.lower()).encode("ascii","ignore").decode()).strip()
def ngrams(t,n=8):
 w=norm(t).split(); return {" ".join(w[i:i+n]) for i in range(max(0,len(w)-n+1))}
def load(p):
 return [json.loads(l) for l in open(p,encoding="utf-8") if l.strip()]
def dump(rows,p):
 with open(p,"w",encoding="utf-8") as f:
  for r in rows: f.write(json.dumps(r,ensure_ascii=False)+"\n")
def questions_q12():
 q={"qos_profile":{"type":"choice","instructions":"Which QoS objective best fits this workload?","criteria":{"QI_BALANCED":"balanced latency and resource use","QI_CRITICAL":"deadline and reliability-sensitive work","QI_STREAM_LIKE":"interactive incremental streaming","QI_LOW_COST":"resource-efficient batch work","QI_FAILOVER":"resilience when execution resources are unavailable"}},"needs_planning":{"type":"noul","instructions":"Does the request require multiple dependent tasks?"},"complexity":{"type":"score","instructions":"How complex is the task?","criteria":["simple","moderate","complex","very_complex"]},"urgency":{"type":"score","instructions":"How urgent is the task?","criteria":["low","normal","high"]}}
 for c in CAPS: q[f"cap__{c}"]={"type":"noul","instructions":f"Does this request require the capability '{c}'?"}
 return q
def questions_laya():
 q=questions_q12(); caps={"type":"noul","instructions":"Which capabilities does this request require? One independent question per capability.","items":CAPS}
 return {"qos_profile":q["qos_profile"],"needs_planning":q["needs_planning"],"capabilities":caps,"complexity":q["complexity"],"urgency":q["urgency"]}
