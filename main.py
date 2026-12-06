from __future__ import annotations
import json, random, sqlite3, time
from pathlib import Path
import requests
ROOT=Path(__file__).resolve().parent
CONFIG=ROOT/'config.json'; DB=ROOT/'practice.db'
SYSTEM=ROOT/'system_prompt.txt'; USER=ROOT/'user_prompt.txt'
SYMBOLS=[(',', 'comma'),('.', 'period'),('?', 'question mark'),('!', 'exclamation point'),(';','semicolon'),(':','colon'),("'",'apostrophe'),('"','quotation mark'),('(', 'left parenthesis'),(')', 'right parenthesis'),('[','left bracket'),(']','right bracket'),('{','left brace'),('}','right brace'),('<','less-than sign'),('>','greater-than sign'),('_','underscore'),('-','hyphen'),('–','en dash'),('—','em dash'),('=','equals sign'),('+','plus sign'),('\','backslash'),('|','vertical bar'),('/','slash'),('*','asterisk'),('&','ampersand'),('@','at sign'),('#','number sign'),('$','dollar sign'),('%','percent sign'),('^','caret'),('~','tilde'),(chr(96),'backtick')]
DEFAULT={'base_url':'https://api.openai.com/v1','api_key':'YOUR_API_KEY','model':'gpt-4o-mini','temperature':0,'timeout_seconds':30,'history_limit':10,'recent_exclusion':10,'forgetting_half_life_days':14,'unseen_prior':3,'mastery_range':[0,10]}
def setup():
 if not CONFIG.exists(): CONFIG.write_text(json.dumps(DEFAULT,indent=2),encoding='utf-8')
 if not SYSTEM.exists(): SYSTEM.write_text('你是英语标点符号名称判定器。严格依据符号判断英文名称，忽略大小写和首尾空格，接受明确等价名称。只输出 JSON：{"correct":true/false,"feedback":"简短说明"}。',encoding='utf-8')
 if not USER.exists(): USER.write_text('判定用户输入名称是否匹配。符号：{symbol}
标准名称：{canonical_name}
用户回答：{answer}
只返回 system prompt 指定 JSON。',encoding='utf-8')
 with sqlite3.connect(DB) as db:
  db.execute('CREATE TABLE IF NOT EXISTS attempts(id INTEGER PRIMARY KEY,symbol TEXT,answer TEXT,correct INTEGER,ts REAL)')
  db.execute('CREATE TABLE IF NOT EXISTS mastery(symbol TEXT PRIMARY KEY,value REAL NOT NULL DEFAULT 0)')
def cfg(): return json.loads(CONFIG.read_text(encoding='utf-8'))
def select_symbol():
 c=cfg(); now=time.time(); half=max(float(c.get('forgetting_half_life_days',14)),.01); prior=max(float(c.get('unseen_prior',3)),0); weights={}
 with sqlite3.connect(DB) as db:
  recent=[r[0] for r in db.execute('SELECT symbol FROM attempts ORDER BY ts DESC LIMIT 10')]
  for s,_ in SYMBOLS:
   rows=db.execute('SELECT correct,ts FROM attempts WHERE symbol=? ORDER BY ts DESC LIMIT 10',(s,)).fetchall(); evidence=0.; err=0.
   for ok,ts in rows:
    w=2**(-max(0,now-ts)/86400/half); evidence+=w; err+=w*(1-ok)
   missing=10-len(rows); denom=evidence+missing*prior; p=(err+missing*prior)/denom if denom else .5
   m=db.execute('SELECT value FROM mastery WHERE symbol=?',(s,)).fetchone(); mastery=m[0] if m else 0
   weights[s]=max(.02,p)*2**(-mastery/3)
 for s in recent: weights[s]=0
 if not any(weights.values()): weights={s:1 for s,_ in SYMBOLS}
 return random.choices([s for s,_ in SYMBOLS],weights=[weights[s] for s,_ in SYMBOLS])[0]
def judge(s,answer):
 c=cfg(); canonical=dict(SYMBOLS)[s]
 user=USER.read_text(encoding='utf-8').format(symbol=s,canonical_name=canonical,answer=answer)
 payload={'model':c['model'],'temperature':c.get('temperature',0),'messages':[{'role':'system','content':SYSTEM.read_text(encoding='utf-8')},{'role':'user','content':user}],'response_format':{'type':'json_object'}}
 r=requests.post(c['base_url'].rstrip('/')+'/chat/completions',headers={'Authorization':'Bearer '+c['api_key']},json=payload,timeout=c.get('timeout_seconds',30)); r.raise_for_status()
 return json.loads(r.json()['choices'][0]['message']['content'])
def main():
 setup(); print('符号名称专项练习；输入 q 退出。')
 while True:
  s=select_symbol(); canonical=dict(SYMBOLS)[s]; print('\n符号： '+s); answer=input('英文名称：').strip()
  if answer.lower() in ('q','quit','exit'): break
  try:
   result=judge(s,answer); ok=bool(result.get('correct'))
   with sqlite3.connect(DB) as db: db.execute('INSERT INTO attempts(symbol,answer,correct,ts) VALUES(?,?,?,?)',(s,answer,int(ok),time.time()))
   print(('✓ 正确' if ok else '✗ 不匹配')+' — '+str(result.get('feedback',''))+'（标准答案：'+canonical+'）')
  except Exception as e: print('AI 判定失败，未记录本题：'+str(e)); continue
  with sqlite3.connect(DB) as db: row=db.execute('SELECT value FROM mastery WHERE symbol=?',(s,)).fetchone(); old=row[0] if row else 0
  raw=input(f'掌握度 0-10（越高越少出现，回车保持 {old:g}）：').strip()
  if raw:
   value=max(0,min(10,float(raw)))
   with sqlite3.connect(DB) as db: db.execute('INSERT INTO mastery(symbol,value) VALUES(?,?) ON CONFLICT(symbol) DO UPDATE SET value=excluded.value',(s,value))
if __name__=='__main__': main()
