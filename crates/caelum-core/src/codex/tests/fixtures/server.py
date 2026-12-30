"""Local Codex fixture. The process owns turns; WebSocket clients come and go."""
import base64
import fcntl
import hashlib
import json
import os
import socket
import struct
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

root = Path(__file__).resolve().parent
project = root / 'project'
version = '0.142.0' if (project / 'old-codex').exists() else (
    '0.148.0' if (project / 'checkpoint-codex').exists() else '0.143.0')
if sys.argv[1:] == ['login', 'status']:
    sys.exit(0 if AUTHENTICATED else 1)
if sys.argv[1:] == ['--version']:
    print('codex-cli ' + version)
    sys.exit(0)
assert sys.argv[1:3] == ['app-server', '--listen']
url = urlsplit(sys.argv[3])
assert url.scheme == 'ws' and url.hostname == '127.0.0.1'
assert sys.argv[4:7] == ['--ws-auth', 'capability-token', '--ws-token-sha256']
assert os.getpgrp() == os.getpid()
assert all(os.path.samestat(os.fstat(fd), os.stat(os.devnull)) for fd in range(3))
assert Path.cwd() != project

models = {'thread-existing': 'saved-model'}
efforts = {'thread-existing': 'low'}
options = {'thread-existing': {'serviceTier': 'priority', 'approvalPolicy': 'on-request',
                               'approvalsReviewer': 'guardian_subagent', 'sandbox': {'type': 'workspaceWrite'}}}
fast = {'id': 'priority', 'name': 'Fast', 'description': '2x speed, increased usage'}
directories = {'thread-existing': project, 'foreign-thread': root}
archived = set()
deleted = set()
active_turns = {}
pending = {}
children = ('thread-worker', 'thread-unindexed') if (project / 'subagents').exists() else ()
for child in children:
    models[child] = 'worker-model'
    efforts[child] = 'low'
    active_turns[child] = {'id': 'turn-' + child, 'status': 'inProgress',
                           'items': [{'id': 'answer', 'type': 'agentMessage', 'text': 'From the child'}]}


def thread(thread_id):
    cwd = directories.get(thread_id, project)
    active = thread_id in active_turns or (cwd / 'active-thread').exists()
    data = {'id': thread_id, 'cwd': str(cwd), 'source': 'vscode', 'status': {'type': 'active' if active else 'idle'},
            'name': 'Existing', 'preview': 'Earlier work', 'updatedAt': 123,
            'gitInfo': {'branch': 'feature/sidebar'}}
    if thread_id in ('thread-worker', 'foreign-thread'):
        data['parentThreadId'] = 'thread-existing'
    if thread_id in ('thread-unindexed', 'foreign-thread'):
        data['source'] = {'subAgent': {'thread_spawn': {'parent_thread_id': 'thread-existing'}}}
    return data


class Client(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    disable_nagle_algorithm = True
    waiting_start = None

    def do_GET(self):
        auth = self.headers.get('Authorization', '')
        if not auth.startswith('Bearer ') or hashlib.sha256(auth[7:].encode()).hexdigest() != sys.argv[7]:
            self.send_error(401)
            return
        key = self.headers['Sec-WebSocket-Key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11'
        self.send_response(101)
        self.send_header('Upgrade', 'websocket')
        self.send_header('Connection', 'Upgrade')
        self.send_header('Sec-WebSocket-Accept', base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
        self.end_headers()
        self.close_connection = True
        self.subscriptions = set()
        try:
            while True:
                header = self.rfile.read(2)
                if not header or header[0] == 0x88:
                    return
                assert header[0] == 0x81
                size = header[1] & 127
                if size in (126, 127):
                    size = int.from_bytes(self.rfile.read(2 if size == 126 else 8), 'big')
                mask = self.rfile.read(4)
                message = bytes(b ^ mask[i % 4] for i, b in enumerate(self.rfile.read(size)))
                self.handle_message(json.loads(message))
        except (ConnectionError, socket.timeout):
            return

    def send(self, message):
        data = json.dumps(message).encode()
        size = len(data)
        if size < 126:
            length = bytes([size])
        elif size <= 0xffff:
            length = b'\x7e' + struct.pack('!H', size)
        else:
            length = b'\x7f' + struct.pack('!Q', size)
        self.wfile.write(b'\x81' + length + data)

    def event(self, method, **params):
        self.send({'method': method, 'params': params})

    def handle_message(self, request):
        method = request.get('method')
        rid = request.get('id')
        params = request.get('params') or {}
        tid = params.get('threadId')
        cwd = Path(params['cwd']) if 'cwd' in params else directories.get(tid, project)

        def reply(**result):
            self.send({'id': rid, 'result': result})

        def error(message, code=-32000):
            self.send({'id': rid, 'error': {'code': code, 'message': message}})

        if method is None:
            pending.pop(rid)
            if rid == 'server-approval-1':
                self.event('test/approvalResolved', decision=request['result']['decision'])
            else:
                self.event('test/questionResolved', **request)
            return
        if rid is None:
            return
        if (root / 'requests.log').exists():
            with (root / 'requests.log').open('a') as log:
                log.write(method + '\n')
        if method in ('thread/start', 'thread/resume', 'thread/fork') and (cwd / 'record-mcp').exists():
            with (cwd / 'mcp.jsonl').open('a') as log:
                log.write(json.dumps([method, params.pop('config', None)]) + '\n')
        if method == 'initialize':
            assert params['capabilities']['experimentalApi'] is True
            if (root / f'reject-{os.getpid()}').exists():
                return error('stale listener')
            if (root / 'reject-next-initialize').exists():
                (root / 'reject-next-initialize').unlink()
                return error('temporary initialization failure')
            reply(userAgent='caelum/' + version + ' (test)')
        elif method == 'test/wait':
            self.event('test/waiting')
        elif method == 'test/invalidFrame':
            self.wfile.write(b'\x81\x01\xff')  # Invalid UTF-8 in a text frame.
        elif method == 'test/close':
            self.wfile.write(b'\x88\x02' + struct.pack('!H', 1000))
        elif method == 'account/rateLimits/read':
            reply(rateLimits={'primary': {'usedPercent': 35, 'windowDurationMins': 300, 'resetsAt': 1800000000}})
        elif method == 'thread/loaded/list':
            if (root / 'incomplete-snapshot').exists():
                return error('could not read loaded threads')
            reply(data=list(active_turns), nextCursor=None)
        elif method == 'thread/list':
            data = [thread(key) for key, path in directories.items()
                    if path == cwd and (key in archived) == params['archived'] and key not in deleted]
            if children and cwd == project and 'subAgentThreadSpawn' in params['sourceKinds']:
                assert params['cwd'] == str(project)
                data.extend([thread('thread-worker'), thread('foreign-thread')])
            if (cwd / 'active-thread').exists() and not data:
                data.append({'id': 'nested', 'cwd': str(cwd), 'status': {'type': 'active'}})
            if (cwd / 'foreign').exists():
                data.append(thread('thread-existing'))
                self.event('thread/status/changed', threadId='thread-existing', status={'type': 'active'})
            reply(data=data, nextCursor=None)
            if self.waiting_start:
                self.event('turn/completed', turn={'id': 'turn-1', 'status': 'completed'})
                self.waiting_start(turn={'id': 'turn-1', 'status': 'inProgress'})
                self.waiting_start = None
            if (cwd / 'die-after-list').exists():
                (cwd / 'die-after-list').unlink()
                os._exit(0)
            if (cwd / 'disconnect-after-list').exists():
                (cwd / 'disconnect-after-list').unlink()
                self.connection.shutdown(socket.SHUT_RDWR)
        elif method == 'thread/read':
            reply(thread=thread('thread-worker' if tid == 'wrong-id' else tid))
        elif method == 'thread/fork':
            boundary = 'beforeTurnId' if (cwd / 'checkpoint-codex').exists() else 'lastTurnId'
            assert params == {'threadId': 'thread-existing', boundary: 'turn-a', 'excludeTurns': True, 'cwd': str(project)}
            (cwd / 'fork-request').write_text(params[boundary])
            reply(thread={'id': 'thread-child', 'forkedFromId': 'thread-existing', 'cwd': str(cwd)}, model='saved-model')
        elif method == 'thread/name/set':
            assert params == {'threadId': 'thread-existing', 'name': 'Named café'}
            reply()
        elif method == 'thread/revert':
            assert params == {'threadId': 'thread-existing', 'beforeTurnId': 'turn-a'}
            reply(thread=thread(tid))
        elif method in ['thread/archive', 'thread/unarchive']:
            if (cwd / 'archive-error').exists():
                return error('archive unavailable')
            if method == 'thread/archive':
                archived.add(tid)
            else:
                archived.discard(tid)
            reply()
        elif method == 'thread/delete':
            if (cwd / 'delete-error').exists():
                return error('delete unavailable')
            deleted.add(tid)
            reply()
        elif method == 'thread/start':
            if (cwd / 'record-start').exists():
                (cwd / 'start-request.json').write_text(json.dumps(params))
            else:
                assert params['approvalPolicy'] == 'untrusted' and params['sandbox'] == 'workspace-write'
            tid = 'thread-new' if cwd == project else 'thread-' + cwd.name
            directories[tid] = cwd
            models[tid] = params.get('model') or 'default-model'
            efforts[tid] = 'medium'
            options[tid] = {'approvalPolicy': params['approvalPolicy'], 'approvalsReviewer': params['approvalsReviewer'],
                            'sandbox': {'type': 'dangerFullAccess' if params['sandbox'] == 'danger-full-access' else 'workspaceWrite'},
                            'serviceTier': params.get('serviceTier', 'default')}
            self.subscriptions.add(tid)
            reply(thread=thread(tid), model=models[tid], reasoningEffort=efforts[tid], **options[tid])
        elif method == 'thread/resume':
            assert params['excludeTurns']
            self.subscriptions.add(tid)
            reply(thread=dict(thread(tid), name='Resumed', turns=[]), model=models[tid],
                  reasoningEffort=efforts[tid], **options.get(tid, {}))
            for message in list(pending.values()):
                if message['params']['threadId'] == tid:
                    self.send(message)
            if active_turns.get(tid, {}).get('id') == 'persistent':
                self.event('item/started', threadId=tid, turnId='persistent', item=active_turns[tid]['items'][0])
        elif method == 'model/list':
            reply(data=[
                {'model': 'test-model', 'displayName': 'Test model', 'isDefault': True,
                 'contextWindow': 200000, 'maxContextTokens': 400000, 'defaultReasoningEffort': 'medium',
                 'serviceTiers': [fast], 'defaultServiceTier': 'priority',
                 'supportedReasoningEfforts': [{'reasoningEffort': level} for level in ('low', 'medium', 'high')]},
                {'model': 'snake', 'displayName': 'Snake', 'context_window': 64000},
                {'model': 'max', 'displayName': 'Max', 'contextWindow': None, 'maxContextTokens': 128000},
                {'model': 'invalid', 'displayName': 'Invalid', 'contextWindow': 0, 'context_window': '1', 'maxContextTokens': -1},
                {'model': 'missing', 'displayName': 'Missing'},
                {'model': 'configured-model', 'displayName': 'Configured model', 'serviceTiers': [fast],
                 'defaultServiceTier': None},
            ], nextCursor=None)
        elif method == 'config/read':
            assert params['cwd'] == str(project)
            config = {'model': 'configured-model', 'model_context_window': 96000}
            if (project / 'config-unavailable').exists():
                return error('config unavailable')
            if (project / 'mcp-servers.json').exists():
                config['mcp_servers'] = json.loads((project / 'mcp-servers.json').read_text())
            if (project / 'fast-config').exists():
                config['service_tier'] = 'fast'
            reply(config=config)
        elif method == 'skills/list':
            assert params == {'cwds': [str(project)]}
            skill = {'name': 'ship', 'path': str(project / 'ship/SKILL.md'), 'description': 'Full description',
                     'interface': {'displayName': 'Ship changes', 'shortDescription': 'Check the release'}, 'enabled': True}
            reply(data=[
                {'cwd': str(root), 'skills': [dict(skill, name='foreign')]},
                {'cwd': str(project), 'skills': [skill, dict(skill, name='hidden', enabled=False),
                                                 dict(skill, name='docs', interface=None),
                                                 dict(skill, path='duplicate')]},
            ])
        elif method in ('thread/compact/start', 'review/start'):
            compact = method == 'thread/compact/start'
            (cwd / 'command-request.json').write_text(json.dumps(request))
            if (cwd / 'command-error').exists():
                return error('command failed')
            turn = {'id': 'compact' if compact else 'review', 'status': 'inProgress'}
            self.event('turn/started', threadId=tid, turn=turn)
            self.event('item/completed', threadId=tid, turnId=turn['id'],
                       item={'id': 'result', 'type': 'contextCompaction' if compact else 'exitedReviewMode'})
            self.event('turn/completed', threadId=tid, turn=dict(turn, status='completed'))
            if compact:
                reply()
            else:
                reply(turn=turn, reviewThreadId=tid)
        elif method == 'thread/turns/list':
            assert params['itemsView'] in ('full', 'notLoaded') and params['sortDirection'] == 'desc'
            if params['limit'] == 1 and params['itemsView'] == 'notLoaded':
                turn = active_turns.get(tid, {'id': 'turn-1', 'status': 'completed'})
                if turn['id'] == 'turn-starting':
                    return error('list_turns is not supported yet')
                reply(data=[turn])
            elif params['limit'] == 1:
                if (cwd / 'missing-details').exists():
                    return error('no history yet')
                reply(data=[{'id': 'latest', 'items': [
                    {'type': 'fileChange', 'status': 'completed', 'changes': [
                        {'kind': {'type': 'update'}, 'diff': '--- a/file\n+++ b/file\n@@ -1 +1,2 @@\n-old\n+new\n+extra\n'},
                        {'kind': {'type': 'add'}, 'diff': 'first\nsecond\n'}]},
                    {'type': 'fileChange', 'status': 'failed', 'changes': [{'kind': {'type': 'add'}, 'diff': 'not applied'}]}]}], nextCursor='older')
            elif params.get('cursor'):
                assert params['cursor'] == 'older-cursor'
                reply(data=[{'id': 'turn-old', 'items': [{'id': 'old-user', 'type': 'userMessage', 'content': [{'type': 'text', 'text': 'Oldest'}]}]}], nextCursor=None)
            elif (cwd / 'large-history').exists():
                assert params['itemsView'] == 'full'
                item = {'id': 'answer', 'type': 'agentMessage', 'text': 'x' * (33 * 1024 * 1024)}
                reply(data=[{'id': 'large', 'items': [item]}], nextCursor=None)
            elif tid in active_turns:
                reply(data=[active_turns[tid]], nextCursor=None)
                if tid in self.subscriptions and (cwd / 'finish-turn').exists():
                    turn = active_turns.pop(tid)
                    self.event('item/agentMessage/delta', threadId=tid, itemId='item-1', delta=' after')
                    self.event('turn/completed', turn=dict(turn, status='completed'))
            else:
                assert params['limit'] == 30
                reply(data=[{'id': 'turn-b', 'items': [{'id': 'cmd', 'type': 'commandExecution', 'command': 'git status', 'aggregatedOutput': 'clean', 'status': 'completed'}]}, {'id': 'turn-a', 'items': []}], nextCursor='older-cursor')
        elif method == 'turn/start':
            (cwd / 'turn-request.json').write_text(json.dumps(params))
            prompt = params['input'][0]['text']
            if prompt == 'never-reply':
                return self.event('test/waiting')
            if prompt == 'reply-before-start':
                return reply(turn={'id': 'earlier', 'status': 'inProgress'})
            if prompt == 'deliver-earlier-turn':
                self.event('turn/started', turn={'id': 'earlier'})
                self.event('turn/completed', turn={'id': 'earlier', 'status': 'completed'})
            if prompt == 'rpc-error':
                return error('fake request error')
            if params.get('model'):
                models[tid] = params['model']
            if params.get('effort'):
                efforts[tid] = params['effort']
            for key in ('serviceTier', 'approvalPolicy', 'approvalsReviewer'):
                if key in params:
                    options.setdefault(tid, {})[key] = params[key]
            if 'sandboxPolicy' in params:
                options.setdefault(tid, {})['sandbox'] = params['sandboxPolicy']
            if prompt in ['stop-before-history', 'stay-active', 'persistent', 'request-approval', 'request-question']:
                turn_id = {'stop-before-history': 'turn-starting', 'stay-active': 'turn-active'}.get(prompt, prompt)
                turn = {'id': turn_id, 'status': 'inProgress', 'items': []}
                active_turns[tid] = turn
                if prompt == 'stay-active':
                    self.event('turn/started', threadId=tid, turn=turn)
                if prompt == 'persistent':
                    with (cwd / 'turns').open('a') as log:
                        print(tid, file=log)
                    turn['items'].append({'type': 'agentMessage', 'id': 'item-1', 'text': 'before'})
                if prompt == 'request-approval':
                    pending['server-approval-1'] = {'id': 'server-approval-1', 'method': 'item/commandExecution/requestApproval',
                        'params': {'threadId': tid, 'turnId': prompt, 'itemId': 'command-1', 'command': ['git', 'status'],
                                   'cwd': str(cwd), 'availableDecisions': ['accept', 'decline']}}
                    self.send(pending['server-approval-1'])
                if prompt == 'request-question':
                    for q in [41, '41']:
                        pending[q] = {'id': q, 'method': 'item/tool/requestUserInput', 'params': {
                            'threadId': tid, 'turnId': prompt, 'itemId': 'question-tool', 'questions': [
                                {'id': 'choice', 'header': 'Approach', 'question': 'Which approach?', 'options': [{'label': 'Small', 'description': 'Focused change'}, {'label': 'Large', 'description': 'Full rewrite'}]},
                                {'id': 'detail', 'header': 'Detail', 'question': 'Any details?', 'isOther': True, 'isSecret': True, 'options': None}]}}
                        self.send(pending[q])
                return reply(turn=turn)
            active_turns.pop(tid, None)
            if prompt == 'resolve-question':
                for q in [41, '41']:
                    pending.pop(q, None)
                    self.event('serverRequest/resolved', threadId=tid, requestId=q)
            self.event('turn/started', turn={'id': 'turn-1'})
            if prompt == 'wait-for-list':
                self.waiting_start = reply
                return
            self.event('item/agentMessage/delta', threadId=tid, itemId='item-1', delta='Hello from Codex')
            status = 'failed' if prompt == 'Fail the task' else 'completed'
            self.event('turn/completed', turn={'id': 'turn-1', 'status': status})
            reply(turn={'id': 'turn-1', 'status': 'inProgress'})
        elif method == 'turn/steer':
            turn = active_turns.get(tid)
            if not turn or params.get('expectedTurnId') != turn['id']:
                return error('Active turn changed', -32602)
            (cwd / 'steer-request.json').write_text(json.dumps(params))
            item = {'type': 'userMessage', 'id': 'steered', 'content': params['input']}
            self.event('item/completed', threadId=tid, turnId=turn['id'], item=item)
            reply(turnId=turn['id'])
        elif method == 'turn/interrupt':
            turn = active_turns.get(tid)
            expected = '' if turn and turn['id'] == 'turn-starting' else turn and turn['id']
            if turn is None or expected != params.get('turnId'):
                return error('Expected the active turn ID')
            del active_turns[tid]
            if tid in children:
                self.event('turn/completed', threadId=tid, turn=dict(turn, status='interrupted'))
            reply()
        else:
            error('Unknown method')


# The CLI integration test spans separate OS processes. Let it remove its
# temporary home and acquire the log lock to wait for every listener to close.
with (root / 'launches').open('a') as log:
    fcntl.flock(log, fcntl.LOCK_SH)
    print(os.getpid(), file=log, flush=True)
    with ThreadingHTTPServer((url.hostname, url.port), Client) as server:
        server.timeout = 0.1
        while root.is_dir():
            server.handle_request()
