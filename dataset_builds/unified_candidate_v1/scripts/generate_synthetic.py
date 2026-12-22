
import os,sys,random,json; sys.path.insert(0,os.path.dirname(__file__))
from common import *
DOMAINS_EN=["hospital triage system","bank fraud pipeline","fleet telemetry platform","legacy COBOL billing","kubernetes cluster ops","school enrollment portal","airline booking engine","pharmacy inventory","tax filing service","smart-grid monitoring"]
DOMAINS_PT=["sistema de triagem hospitalar","pipeline antifraude bancario","plataforma de telemetria de frotas","faturamento legado em COBOL","operacoes de cluster kubernetes","portal de matriculas escolar","motor de reservas aereas","estoque farmaceutico","servico de declaracao fiscal","monitoramento de rede eletrica"]
CAP_TASK={"rust_refactor":("break the Rust module into smaller pieces","refatore o modulo Rust em partes menores"),"python_refactor":("refactor the legacy Python service","refatore o servico Python legado"),"unit_testing":("add regression tests for the logic","adicione testes de regressao para a logica"),"security_audit":("audit the code for security vulnerabilities","audite o codigo em busca de vulnerabilidades"),"code_review":("review the proposed changes carefully","revise as mudancas propostas com cuidado"),"research":("research the available approaches and compare evidence","pesquise as abordagens disponiveis e compare evidencias"),"summarization":("summarize the long report into key points","resuma o relatorio longo em pontos-chave"),"translation":("translate the documentation to the other language","traduza a documentacao para o outro idioma")}
QOS_PHRASE={"QI_BALANCED":("with balanced latency and resource use","com equilibrio entre latencia e uso de recursos"),"QI_CRITICAL":("it is deadline and reliability sensitive, missing the window causes real harm","e sensivel a prazo e confiabilidade, perder a janela causa dano real"),"QI_STREAM_LIKE":("show partial results incrementally as they arrive, updating continuously","mostre resultados parciais de forma incremental conforme chegam, atualizando continuamente"),"QI_LOW_COST":("run it as cheap batch work whenever resources are free","execute como trabalho em lote barato quando houver recursos livres"),"QI_FAILOVER":("if the primary execution resources become unavailable it must continue on alternatives","se os recursos primarios ficarem indisponiveis deve continuar em alternativas")}
URG={0:("no deadline is mentioned; whenever it is ready is fine","sem prazo mencionado; quando ficar pronto esta otimo"),1:("please have it ready by Friday this week","por favor deixe pronto ate sexta-feira desta semana"),2:("production is down, this is needed right now","a producao esta fora do ar, isso e necessario agora mesmo")}
def gen(n_target,seed=91213):
 rng=random.Random(seed); rows=[]
 caps_cycle=CAPS*200; rng.shuffle(caps_cycle)
 for i in range(n_target):
  qos=QOS[i%len(QOS)]; cx=[0,1,2,3][i%4]; urg=[0,1,2][i%3]; lang="pt" if i%3==0 else "en"
  di=rng.randrange(10); dom=DOMAINS_PT[di] if lang=="pt" else DOMAINS_EN[di]
  ncap=1+(i%3); caps=[caps_cycle[(i*2+j)%len(caps_cycle)] for j in range(ncap)]
  tasks=[CAP_TASK[c][1 if lang=="pt" else 0] for c in caps]
  nstages={0:1,1:2,2:5,3:8}[cx]
  steps=("; ".join([f"step {k+1}: {tasks[k%len(tasks)]}" for k in range(nstages)])) if lang=="en" else ("; ".join([f"etapa {k+1}: {tasks[k%len(tasks)]}" for k in range(nstages)]))
  planning=nstages>=3
  qp=QOS_PHRASE[qos][1 if lang=="pt" else 0]; up=URG[urg][1 if lang=="pt" else 0]
  intro=(f"For the {dom}, " if lang=="en" else f"Para o {dom}, ")
  text=f"{intro}{' and '.join(tasks)}. Work plan: {steps}. Delivery: {qp}. Timing: {up}."
  gold={"qos_profile":qos,"needs_planning":planning,"complexity":cx,"urgency":urg}
  for c in CAPS: gold[f"cap__{c}"]=c in caps
  rows.append({"state":{"text":text},"questions":questions_q12(),"gold":gold,"_meta":{"example_id":"syn-"+sha_text(text)[:16],"source_dataset":"synthetic_by_construction_v1","source_campaign":"candidate_v1","generation_method":"deterministic_by_construction+template_diversification","labeling_method":"by_construction","label_confidence":1.0,"review_status":"not_human_reviewed","split":"train","schema_version":"unified_candidate_v1","content_hash":sha_text(norm(text)),"lang":lang,"domain":dom,"justification":f"qos={qos} from delivery spec; complexity={cx} from {nstages} stages; urgency={urg} from deadline phrase; caps={caps} from explicit tasks"}})
 return rows
def main(out="_dataset_builds/unified_candidate_v1/data/synthetic_raw.jsonl",n=4500):
 rows=gen(n); dump(rows,out); print(len(rows),"synthetic ->",out); return rows
if __name__=="__main__": main()
