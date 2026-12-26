
import json, os, sys
models = {'thread-existing': 'saved-model'}
efforts = {'thread-existing': 'low'}
archived = set()
deleted = set()
active_turns = {}
if os.path.exists('subagents'):
    for child in ('thread-worker', 'thread-unindexed'):
        models[child] = 'worker-model'
        efforts[child] = 'low'
        active_turns[child] = {'id': 'turn-' + child, 'status': 'inProgress'}
for raw in sys.stdin:
    request = json.loads(raw)
    method = request.get('method')
    request_id = request.get('id')
    params = request.get('params', {})
    if method is None and request_id == 'server-approval-1':
        print(json.dumps({'method': 'test/approvalResolved', 'params': {'decision': request['result']['decision']}}), flush=True)
        continue
    if method is None and request_id in [41, '41']:
        print(json.dumps({'method': 'test/questionResolved', 'params': request}), flush=True)
        continue
    if request_id is None:
        continue
    if method == 'initialize':
        assert params['capabilities']['experimentalApi'] is True
        version = '0.142.0' if os.path.exists('old-codex') else ('0.148.0' if os.path.exists('checkpoint-codex') else '0.143.0')
        result = {'userAgent': 'caelum/' + version + ' (test)'}
    elif method == 'account/rateLimits/read':
        result = {'rateLimits': {'primary': {'usedPercent': 35, 'windowDurationMins': 300, 'resetsAt': 1800000000}}}
    elif method == 'thread/list':
        present = ('thread-existing' in archived) == params['archived'] and 'thread-existing' not in deleted
        result = {'data': [{'id': 'thread-existing', 'name': 'Existing', 'preview': 'Earlier work', 'updatedAt': 123, 'status': {'type': 'active' if os.path.exists('active-thread') else 'idle'}}] if present else [], 'nextCursor': None}
        if 'thread-worker' in models and 'subAgentThreadSpawn' in params['sourceKinds']:
            assert params['cwd'] == os.getcwd()
            result['data'].append({'id': 'thread-worker', 'parentThreadId': 'thread-existing',
                                   'cwd': os.getcwd(), 'status': {'type': 'active' if 'thread-worker' in active_turns else 'idle'}})
            result['data'].append({'id': 'foreign-thread', 'parentThreadId': 'thread-existing', 'cwd': os.path.dirname(os.getcwd())})
    elif method == 'thread/read':
        result = {'thread': {'id': params['threadId'], 'cwd': os.path.dirname(os.getcwd()) if params['threadId'] == 'foreign-thread' else os.getcwd(), 'gitInfo': {'branch': 'feature/sidebar'}, 'status': {'type': 'active' if os.path.exists('active-thread') else 'idle'}}}
        if params['threadId'] in ('thread-unindexed', 'foreign-thread', 'wrong-id'):
            result['thread']['source'] = {'subAgent': {'thread_spawn': {'parent_thread_id': 'thread-existing'}}}
        if params['threadId'] == 'wrong-id':
            result['thread']['id'] = 'thread-worker'
    elif method == 'thread/fork':
        boundary = 'beforeTurnId' if os.path.exists('checkpoint-codex') else 'lastTurnId'
        assert params == {'threadId':'thread-existing',boundary:'turn-a','excludeTurns':True,'cwd':os.getcwd()}
        with open('fork-request', 'w') as f: f.write(params[boundary])
        result = {'thread': {'id':'thread-child','forkedFromId':'thread-existing','cwd':os.getcwd()}, 'model':'saved-model'}
    elif method == 'thread/name/set':
        assert params == {'threadId':'thread-existing','name':'Named café'}
        result = {}
    elif method == 'thread/revert':
        assert params == {'threadId':'thread-existing','beforeTurnId':'turn-a'}
        result = {'thread': {'id':params['threadId'],'cwd':os.getcwd(),'turns':[]}}
    elif method in ['thread/archive', 'thread/unarchive']:
        if os.path.exists('archive-error'):
            print(json.dumps({'id': request_id, 'error': {'code': -32000, 'message': 'archive unavailable'}}), flush=True)
            continue
        if method == 'thread/archive': archived.add(params['threadId'])
        else: archived.discard(params['threadId'])
        result = {}
    elif method == 'thread/delete':
        if os.path.exists('delete-error'):
            print(json.dumps({'id': request_id, 'error': {'code': -32000, 'message': 'delete unavailable'}}), flush=True)
            continue
        deleted.add(params['threadId'])
        result = {}
    elif method == 'thread/start':
        if os.path.exists('record-start'):
            with open('start-request.json', 'w') as start_req:
                json.dump(params, start_req)
        else:
            assert params['approvalPolicy'] == 'untrusted' and params['sandbox'] == 'workspace-write'
        models['thread-new'] = params.get('model') or 'default-model'
        efforts['thread-new'] = 'medium'
        result = {'thread': {'id': 'thread-new', 'preview': '', 'name': None}, 'model': models['thread-new'], 'reasoningEffort': efforts['thread-new']}
    elif method == 'thread/resume':
        result = {'thread': {'id': params['threadId'], 'name': 'Resumed', 'preview': 'History'}, 'model': models[params['threadId']], 'reasoningEffort': efforts[params['threadId']]}
    elif method == 'model/list':
        result = {'data': [
            {'model': 'test-model', 'displayName': 'Test model', 'isDefault': True,
             'contextWindow': 200000, 'maxContextTokens': 400000, 'defaultReasoningEffort': 'medium',
             'supportedReasoningEfforts': [{'reasoningEffort': level} for level in ('low', 'medium', 'high')]},
            {'model': 'snake', 'displayName': 'Snake', 'context_window': 64000},
            {'model': 'max', 'displayName': 'Max', 'contextWindow': None, 'maxContextTokens': 128000},
            {'model': 'invalid', 'displayName': 'Invalid', 'contextWindow': 0, 'context_window': '1', 'maxContextTokens': -1},
            {'model': 'missing', 'displayName': 'Missing'},
            {'model': 'configured-model', 'displayName': 'Configured model'},
        ], 'nextCursor': None}
    elif method == 'config/read':
        assert params['cwd'] == os.getcwd()
        result = {'config': {'model': 'configured-model', 'model_context_window': 96000}}
    elif method == 'thread/turns/list':
        assert params['itemsView'] in ('full', 'notLoaded') and params['sortDirection'] == 'desc'
        if params['limit'] == 1 and params['itemsView'] == 'notLoaded':
            turn = active_turns.get(params['threadId'], {'id': 'turn-1', 'status': 'completed'})
            if turn['id'] == 'turn-starting':
                print(json.dumps({'id': request_id, 'error': {'code': -32601, 'message': 'list_turns is not supported yet'}}), flush=True)
                continue
            result = {'data': [turn]}
        elif params['threadId'] in ('thread-worker', 'thread-unindexed'):
            result = {'data': [dict(active_turns[params['threadId']], items=[{'id': 'answer', 'type': 'agentMessage', 'text': 'From the child'}])], 'nextCursor': None}
        elif params['limit'] == 1:
            if os.path.exists('missing-details'):
                print(json.dumps({'id': request_id, 'error': {'code': -32000, 'message': 'no history yet'}}), flush=True)
                continue
            result = {'data': [{'id': 'latest', 'items': [
                {'type': 'fileChange', 'status': 'completed', 'changes': [
                    {'kind': {'type': 'update'}, 'diff': '--- a/file\n+++ b/file\n@@ -1 +1,2 @@\n-old\n+new\n+extra\n'},
                    {'kind': {'type': 'add'}, 'diff': 'first\nsecond\n'}]},
                {'type': 'fileChange', 'status': 'failed', 'changes': [{'kind': {'type': 'add'}, 'diff': 'not applied'}]}]}], 'nextCursor': 'older'}
        elif params.get('cursor'):
            assert params['cursor'] == 'older-cursor'
            result = {'data': [{'id': 'turn-old', 'items': [{'id': 'old-user', 'type': 'userMessage', 'content': [{'type': 'text', 'text': 'Oldest'}]}]}], 'nextCursor': None}
        else:
            assert params['limit'] == 30
            result = {'data': [{'id': 'turn-b', 'items': [{'id': 'cmd', 'type': 'commandExecution', 'command': 'git status', 'aggregatedOutput': 'clean', 'status': 'completed'}]}, {'id': 'turn-a', 'items': []}], 'nextCursor': 'older-cursor'}
    elif method == 'turn/start':
        with open('turn-request.json', 'w') as request:
            json.dump(params, request)
        prompt = params['input'][0]['text']
        if prompt == 'rpc-error':
            print(json.dumps({'id': request_id, 'error': {'code': -32000, 'message': 'fake request error'}}), flush=True)
            continue
        if params.get('model'):
            models[params['threadId']] = params['model']
        if params.get('effort'):
            efforts[params['threadId']] = params['effort']
        if prompt in ('stop-before-history', 'stay-active'):
            turn = {'id': 'turn-starting' if prompt == 'stop-before-history' else 'turn-active', 'status': 'inProgress'}
            active_turns[params['threadId']] = turn
            if prompt == 'stay-active':
                print(json.dumps({'method': 'turn/started', 'params': {'threadId': params['threadId'], 'turn': turn}}), flush=True)
            print(json.dumps({'id': request_id, 'result': {'turn': turn}}), flush=True)
            continue
        if prompt == 'request-approval':
            print(json.dumps({'id': 'server-approval-1', 'method': 'item/commandExecution/requestApproval', 'params': {'threadId': params['threadId'], 'turnId': 'turn-approval', 'itemId': 'command-1', 'command': ['git', 'status'], 'cwd': '/project', 'availableDecisions': ['accept', 'decline']}}), flush=True)
        if prompt == 'request-question':
            for question_id in [41, '41']:
                print(json.dumps({'id': question_id, 'method': 'item/tool/requestUserInput', 'params': {'threadId': params['threadId'], 'turnId': 'turn-question', 'itemId': 'question-tool', 'questions': [
                    {'id': 'choice', 'header': 'Approach', 'question': 'Which approach?', 'options': [{'label': 'Small', 'description': 'Focused change'}, {'label': 'Large', 'description': 'Full rewrite'}]},
                    {'id': 'detail', 'header': 'Detail', 'question': 'Any details?', 'isOther': True, 'isSecret': True, 'options': None}
                ]}}), flush=True)
            turn = {'id': 'turn-question', 'status': 'inProgress'}
            active_turns[params['threadId']] = turn
            print(json.dumps({'id': request_id, 'result': {'turn': turn}}), flush=True)
            continue
        active_turns.pop(params['threadId'], None)
        if prompt == 'resolve-question':
            for question_id in [41, '41']:
                print(json.dumps({'method': 'serverRequest/resolved', 'params': {'threadId': params['threadId'], 'requestId': question_id}}), flush=True)
        print(json.dumps({'method': 'turn/started', 'params': {'turn': {'id': 'turn-1'}}}), flush=True)
        print(json.dumps({'method': 'item/agentMessage/delta', 'params': {'threadId': params['threadId'], 'itemId': 'item-1', 'delta': 'Hello from Codex'}}), flush=True)
        print(json.dumps({'method': 'turn/completed', 'params': {'turn': {'id': 'turn-1', 'status': 'completed'}}}), flush=True)
        result = {'turn': {'id': 'turn-1', 'status': 'inProgress'}}
    elif method == 'turn/steer':
        turn = active_turns.get(params['threadId'])
        if not turn or params.get('expectedTurnId') != turn['id']:
            print(json.dumps({'id': request_id, 'error': {'code': -32602, 'message': 'Active turn changed'}}), flush=True)
            continue
        with open('steer-request.json', 'w') as request:
            json.dump(params, request)
        item = {'type': 'userMessage', 'id': 'steered', 'content': params['input']}
        print(json.dumps({'method': 'item/completed', 'params': {'threadId': params['threadId'], 'turnId': turn['id'], 'item': item}}), flush=True)
        result = {'turnId': turn['id']}
    elif method == 'turn/interrupt':
        turn = active_turns.get(params['threadId'])
        expected = '' if turn and turn['id'] == 'turn-starting' else turn and turn['id']
        if turn is None or expected != params.get('turnId'):
            print(json.dumps({'id': request_id, 'error': {'code': -32602, 'message': 'Expected the active turn ID'}}), flush=True)
            continue
        del active_turns[params['threadId']]
        if params['threadId'] in ('thread-worker', 'thread-unindexed'):
            turn['status'] = 'interrupted'
            print(json.dumps({'method': 'turn/completed', 'params': {'threadId': params['threadId'], 'turn': turn}}), flush=True)
        result = {}
    else:
        print(json.dumps({'id': request_id, 'error': {'code': -32601, 'message': 'Unknown method'}}), flush=True)
        continue
    print(json.dumps({'id': request_id, 'result': result}), flush=True)
    if method == 'thread/list' and os.path.exists('die-after-list'):
        os.unlink('die-after-list')
        sys.exit(0)
