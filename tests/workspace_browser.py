"""Real Chromium frontend tests against the embedded production page.
Run: python tests/workspace_browser.py
Uses a deterministic loopback fixture, not the Rust server or an AI provider.
"""
import json
import os
from pathlib import Path
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import unittest
from playwright.sync_api import sync_playwright, expect

TOKEN = 'ab' * 32
SOURCE = Path(__file__).resolve().parents[1] / 'src/workspace_mode.rs'

class Fixture:
    def __init__(self, html):
        self.html = html
        self.requests = []
        self.selected = 'alpha'
        self.session = 'initial'
        self.generation = 'generation-1'
        self.plan = None
        self.conflict = False
        self.bad_history = False
        fixture = self
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass
            def reply(self, status, body, kind='application/json'):
                if not isinstance(body, bytes):
                    body = json.dumps(body).encode()
                self.send_response(status)
                self.send_header('Content-Type', kind)
                self.send_header('Content-Length', str(len(body)))
                self.send_header('Cache-Control', 'no-store')
                self.send_header('Referrer-Policy', 'no-referrer')
                self.send_header('X-Content-Type-Options', 'nosniff')
                self.send_header('X-Frame-Options', 'DENY')
                self.send_header('Content-Security-Policy', "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
                self.end_headers()
                self.wfile.write(body)
            def do_GET(self):
                if self.path == '/':
                    self.reply(200, fixture.html, 'text/html; charset=utf-8')
                else:
                    self.reply(404, {})
            def do_POST(self):
                body = self.rfile.read(int(self.headers.get('Content-Length', '0'))).decode()
                token = self.headers.get('X-Aicoder-Token')
                fixture.requests.append((self.path, token, body))
                if token != TOKEN or self.headers.get('Origin') != fixture.url:
                    self.reply(403, {'error': 'unauthorized'})
                    return
                status, data, kind = fixture.respond(self.path, body)
                self.reply(status, data, kind)
        self.server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        self.url = 'http://127.0.0.1:' + str(self.server.server_port)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()
    def respond(self, path, body):
        status, data = 200, {}
        kind = 'application/json'
        if path == '/history':
            data = {'generation': self.generation, 'messages': [{'role':'user', 'text': 'History ' + self.session}]}
            if self.bad_history:
                data['messages'].append(None)
        elif path == '/switch':
            req = json.loads(body)
            self.selected = req['project']
            self.session = req['session'] or 'new-session'
            self.generation = 'generation-2'
            data = {'session': self.session}
        elif path == '/chat':
            turn, generation, prompt = body.split('\n', 2)
            if self.conflict or generation != self.generation:
                status, data = 409, {'error':'conflict'}
            else:
                assert re.fullmatch('[a-f0-9]{32}', turn)
                data = ('\n'.join(json.dumps(x, ensure_ascii=False) for x in [{'type':'delta','text':'Hello 🌏'}, {'type':'delta','text':' world'}, {'type':'done'}])+'\n').encode()
                kind = 'application/x-ndjson'
        elif path == '/projects':
            req = json.loads(body)
            action = req['action']
            if action in ('list','select'):
                if action == 'select': self.selected = req['id']
                data = {'selected':self.selected,'projects':[{'id':x,'name':x.title(),'memory_count':0} for x in ('alpha','beta')]}
            elif action == 'get_memory': data = {'id':req['id'],'memories':{}}
            elif action == 'list_conversations': data = {'id':req['id'],'conversations':{'existing':'Existing'}}
            elif action == 'plan_list': data = {'plans':[self.plan] if self.plan else []}
            elif action in ('plan_create','plan_revise'):
                self.plan = {'id':'plan-1','title':req['title'],'description':req['description'],'milestones':req['milestones'],'revision':1 if action=='plan_create' else 2,'approval':'Draft'}
                data = {'plan':self.plan}
            elif action == 'plan_execution_list': data = {'executions':[]}
            else: status,data = 400,{'error':'unexpected action '+action}
        else: status,data = 404,{'error':'unexpected route'}
        return status,data,kind

class BrowserTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        source = SOURCE.read_text(encoding='utf-8')
        cls.html = source.split('const LIVE_CHAT_PAGE: &str = r#"',1)[1].split('"#;',1)[0].encode()
        cls.pw = sync_playwright().start()
        options = {'headless':True}
        if os.environ.get('AICODER_CHROMIUM'): options['executable_path'] = os.environ['AICODER_CHROMIUM']
        cls.browser = cls.pw.chromium.launch(**options)
    @classmethod
    def tearDownClass(cls):
        cls.browser.close()
        cls.pw.stop()
    def setUp(self):
        self.fixture = Fixture(self.html)
        self.addCleanup(self.fixture.close)
        self.context = self.browser.new_context()
        self.addCleanup(self.context.close)
        self.context.route('**/*', lambda route: route.continue_() if route.request.url.startswith(self.fixture.url+'/') else route.abort())
        self.page = self.context.new_page()
        self.errors = []
        self.page.on('pageerror', lambda e: self.errors.append(str(e)))
    def tearDown(self):
        self.assertEqual(self.errors, [])
    def open(self, token=TOKEN):
        self.page.goto(self.fixture.url+'/#'+token)
    def ready(self):
        self.open()
        expect(self.page.locator('#send')).to_be_enabled()
        expect(self.page.locator('#conversationList button')).to_have_count(1)
    def test_missing_token(self):
        self.open('')
        expect(self.page.locator('#send')).to_be_disabled()
        expect(self.page.locator('#status')).to_contain_text('private URL')
        self.assertEqual(self.fixture.requests, [])
    def test_wrong_token(self):
        self.open('cd'*32)
        expect(self.page.locator('#status')).to_have_text('History unavailable.')
        expect(self.page.locator('#send')).to_be_disabled()
    def test_startup_history_and_auth(self):
        self.ready()
        self.assertEqual(self.page.url,self.fixture.url+'/')
        expect(self.page.locator('#messages article')).to_have_text('You: History initial')
        self.assertTrue(all(t==TOKEN for _,t,_ in self.fixture.requests))
    def test_malformed_history(self):
        self.fixture.bad_history=True
        self.open()
        expect(self.page.locator('#status')).to_have_text('History unavailable.')
        expect(self.page.locator('#messages article')).to_have_count(0)
        expect(self.page.locator('#send')).to_be_disabled()
    def test_project_switch_and_chat(self):
        self.ready()
        self.page.get_by_role('button',name='Beta (0 memories)').click()
        expect(self.page.locator('#projects')).to_contain_text('✓ Beta')
        expect(self.page.locator('#memoryStatus')).to_have_text('Loaded')
        self.page.locator('#viewMemory').click()
        expect(self.page.locator('#memorySearch')).to_be_visible()
        self.page.locator('#viewCouncil').click()
        expect(self.page.locator('#councilModels')).to_be_visible()
        self.page.locator('#newConversation').click()
        expect(self.page.locator('#chatView')).to_be_visible()
        expect(self.page.locator('#switchStatus')).to_have_text('Active conversation: new-session (chat)')
        expect(self.page.locator('#messages article')).to_have_text('You: History new-session')
        self.page.locator('#prompt').fill('Fixture prompt')
        self.page.locator('#send').click()
        expect(self.page.locator('#messages article').last).to_have_text('Aicoder: Hello 🌏 world')
        expect(self.page.locator('#send')).to_be_enabled()
        switches = [json.loads(b) for p,_,b in self.fixture.requests if p=='/switch']
        self.assertEqual(switches[-1], {'project':'beta','session':None,'mode':'chat'})
        chat = [b for p,_,b in self.fixture.requests if p=='/chat']
        self.assertEqual(chat[0].split('\n',2)[1:],['generation-2','Fixture prompt'])
    def test_conflict_disables_chat(self):
        self.ready()
        self.fixture.conflict=True
        self.page.locator('#prompt').fill('Stale')
        self.page.locator('#send').click()
        expect(self.page.locator('#status')).to_contain_text('reopen')
        expect(self.page.locator('#send')).to_be_disabled()
    def test_planning_editor(self):
        self.ready()
        self.page.locator('#viewPlan').click()
        expect(self.page.locator('#planTitle')).to_be_visible()
        self.page.locator('#planTitle').fill('Test plan')
        self.page.locator('#planDescription').fill('Scope')
        self.page.locator('#addMilestone').click()
        self.page.get_by_placeholder('Milestone title').fill('Milestone one')
        self.page.get_by_role('button',name='Add task',exact=True).click()
        self.page.get_by_placeholder('Task title').fill('Task one')
        self.page.locator('#savePlan').click()
        expect(self.page.locator('#planStatus')).to_have_text('Revision 2 • Draft')
        self.assertEqual(self.fixture.plan['milestones'],[{'title':'Milestone one','tasks':[{'title':'Task one','done':False}]}])
        proposal={'title':'Revised','description':'New scope','milestones':[{'title':'Next','tasks':[{'title':'Check','done':True}]}]}
        self.page.locator('#proposalJson').fill(json.dumps(proposal))
        self.page.locator('#reviewProposal').click()
        expect(self.page.locator('#applyProposal')).to_be_enabled()
        self.page.locator('#applyProposal').click()
        expect(self.page.locator('#planTitle')).to_have_value('Revised')
        expect(self.page.get_by_role('checkbox',name='Task completed')).not_to_be_checked()
        self.assertEqual(self.fixture.plan['title'],'Test plan')

if __name__ == '__main__': unittest.main(verbosity=2)
