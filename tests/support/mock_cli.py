#!/usr/bin/python3 -I
"""Isolated codebuddy print protocol fixture. Never call an installed agent."""
import json, os, pathlib, sys, time
base = pathlib.Path(__file__).parent
mode = (base/'mode').read_text()
args = sys.argv[1:]
kind=pathlib.Path(__file__).name
if kind in ('claude','codebuddy'):
    assert '-p' in args and '--no-session-persistence' in args and '--strict-mcp-config' in args
    stream = kind=='codebuddy' and mode!='legacy'
    assert ('--include-partial-messages' in args)==stream
    assert ('--verbose' in args)==stream
    for flag, val in [('--tools',''),('--output-format','stream-json' if stream else 'json'),('--max-turns','1'),('--setting-sources','project')]:
        assert args[args.index(flag)+1] == val
    assert json.loads(args[args.index('--settings')+1])['disableAllHooks']
    assert os.environ["CODEBUDDY_DISABLE_AUTO_MEMORY"] == os.environ["CODEBUDDY_DISABLE_PARENT_MEMORY"] == "1"
    assert os.environ["DISABLE_TELEMETRY"] == "1"
    assert not os.listdir('.') and 'FORGE_HOME' not in os.environ
    if kind == 'claude':
        assert '--disable-slash-commands' in args
elif kind=='gemini':
    assert args[args.index('--extensions')+1]=='none'
    assert args[args.index('--allowed-mcp-server-names')+1]=='forge-no-mcp'
    assert 'decision = "deny"' in pathlib.Path(args[args.index('--policy')+1]).read_text()
    assert os.environ['NO_BROWSER']=='true' and 'GEMINI_CLI_TRUST_WORKSPACE' not in os.environ
    assert not json.loads(pathlib.Path('.gemini/settings.json').read_text())['hooksConfig']['enabled']
elif kind=='dsh':
    assert args[:3]==['--profile','headless','--patch']
    patch=pathlib.Path(args[3]).read_text()
    for tool in ['tool-fs','tool-bash','mcp-resources','session-persistence-jsonl']:
        assert '- id: '+tool+'\n  disabled: true' in patch
    assert args[4:]==['--permission-mode','read-only','--approval-policy','never','-']
else:
    sys.exit(1)
prompt = sys.stdin.read()
assert all(x not in str(args) for x in ('细纲','稿件','PRIVATE','task='))
rule, raw = prompt.split('\n',1)
data = json.loads(raw)
header, ctx = data['header'],data['context']
assert not {'previous','materials','lore','plan','workspace','task'} & set(ctx)
assert all(x not in raw for x in ('VISIBLE','PRIVATE','ARCHIVED','workspace','/library'))
stage = header['stage']
with open(base/'calls','a') as log:
    log.write(stage+'\n')
if kind=='codebuddy' and stream:
    if mode=='unsupported':
        sys.exit("unknown option --include-partial-messages")
    def emit(**kw):
        print(json.dumps(kw, ensure_ascii=False),flush=True)
    emit(type='system',subtype='init')
    emit(type='stream_event',event=dict(type='message_start'))
    emit(type='stream_event',event=dict(type='content_block_delta',delta=dict(type='thinking_delta',thinking='HIDDEN_REASONING')))
    if stage=='draft':
        body='鲸'*34000 if mode=='huge' else '纸鲸预览'
        data=json.dumps(dict(header=header,body=body),ensure_ascii=False)
        for i,part in enumerate([data[:-3],data[-3:],data[-3:]]):
            event=dict(type='content_block_delta',delta=dict(type='text_delta',text=part))
            raw=(json.dumps(dict(type='stream_event',event=event,uuid=str(min(i,1))),ensure_ascii=False)+'\n').encode()
            sys.stdout.buffer.write(raw[:raw.index(body[0].encode())+1] if i==0 else raw)
            sys.stdout.buffer.flush()
            if i==0:
                sys.stdout.buffer.write(raw[raw.index(body[0].encode())+1:])
                sys.stdout.buffer.flush()
        if mode in ('hold','huge','long'):
            for _ in range(250):
                if (base/'resume').exists(): break
                time.sleep(.02)
        if mode=='missing': sys.exit(0)
        if mode=='truncated':
            print('{"type":"result",')
            sys.exit(0)
        if mode=='failed':
            emit(type='result',subtype='error',is_error=True,result='HIDDEN_REASONING')
            sys.exit(0)
if mode == 'wait':
    time.sleep(25)
if mode == 'auth':
    sys.exit('Authentication required TOKEN-MUST-NOT-LEAK')
if mode == 'invalid':
    print('INVALID-PRIVATE')
    sys.exit(0)
if mode == 'wrong':
    header['chapter'] += 1
if mode == 'wrong_id' and stage == 'post':
    header['proposal'] += 1
reply = {'header':header}
if 'revision' in ctx:
    rev = ctx['revision']
    assert header['source'] == rev['source']
    assert rev['original'] == '待修候选' and rev['reports'][0]['issues'][0]['suggestion'] == '改成夜晚'
    if stage == 'draft':
        assert '修订' in rule
    if stage == 'post':
        assert ctx['candidate'] == '修订后新稿' and header['proposal'] != header['source']
if stage == 'draft':
    assert 'pre' in ctx
    reply['body'] = '雨'*34000 if mode=='huge' else '修订后新稿' if 'revision' in ctx else '待修候选'
else:
    issues = []
    if mode == stage or (mode in ('once','long','bad_source','bad_utf8','cut_utf8','split_utf8') and stage=='post' and 'revision' not in ctx):
        issues.append(dict(level='block',reason='时序',evidence='前文',suggestion='改成夜晚',quote='清晨'))
    if mode=='long' and issues:
        issues[0]['evidence']='时序与上一段的傍晚发生冲突。'*90
    reply['report'] = dict(summary='隔离报告',issues=issues)
if mode=='bad_source' and 'revision' in ctx:
    header['source']+=1
if mode in ('bad_utf8','cut_utf8','split_utf8') and stage=='draft' and 'revision' in ctx:
    terminal=json.dumps(dict(type='result',subtype='success',is_error=False,result=json.dumps(reply,ensure_ascii=False)),ensure_ascii=False).encode()
    idx=terminal.index('修'.encode())+1
    sys.stdout.buffer.write(terminal[:idx])
    sys.stdout.buffer.flush()
    time.sleep(.04)
    if mode=='split_utf8': sys.stdout.buffer.write(terminal[idx:])
    if mode=='bad_utf8': sys.stdout.buffer.write(bytes([255])+terminal[idx:])
    sys.exit(0)
if kind=='gemini':
    print(json.dumps(dict(response=json.dumps(reply))))
elif kind=='dsh':
    print(json.dumps(reply))
else:
    print(json.dumps(dict(type='result',subtype='success',is_error=False,result=json.dumps(reply))))

if mode=='badexit' and stage=='draft': sys.exit(7)
if mode=='duplicate' and stage=='draft':
    print(json.dumps(dict(type='result',subtype='success',is_error=False,result=json.dumps(reply))))
