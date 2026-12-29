import json
import os
import threading
import time
from http.server import BaseHTTPRequestHandler
from urllib.parse import parse_qs, urlsplit

lock = threading.Lock()
config = {}
requests = []


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def reply(self, value, status=200):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def handle_request(self):
        url = urlsplit(self.path)
        path = url.path
        body = json.loads(self.rfile.read(int(self.headers.get('Content-Length', '0'))) or b'{}')
        with lock:
            if path == '/test/config':
                config.update(body)
                self.reply({})
                return
            if path == '/test/requests':
                self.reply(requests)
                requests.clear()
                return
            requests.append(f'{self.command} {path}')
            state = dict(config)
        if state.get('fail_request') == f'{self.command} {path}':
            self.reply(state['failure'], state.get('failure_status', 404))
            return
        session = {
            'id': state.get('id', 'ses_read'),
            'title': 'Saved session',
            'location': {'directory': state.get('directory', os.path.dirname(os.path.realpath(__file__)))},
            'time': {'updated': 123, 'archived': 100 if state.get('archived') else None},
            'model': {'providerID': 'local', 'id': state.get('model', 'original'), 'variant': 'high'},
            'agent': 'build',
        }
        if state.get('revert'): session['revert'] = state['revert']
        if path == '/api/info':
            self.reply({'pid': os.getpid(), 'version': '2.6.7'})
        elif path == '/api/event':
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.end_headers()
            self.wfile.write(b'data: {"type":"server.connected","data":{}}\n\n')
            while True:
                self.wfile.write(b': heartbeat\n\n')
                self.wfile.flush()
                time.sleep(0.1)
        elif path == '/api/session/active':
            if state.get('active_error'):
                self.reply({'error': 'activity unavailable'}, 503)
            else:
                self.reply({'data': {'ses_read': {'type': 'busy'}} if state.get('active') else {}})
        elif path == '/api/session':
            self.reply({'data': [session]})
        elif path == '/api/session/ses_read' and self.command == 'GET':
            self.reply({'data': session})
        elif path == '/api/session/ses_read' and self.command == 'PATCH' and 'title' in body:
            assert body in [{'title': 'Named café'}, {'title': ''}]
            self.reply({})
        elif path == '/api/session/ses_read/revert/stage':
            assert body['messageID'] == 'msg_before' and isinstance(body['files'], bool)
            revert = {'messageID':body['messageID']}
            if body['files']: revert['snapshot'] = 'snapshot'
            with lock: config['revert'] = revert
            self.reply({'data':revert})
        elif path == '/api/session/ses_read/revert/commit':
            assert state.get('revert')
            if state.get('commit_error'):
                self.reply({'error':'commit interrupted'}, 503)
                return
            with lock: config['revert'] = None
            self.reply({})
        elif path == '/api/session/ses_read/diff' and 'from' in parse_qs(url.query):
            assert parse_qs(url.query) == {'from':['msg_before'],'to':['msg_latest_user'],'context':['0']}
            self.reply({'data':[{'file':'src/example.rs','patch':'diff','additions':1,'deletions':0}]})
        elif path == '/api/session/ses_read/message':
            query = parse_qs(url.query)
            if query == {'order':['desc'],'limit':['1']}:
                self.reply({'data':[{'id': 'msg_tip'}]}); return
            assert query in [
                {'limit': ['50'], 'order': ['desc']},
                {'limit': ['50'], 'cursor': ['opaque/+?=']},
            ], query
            if state.get('history_error'):
                self.reply({'error': 'history unavailable'}, 503)
            elif state.get('short_history'):
                self.reply({
                    'data': [{'id': name, 'type': 'user', 'text': name} for name in ['newer', 'older']],
                    'cursor': {'next': 'opaque/+?='},
                })
            else:
                filler = [{'id': f'msg_{i}', 'type': 'user', 'text': f'msg_{i}'} for i in range(48)]
                self.reply({
                    'data': filler + [{'id': name, 'type': 'user', 'text': name} for name in ['newer', 'older']],
                    'cursor': {'next': 'opaque/+?=' if 'order' in query else None},
                })
        elif path == '/api/session/ses_read/fork':
            assert body in [{}, {'before':'msg_next'}]
            self.reply({'data': {**session, 'id':'ses_child', 'fork': {'sessionID':'ses_read', 'boundary': {'type':'before' if body else 'through', 'messageID':state.get('actual_boundary', body.get('before','msg_tip'))}}}})
        elif path == '/api/session/ses_read/diff':
            assert parse_qs(url.query) == {'context':['0']}
            self.reply({'data': state.get('diff', [])})
        elif path in ['/api/form', '/api/shell', '/api/session/ses_read/inbox']:
            self.reply({'data': []})
        elif path == '/api/shell/sh_read':
            self.reply({'data': {'id': 'sh_read', 'status': 'running',
                                 'metadata': {'sessionID': 'ses_read'}, **state.get('shell', {})}})
        elif path == '/api/shell/sh_read/output':
            self.reply({'data': {'output': 'tool output', 'size': 11}})
        elif path == '/api/session/ses_read/generate':
            self.reply({'data': {'text': 'Transient answer'}})
        elif self.command != 'GET' and path.startswith('/api/session/ses_read'):
            self.reply({})
        else:
            self.reply({'error': 'unexpected request'}, 404)

    do_GET = handle_request
    do_POST = handle_request
    do_PATCH = handle_request
    do_DELETE = handle_request
