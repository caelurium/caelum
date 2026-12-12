import json
import os
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

release = threading.Event()
lock = threading.Lock()
forms = {}
streams = 0
agent_reads = {}
model_reads = 0


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def reply(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        global streams, model_reads
        url = urlsplit(self.path)
        query = parse_qs(url.query)
        if url.path == '/api/info':
            self.reply({'pid': os.getpid(), 'version': '2.2.1'})
        elif url.path == '/api/event':
            with lock:
                streams += 1
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.end_headers()
            self.wfile.write(b'data: {"type":"server.connected","data":{}}\n\n')
            self.wfile.flush()
            try:
                while True:
                    time.sleep(0.05)
                    self.wfile.write(b': keepalive\n\n')
                    self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                pass
        elif url.path == '/api/form':
            name = os.path.basename(query['location[directory]'][0])
            with lock:
                forms[name] = attempt = forms.get(name, 0) + 1
            if name == 'slow' and attempt == 1:
                print('blocked', flush=True)
                release.wait(10)
            data = [] if name != 'slow' else [{
                'id': 'frm_attempt_' + str(attempt), 'sessionID': 'ses_slow',
                'title': 'Choose', 'fields': [{'key': 'q', 'type': 'string'}],
            }]
            self.reply({'data': data})
        elif url.path == '/api/config':
            self.reply([{'type': 'document', 'path': os.path.join(os.getcwd(), 'opencode.jsonc')}])
        elif url.path == '/api/agent':
            checkout = os.path.basename(query['location[directory]'][0])
            with lock:
                agent_reads[checkout] = attempt = agent_reads.get(checkout, 0) + 1
            agents = [{'id': name.lower(), 'name': name, 'mode': 'primary'} for name in ('Build', 'Plan')]
            if attempt >= 3:
                agents.append({'id': 'orchestrator', 'name': 'orchestrator', 'mode': 'all',
                               'hidden': checkout == 'hidden'})
            self.reply({'data': agents})
        elif url.path in ('/api/model', '/api/provider'):
            if url.path == '/api/model':
                with lock:
                    model_reads += 1
            self.reply({'data': []})
        elif url.path == '/api/model/default':
            self.reply({'data': None})
        elif url.path == '/api/session/active':
            self.reply({'data': {}})
        elif url.path.endswith('/message'):
            filler = [{'id': f'msg_pad_{i}', 'type': 'user', 'text': f'Pad {i}'} for i in range(49)]
            self.reply({'data': filler + [{'id': 'msg_old', 'type': 'user', 'text': 'Saved'}],
                        'cursor': {'next': 'opaque'}})
        elif url.path.startswith('/api/session/ses_'):
            name = url.path.rsplit('ses_', 1)[1]
            self.reply({'data': {'id': 'ses_' + name, 'title': 'Saved',
                                'location': {'directory': os.path.join(os.getcwd(), name)}}})
        elif url.path == '/test/release':
            release.set()
            self.reply({})
        elif url.path == '/test/counts':
            with lock:
                self.reply({'streams': streams, 'forms': forms, 'agents': agent_reads, 'models': model_reads})
        else:
            self.send_error(404)


server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
print('http://127.0.0.1:' + str(server.server_port), flush=True)
server.serve_forever()
