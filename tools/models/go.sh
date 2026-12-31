# How well do models from other companies write Astac? Runs tools/jobs.mjs for
# each of them on a machine at Hugging Face, and stops at a spending limit.
#   image node:22, with HF_TOKEN, MODELS, RUNS, CAP and KEEP set:
#     git clone https://github.com/Lobstack-ai/astac /w/astac && bash /w/astac/tools/models/go.sh
#   MODELS  [{"id":"openai/gpt-oss-120b","by":"coreweave","in":0.03,"out":0.17}], prices for a million tokens
#   KEEP    the private dataset every answer goes in, so each mark can be checked
set -e
cd /w
(apt-get update && apt-get install -y python3-pip) >/dev/null 2>&1
pip install --break-system-packages -q huggingface_hub >/dev/null 2>&1
curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal >/dev/null 2>&1; . $HOME/.cargo/env
(cd astac && git rev-parse --short HEAD && cargo build --release >/dev/null 2>&1)
cp astac/tools/models/*.mjs .
node all.mjs > sum.txt 2>&1 || true
python3 - <<'P'
from huggingface_hub import HfApi
import os,time
a=HfApi(token=os.environ['HF_TOKEN']); r=os.environ['KEEP']
try:
  a.create_repo(r,repo_type='dataset',private=True,exist_ok=True)
  t=time.strftime('%Y%m%d-%H%M')
  for f in ['answers.jsonl','marks.json','sum.txt','failed']:
    if os.path.exists('/w/'+f): a.upload_file(path_or_fileobj='/w/'+f,path_in_repo=t+'/'+f,repo_id=r,repo_type='dataset')
  print('kept',t)
except Exception as e: print('not kept',str(e)[:200])
P
tail -c 3500 sum.txt
