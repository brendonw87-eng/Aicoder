"""Run Chromium against the real Rust HTTP server in an isolated test process."""
import os
import json
import time
import urllib.error
import urllib.request
from pathlib import Path
import queue
import re
import socket
import subprocess
import tempfile
import threading
import unittest
from playwright.sync_api import sync_playwright, expect

class NativeBrowser(unittest.TestCase):
    def test_graphical_setup_transition(self):
        with tempfile.TemporaryDirectory(prefix="aicoder-setup-") as root:
            state = str(Path(root) / "state")
            Path(state).mkdir()
            env = {k:v for k,v in os.environ.items() if k in ("PATH","LANG","LC_ALL","LD_LIBRARY_PATH")}
            env.update(HOME=state, XDG_CONFIG_HOME=state, XDG_DATA_HOME=state,
                       XDG_CACHE_HOME=state, GOSHCODER_AGENT_DIR=state,
                       AICODER_NATIVE_FIXTURE_ROOT=state)
            proc = subprocess.Popen([
                os.environ["AICODER_NATIVE_TEST_BINARY"],
                "workspace_mode::native_browser_fixture::serve_native_setup_fixture",
                "--exact", "--ignored", "--nocapture"
            ], env=env, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            lines = queue.Queue()
            def read():
                for line in proc.stdout:
                    lines.put(line)
                lines.put(None)
            threading.Thread(target=read, daemon=True).start()
            try:
                while True:
                    line = lines.get(timeout=30)
                    self.assertIsNotNone(line, "Setup fixture exited before startup")
                    match = re.search(r"http://127\.0\.0\.1:\d+/#([a-f0-9]{64})", line)
                    if match:
                        url, token = match.group(), match.group(1)
                        break
                origin = url.split("/#")[0]
                def post(body, supplied=token, supplied_origin=origin, target=origin):
                    req = urllib.request.Request(
                        target + "/chat", data=body.encode(),
                        headers={"Origin": supplied_origin, "X-Aicoder-Token": supplied,
                                 "Content-Type": "text/plain;charset=UTF-8"}, method="POST")
                    with urllib.request.urlopen(req, timeout=5) as response:
                        return json.load(response)
                for supplied, supplied_origin in (("cd"*32, origin), (token, "http://example.invalid")):
                    with self.assertRaises(urllib.error.HTTPError) as rejected:
                        post("models", supplied, supplied_origin)
                    self.assertEqual(rejected.exception.code, 403)
                    rejected.exception.close()
                models = post("models")["models"]
                self.assertEqual(len(models), 1)
                for body in ({"model":models[0],"confirm":False},
                             {"model":"unknown/model","confirm":True}):
                    with self.assertRaises(urllib.error.HTTPError) as rejected:
                        post(json.dumps(body))
                    self.assertEqual(rejected.exception.code, 400)
                    rejected.exception.close()
                with sync_playwright() as pw:
                    browser = pw.chromium.launch()
                    try:
                        context = browser.new_context()
                        context.route("**/*", lambda route: route.continue_()
                                      if re.match(r"^http://127\.0\.0\.1:\d+/", route.request.url)
                                      or route.request.url == "about:blank" else route.abort())
                        page = context.new_page()
                        page.goto(origin+"/#"+"cd"*32)
                        expect(page.locator("#status")).to_have_text("Setup unavailable.")
                        expect(page.locator("#choose")).to_be_disabled()
                        page.goto("about:blank")
                        page.goto(url)
                        expect(page.locator("#status")).to_have_text("Select a model explicitly.")
                        expect(page.locator("#billingMode")).to_have_value("free-api")
                        expect(page.locator("#paidControls")).to_be_hidden()
                        self.assertEqual(post("models:free-api"), {"models":models, "paid":[]})
                        self.assertEqual(page.url, origin+"/")
                        expect(page.locator("#choose")).to_be_disabled()
                        self.assertEqual(post("models:paid-api")["paid"], models)
                        for body in (
                            {"mode":"paid-api","model":models[0],"confirm":True,"paid":[],"authorize_paid":True},
                            {"mode":"paid-api","model":models[0],"confirm":True,"paid":models,"authorize_paid":False},
                            {"mode":"unknown","model":models[0],"confirm":True,"paid":[],"authorize_paid":False},
                        ):
                            with self.assertRaises(urllib.error.HTTPError) as rejected:
                                post(json.dumps(body))
                            self.assertEqual(rejected.exception.code, 400)
                            rejected.exception.close()
                        page.locator("#billingMode").select_option("paid-api")
                        expect(page.locator("#status")).to_have_text("Select a model explicitly.")
                        expect(page.locator("#paidControls")).to_be_visible()
                        page.locator("#model").select_option(models[0])
                        expect(page.locator("#choose")).to_be_disabled()
                        page.locator("#approvePaid").check()
                        expect(page.locator("#choose")).to_be_enabled()
                        page.locator("#billingMode").select_option("subscription")
                        expect(page.locator("#status")).to_have_text("Select a model explicitly.")
                        expect(page.locator("#paidControls")).to_be_hidden()
                        expect(page.locator("#choose")).to_be_disabled()
                        page.locator("#model").select_option(models[0])
                        expect(page.locator("#choose")).to_be_enabled()
                        page.locator("#choose").click()
                        expect(page.locator("#send")).to_be_enabled(timeout=15000)
                        self.assertNotEqual(page.url, origin+"/")
                        self.assertNotIn("#", page.url)
                        workspace_origin = page.url.rstrip("/")
                        # Use a valid history request so denial cannot be caused by
                        # an invalid chat payload. Check the actual workspace contract.
                        def history_request(supplied):
                            req = urllib.request.Request(
                                workspace_origin + "/history", data=b"{}",
                                headers={"Origin": workspace_origin,
                                         "X-Aicoder-Token": supplied,
                                         "Content-Type": "text/plain;charset=UTF-8"},
                                method="POST")
                            with urllib.request.urlopen(req, timeout=5) as response:
                                return json.load(response)
                        self.assertIn("messages", history_request("ab"*32))
                        with self.assertRaises(urllib.error.HTTPError) as rejected:
                            history_request(token)
                        self.assertEqual(rejected.exception.code, 400)
                        with rejected.exception as response:
                            self.assertEqual(json.load(response),
                                             {"error":"Invalid or unauthorized request"})
                        page.locator("#prompt").fill("Setup transition question")
                        page.locator("#send").click()
                        expect(page.locator("#messages article").last).to_have_text("Aicoder: Native fixture answer")
                        print("Native graphical setup authentication, explicit selection and automatic workspace transition verified", flush=True)
                    finally:
                        browser.close()
            finally:
                proc.terminate()
                try: proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)
                proc.stdout.close()

    def test_native_lease_expiry_and_revocation(self):
        with sync_playwright() as pw:
            browser = pw.chromium.launch()
            try:
                for mode in ("expiry", "revoke"):
                    with self.subTest(mode=mode), tempfile.TemporaryDirectory(prefix="aicoder-lease-") as root:
                        state = str(Path(root) / "state")
                        Path(state).mkdir()
                        env = {k:v for k,v in os.environ.items() if k in ("PATH","LANG","LC_ALL","LD_LIBRARY_PATH")}
                        env.update(HOME=state, XDG_CONFIG_HOME=state, XDG_DATA_HOME=state,
                                   XDG_CACHE_HOME=state, GOSHCODER_AGENT_DIR=state,
                                   AICODER_NATIVE_FIXTURE_ROOT=state, AICODER_NATIVE_TEST_LEASE=mode)
                        proc = subprocess.Popen([
                            os.environ["AICODER_NATIVE_TEST_BINARY"],
                            "workspace_mode::native_browser_fixture::serve_native_browser_fixture",
                            "--exact", "--ignored", "--nocapture"
                        ], env=env, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, text=True)
                        lines = queue.Queue()
                        def read():
                            for line in proc.stdout:
                                lines.put(line)
                            lines.put(None)
                        threading.Thread(target=read, daemon=True).start()
                        context = browser.new_context()
                        try:
                            while True:
                                line = lines.get(timeout=30)
                                self.assertIsNotNone(line, "Lease fixture exited before startup")
                                match = re.search(r"http://127\.0\.0\.1:\d+/#(?:ab){32}", line)
                                if match:
                                    url = match.group()
                                    break
                            origin = url.split("/#")[0]
                            context.route("**/*", lambda route: route.continue_()
                                          if route.request.url.startswith(origin+"/")
                                          or route.request.url == "about:blank" else route.abort())
                            page = context.new_page()
                            page.goto(url)
                            expect(page.locator("#send")).to_be_enabled()
                            def history(token):
                                return page.evaluate("""async token => {
                                    const r = await fetch('/history', {method:'POST',
                                        headers:{'X-Aicoder-Token':token,'Content-Type':'text/plain;charset=UTF-8'},
                                        body:'{}'});
                                    return [r.status, await r.json()];
                                }""", token)
                            self.assertEqual(history("ab"*32)[0], 200)
                            self.assertEqual(history("cd"*32)[0], 400)
                            if mode == "revoke":
                                proc.stdin.write("\n")
                                proc.stdin.flush()
                            deadline = time.monotonic() + 15
                            while True:
                                result = history("ab"*32)
                                if result[0] == 400:
                                    break
                                self.assertLess(time.monotonic(), deadline, "Lease did not terminate")
                                time.sleep(0.1)
                            self.assertEqual(result[1], {"error":"Invalid or unauthorized request"})
                            self.assertEqual(history("ab"*32)[0], 400)
                            response = page.goto(origin+"/")
                            self.assertEqual(response.status, 400)
                            print("Native browser lease "+mode+" and repeat denial verified", flush=True)
                        finally:
                            context.close()
                            proc.terminate()
                            try: proc.wait(timeout=10)
                            except subprocess.TimeoutExpired:
                                proc.kill()
                                proc.wait(timeout=10)
                            proc.stdin.close()
                            proc.stdout.close()
            finally:
                browser.close()

    def test_native_two_device_selective_revocation(self):
        with tempfile.TemporaryDirectory(prefix="aicoder-devices-") as root, sync_playwright() as pw:
            state = str(Path(root) / "state")
            Path(state).mkdir()
            env = {k:v for k,v in os.environ.items() if k in ("PATH","LANG","LC_ALL","LD_LIBRARY_PATH")}
            env.update(HOME=state, XDG_CONFIG_HOME=state, XDG_DATA_HOME=state,
                       XDG_CACHE_HOME=state, GOSHCODER_AGENT_DIR=state,
                       AICODER_NATIVE_FIXTURE_ROOT=state, AICODER_NATIVE_TEST_LEASE="revoke")
            proc = subprocess.Popen([
                os.environ["AICODER_NATIVE_TEST_BINARY"],
                "workspace_mode::native_browser_fixture::serve_native_browser_fixture",
                "--exact", "--ignored", "--nocapture"
            ], env=env, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
               stderr=subprocess.STDOUT, text=True)
            lines = queue.Queue()
            def read():
                for line in proc.stdout:
                    lines.put(line)
                lines.put(None)
            threading.Thread(target=read, daemon=True).start()
            browser = None
            contexts = []
            try:
                def await_match(pattern):
                    deadline = time.monotonic() + 20
                    while True:
                        remaining = deadline - time.monotonic()
                        self.assertGreater(remaining, 0, "Expected host event missing")
                        line = lines.get(timeout=remaining)
                        self.assertIsNotNone(line, "Host fixture exited")
                        match = re.search(pattern, line)
                        if match:
                            return match
                def command(value):
                    proc.stdin.write(value + "\n")
                    proc.stdin.flush()
                host = await_match(r"http://127\.0\.0\.1:\d+/#(?:ab){32}").group()
                origin = host.split("/#")[0]
                devices = []
                for expected in (1, 2):
                    command("add-device")
                    issued = await_match(r"Private device (\d+) URL: (http://127\.0\.0\.1:\d+/#([0-9a-f]{64}))")
                    self.assertEqual(int(issued[1]), expected)
                    self.assertEqual(issued[2].split("/#")[0], origin)
                    devices.append((issued[2], issued[3]))
                self.assertNotEqual(devices[0][1], devices[1][1])
                self.assertNotIn("ab"*32, [device[1] for device in devices])
                browser = pw.chromium.launch()
                pages = []
                for url, token in devices:
                    context = browser.new_context()
                    contexts.append(context)
                    context.route("**/*", lambda route: route.continue_()
                                  if route.request.url.startswith(origin+"/")
                                  or route.request.url == "about:blank" else route.abort())
                    page = context.new_page()
                    pages.append(page)
                    self.assertEqual(page.goto(url).status, 200)
                    expect(page.locator("#send")).to_be_enabled()
                def history(page, token):
                    return page.evaluate("""async token => {
                        const r = await fetch('/history', {method:'POST',
                            headers:{'X-Aicoder-Token':token,'Content-Type':'text/plain;charset=UTF-8'},
                            body:'{}'});
                        return [r.status, await r.json()];
                    }""", token)
                for page, (_, token) in zip(pages, devices):
                    self.assertEqual(history(page, token)[0], 200)
                    self.assertEqual(history(page, "cd"*32)[0], 400)
                command("revoke-device 1")
                await_match(r"Device 1 revoked\.")
                for _ in range(2):
                    self.assertEqual(history(pages[0], devices[0][1]),
                                     [400, {"error":"Invalid or unauthorized request"}])
                    self.assertEqual(history(pages[1], devices[1][1])[0], 200)
                self.assertEqual(history(pages[1], devices[0][1])[0], 400)
                command("")
                deadline = time.monotonic() + 10
                while history(pages[1], devices[1][1])[0] != 400:
                    self.assertLess(time.monotonic(), deadline, "Global revocation failed")
                    time.sleep(0.1)
                for page, (_, token) in zip(pages, devices):
                    self.assertEqual(history(page, token)[0], 400)
                print("Native two-device selective and global revocation verified", flush=True)
            finally:
                for context in contexts:
                    context.close()
                if browser is not None:
                    browser.close()
                proc.terminate()
                try: proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)
                proc.stdin.close()
                proc.stdout.close()

    def test_native_workspace(self):
        if os.environ.get("AICODER_REQUIRE_LOOPBACK_ONLY") == "1":
            # Probe both address families without contacting a real service.
            self.assertEqual({name for _, name in socket.if_nameindex()}, {"lo"})
            for family, address in ((socket.AF_INET, ("192.0.2.1", 443)),
                                    (socket.AF_INET6, ("2001:db8::1", 443, 0, 0))):
                with socket.socket(family, socket.SOCK_STREAM) as probe:
                    probe.settimeout(1)
                    with self.assertRaises(OSError):
                        probe.connect(address)
            print("Verified loopback-only network namespace; external IPv4/IPv6 probes blocked", flush=True)
        with tempfile.TemporaryDirectory(prefix="aicoder-native-") as root:
            env = {k:v for k,v in os.environ.items() if k in ("PATH","LANG","LC_ALL","LD_LIBRARY_PATH")}
            state = str(Path(root) / "state")
            Path(state).mkdir()
            env.update(HOME=state, XDG_CONFIG_HOME=state, XDG_DATA_HOME=state, XDG_CACHE_HOME=state, GOSHCODER_AGENT_DIR=state, AICODER_NATIVE_FIXTURE_ROOT=state)
            env["AICODER_NATIVE_COUNCIL_FIXTURE"] = "1"
            binary = os.environ["AICODER_NATIVE_TEST_BINARY"]
            proc = subprocess.Popen([binary, "workspace_mode::native_browser_fixture::serve_native_browser_fixture", "--exact", "--ignored", "--nocapture"], env=env, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            lines = queue.Queue()
            def read():
                for line in proc.stdout:
                    print(line.rstrip(), flush=True)
                    lines.put(line)
                lines.put(None)
            threading.Thread(target=read,daemon=True).start()
            try:
                while True:
                    line = lines.get(timeout=30)
                    self.assertIsNotNone(line, "Rust fixture exited before startup")
                    match = re.search(r"http://127\.0\.0\.1:\d+/#(?:ab){32}", line)
                    if match:
                        url = match.group()
                        break
                origin = url.split("/#")[0]
                with sync_playwright() as pw:
                    browser = pw.chromium.launch()
                    try:
                        context = browser.new_context()
                        context.route("**/*", lambda route: route.continue_() if route.request.url.startswith(origin+"/") or route.request.url == "about:blank" else route.abort())
                        page = context.new_page()
                        errors = []
                        page.on("pageerror", lambda e: errors.append(str(e)))
                        page.goto(origin+"/#"+"cd"*32)
                        expect(page.locator("#status")).to_have_text("History unavailable.")
                        expect(page.locator("#send")).to_be_disabled()
                        # A fragment-only navigation does not rerun the page script.
                        page.goto("about:blank")
                        page.goto(url)
                        expect(page.locator("#send")).to_be_enabled()
                        self.assertEqual(page.url,origin+"/")
                        page.locator("#projectName").fill("Native project")
                        page.locator("#createProject").click()
                        expect(page.locator("#projects")).to_contain_text("Native project")
                        page.get_by_role("button",name=re.compile("Native project")).click()
                        expect(page.locator("#memoryStatus")).to_have_text("Loaded")
                        page.locator("#newConversation").click()
                        expect(page.locator("#switchStatus")).to_contain_text("Active conversation:")
                        expect(page.locator("#send")).to_be_enabled()
                        page.locator("#prompt").fill("Native question")
                        page.locator("#send").click()
                        expect(page.locator("#messages article").last).to_have_text("Aicoder: Native fixture answer")
                        expect(page.locator("#send")).to_be_enabled()
                        page.locator("#viewPlan").click()
                        expect(page.locator("#planTitle")).to_be_visible()
                        page.locator("#planTitle").fill("Native plan")
                        page.locator("#planDescription").fill("Native scope")
                        page.locator("#savePlan").click()
                        expect(page.locator("#planStatus")).to_have_text("Revision 1 • Draft")
                        # Force a fresh document so the private fragment is read again.
                        page.goto("about:blank")
                        page.goto(url)
                        expect(page.locator("#messages")).to_contain_text("Native question")
                        expect(page.locator("#messages")).to_contain_text("Native fixture answer")
                        page.locator("#viewPlan").click()
                        expect(page.locator("#planList")).to_be_visible()
                        expect(page.locator("#planList")).to_contain_text("Native plan")
                        expect(page.locator("#memoryStatus")).to_have_text("Loaded")
                        page.locator("#viewMemory").click()
                        expect(page.locator("#memorySearch")).to_be_visible()
                        page.locator("#memoryKey").fill("release-marker-741")
                        page.locator("#memoryValue").fill("Preserve offline release acceptance")
                        page.locator("#saveMemory").click()
                        expect(page.locator("#memoryList")).to_contain_text("release-marker-741")
                        page.locator("#memorySearch").fill("offline release")
                        expect(page.get_by_role("button", name="release-marker-741", exact=True)).to_be_visible()
                        page.locator("#memorySearch").fill("not-present")
                        expect(page.get_by_role("button", name="release-marker-741", exact=True)).to_be_hidden()
                        page.goto("about:blank")
                        page.goto(url)
                        page.locator("#viewMemory").click()
                        page.get_by_role("button", name="release-marker-741", exact=True).click()
                        expect(page.locator("#memoryValue")).to_have_value("Preserve offline release acceptance")
                        page.locator("#viewCouncil").click()
                        page.locator("#councilModels").fill("fixture/one\nfixture/two")
                        page.locator("#synthesisCouncil").fill("fixture/one")
                        page.locator("#councilPrompt").fill("Review release-marker-741")
                        accept = lambda dialog: dialog.accept()
                        page.on("dialog", accept)
                        page.locator("#startCouncil").click()
                        expect(page.locator("#councilStatus")).to_have_text("Council completed • 3 model requests. Saved to project history.", timeout=30000)
                        expect(page.locator("#councilMessages")).to_contain_text("Independent fixture one")
                        expect(page.locator("#councilMessages")).to_contain_text("Independent fixture two")
                        page.locator("#loadCouncilHistory").click()
                        expect(page.locator("#councilHistory option")).to_have_count(1)
                        page.locator("#followCouncil").check()
                        page.locator("#councilPrompt").fill("Refine release-marker-741")
                        page.locator("#startCouncil").click()
                        expect(page.locator("#councilStatus")).to_have_text("Council completed • 3 model requests. Saved to project history.", timeout=30000)
                        page.remove_listener("dialog", accept)
                        page.goto("about:blank")
                        page.goto(url)
                        page.locator("#viewCouncil").click()
                        page.locator("#loadCouncilHistory").click()
                        expect(page.locator("#councilHistory option")).to_have_count(2)
                        page.locator("#councilHistory").select_option(label="Refine release-marker-741")
                        page.locator("#restoreCouncil").click()
                        expect(page.locator("#councilStatus")).to_have_text("Saved Council consultation restored.")
                        expect(page.locator("#councilMessages")).to_contain_text("Native Council proposal")
                        page.locator("#reviewCouncilPlan").click()
                        expect(page.locator("#planView")).to_be_visible()
                        page.locator("#projectName").fill("Isolated project")
                        page.locator("#createProject").click()
                        page.get_by_role("button", name=re.compile("Isolated project")).click()
                        expect(page.locator("#memoryStatus")).to_have_text("Loaded")
                        page.locator("#viewMemory").click()
                        expect(page.locator("#memoryList")).not_to_contain_text("release-marker-741")
                        page.locator("#viewCouncil").click()
                        page.locator("#loadCouncilHistory").click()
                        expect(page.locator("#councilStatus")).to_have_text("No saved consultations in this project.")
                        expect(page.locator("#councilMessages article")).to_have_count(0)
                        page.get_by_role("button", name=re.compile("Native project")).click()
                        expect(page.locator("#memoryStatus")).to_have_text("Loaded")
                        print("Native memory save/search/retrieval, Council consultation/refinement/synthesis and project isolation verified before restart", flush=True)
                        page.locator("#newPlanConversation").click()
                        expect(page.locator("#chatView")).to_be_visible()
                        expect(page.locator("#switchStatus")).to_contain_text("(plan)")
                        page.locator("#prompt").fill("Inspect the project")
                        page.locator("#send").click()
                        expect(page.locator("#messages article").last).to_have_text("Aicoder: Native plan answer")
                        expect(page.locator("#send")).to_be_enabled()
                        page.locator("#newConversation").click()
                        expect(page.locator("#switchStatus")).to_contain_text("(chat)")
                        page.locator("#prompt").fill("Chat again")
                        page.locator("#send").click()
                        expect(page.locator("#messages article").last).to_have_text("Aicoder: Native fixture answer")
                        expect(page.locator("#send")).to_be_enabled()
                        page.get_by_role("button", name=re.compile("Workspace plan —")).click()
                        expect(page.locator("#switchStatus")).to_contain_text("(plan)")
                        expect(page.locator("#messages")).to_contain_text("Inspect the project")
                        page.locator("#prompt").fill("Resume inspection")
                        page.locator("#send").click()
                        expect(page.locator("#messages article").last).to_have_text("Aicoder: Native plan answer")
                        expect(page.locator("#send")).to_be_enabled()
                        page.locator("#newAuditConversation").click()
                        expect(page.locator("#switchStatus")).to_contain_text("(audit)")
                        page.locator("#prompt").fill("Audit the workspace")
                        page.locator("#send").click()
                        expect(page.locator("#messages article").last).to_have_text("Aicoder: Native audit answer")
                        expect(page.locator("#send")).to_be_enabled()
                        page.locator("#newConversation").click()
                        expect(page.locator("#switchStatus")).to_contain_text("(chat)")
                        page.get_by_role("button", name=re.compile("Workspace audit —")).click()
                        expect(page.locator("#switchStatus")).to_contain_text("(audit)")
                        expect(page.locator("#messages")).to_contain_text("Audit the workspace")
                        self.assertEqual(errors,[])
                        def post(payload):
                            req = urllib.request.Request(
                                origin + "/projects", data=json.dumps(payload).encode(),
                                headers={"Origin": origin, "X-Aicoder-Token": "ab"*32,
                                         "Content-Type": "text/plain;charset=UTF-8"},
                                method="POST")
                            try:
                                with urllib.request.urlopen(req, timeout=15) as response:
                                    return json.load(response)
                            except urllib.error.HTTPError as exc:
                                # Expected application rejections use HTTP 400.
                                # Do not swallow transport failures or other statuses.
                                if exc.code != 400:
                                    raise
                                with exc:
                                    rejection = json.load(exc)
                                self.assertIn("error", rejection)
                                return rejection

                        # Use the actual persisted project and plan identities,
                        # not a mock API or an operator-reported execution.
                        registry = sorted((Path(state) / "workspace-projects").glob("registry-*.json"))
                        self.assertTrue(registry)
                        projects = json.loads(registry[-1].read_text())["projects"]
                        project = next(key for key, value in projects.items() if value["name"] == "Native project")
                        plans = post({"action":"plan_list", "id":project})["plans"]
                        plan = next(x for x in plans if x["title"] == "Native plan")
                        approved = post({"action":"plan_approve", "id":project,
                                         "plan_id":plan["id"], "revision":plan["revision"]})["plan"]
                        batch = {"action":"plan_native_build_dispatch", "id":project,
                                 "plan_id":plan["id"], "revision":approved["revision"],
                                 "execution_id":"http-write-fixture", "confirm":True,
                                 "calls":[{"tool":"write","arguments":{"path":"output.txt","content":"hello"}},
                                          {"tool":"edit","arguments":{"path":"output.txt","edits":[{"oldText":"hello","newText":"world"}]}},
                                          {"tool":"read","arguments":{"path":"output.txt"}}]}
                        result = post(batch)
                        self.assertEqual(result["status"], "completed")
                        self.assertEqual(result["completed"][2]["output"], "world")
                        self.assertEqual((Path(root)/"workspace"/"output.txt").read_text(), "world")
                        print("Native HTTP authorized write/edit/read and file contents verified", flush=True)
                        self.assertIn("error", post(batch))
                        print("Native HTTP replay rejection verified", flush=True)
                        batch["execution_id"] = "http-cancel-fixture"
                        batch["calls"] = [{"tool":"write","arguments":{"path":"output.txt","content":"unexpected"}}]
                        responses = queue.Queue()
                        def run_batch():
                            try:
                                responses.put(post(batch))
                            except Exception as exc:
                                responses.put(exc)
                        worker = threading.Thread(target=run_batch, daemon=True)
                        worker.start()
                        claim = Path(state)/"workspace-plans"/".native-build-claims"/".v2"/"claim-http-cancel-fixture"
                        deadline = time.monotonic() + 5
                        while not claim.exists() and time.monotonic() < deadline:
                            time.sleep(0.01)
                        self.assertTrue(claim.exists(), "Build did not reach cancellation rendezvous")
                        cancel = {"action":"plan_native_build_cancel","execution_id":"wrong-id"}
                        self.assertFalse(post(cancel)["accepted"])
                        self.assertIn("error", post(dict(batch, execution_id="other-batch")))
                        cancel["execution_id"] = "http-cancel-fixture"
                        self.assertTrue(post(cancel)["accepted"])
                        worker.join(timeout=15)
                        result = responses.get(timeout=1)
                        self.assertIsInstance(result, dict)
                        self.assertEqual(result["status"], "cancelled")
                        self.assertFalse(post(cancel)["accepted"])
                        self.assertEqual((Path(root)/"workspace"/"output.txt").read_text(), "world")
                        print("Native HTTP Build write/edit/read, replay, busy gate and cancellation verified", flush=True)
                        model_run = {"action":"plan_native_build_model", "id":project,
                                     "plan_id":plan["id"], "revision":approved["revision"],
                                     "execution_id":"http-model-run", "confirm":True,
                                     "prompt":"Execute the approved plan"}
                        result = post(model_run)
                        self.assertEqual(result["status"], "completed")
                        self.assertEqual(result["tool_calls"], 3)
                        self.assertEqual(result["model_requests"], 4)
                        output = Path(root)/"workspace"/"model-output.txt"
                        self.assertEqual(output.read_text(), "world")
                        self.assertIn("error", post(model_run))
                        for sequence in range(1, 4):
                            for phase in ("started", "succeeded"):
                                event = claim.parent/f"event-http-model-run-{sequence:04d}-{phase}.json"
                                self.assertTrue(event.is_file())
                        model_run["execution_id"] = "http-model-cancel"
                        def run_model():
                            try:
                                responses.put(post(model_run))
                            except Exception as exc:
                                responses.put(exc)
                        worker = threading.Thread(target=run_model, daemon=True)
                        worker.start()
                        ready = Path(state)/"model-cancel-ready"
                        deadline = time.monotonic() + 5
                        while not ready.exists() and time.monotonic() < deadline:
                            time.sleep(0.01)
                        self.assertTrue(ready.exists(), "Model did not reach cancellation rendezvous")
                        cancel["execution_id"] = "wrong-model"
                        self.assertFalse(post(cancel)["accepted"])
                        self.assertIn("error", post(dict(model_run, execution_id="other-model")))
                        cancel["execution_id"] = "http-model-cancel"
                        self.assertTrue(post(cancel)["accepted"])
                        worker.join(timeout=15)
                        result = responses.get(timeout=1)
                        self.assertIsInstance(result, dict)
                        self.assertEqual(result["status"], "cancelled")
                        self.assertEqual(result["tool_calls"], 0)
                        self.assertFalse(post(cancel)["accepted"])
                        self.assertEqual(output.read_text(), "world")
                        print("Native HTTP model Build, OAuth request pinning, replay, evidence, busy and cancellation verified", flush=True)
                        # Force a fresh document, not fragment-only navigation.
                        page.goto("about:blank")
                        page.goto(url)
                        page.locator("#viewPlan").click()
                        expect(page.locator("#planList button").first).to_be_visible()
                        page.locator("#planList button").filter(has_text="Native plan").click()
                        expect(page.locator("#startBuild")).to_be_enabled()
                        page.locator("#planDescription").fill("Unsaved scope")
                        page.locator("#startBuild").click()
                        expect(page.locator("#buildStatus")).to_contain_text("Save and approve")
                        page.locator("#planDescription").fill(approved["description"])
                        page.locator("#buildPrompt").fill("Execute approved plan")
                        before = set(claim.parent.glob("claim-*"))
                        page.once("dialog", lambda dialog: dialog.dismiss())
                        page.locator("#startBuild").click()
                        self.assertEqual(set(claim.parent.glob("claim-*")), before)
                        page.once("dialog", lambda dialog: dialog.accept())
                        page.locator("#startBuild").click()
                        expect(page.locator("#buildStatus")).to_contain_text("Build completed", timeout=15000)
                        expect(page.locator("#cancelBuild")).to_be_disabled()
                        self.assertEqual(output.read_text(), "world")
                        print("Graphical approved Build confirmation and completion verified", flush=True)
                        page.locator("#buildPrompt").fill("Fixture cancellation rendezvous")
                        page.once("dialog", lambda dialog: dialog.accept())
                        page.locator("#startBuild").click()
                        expect(page.locator("#cancelBuild")).to_be_enabled()
                        expect(page.locator("#startBuild")).to_be_disabled()
                        expect(page.locator("#send")).to_be_disabled()
                        # The mock provider pauses until the matching run is cancelled.
                        page.locator("#cancelBuild").click()
                        expect(page.locator("#buildStatus")).to_contain_text("Build cancelled", timeout=15000)
                        expect(page.locator("#cancelBuild")).to_be_disabled()
                        self.assertEqual(output.read_text(), "world")
                        post({"action":"plan_revise","id":project,"plan_id":plan["id"],
                              "revision":approved["revision"],"title":"Native plan",
                              "description":"Revised scope","milestones":[]})
                        page.locator("#buildPrompt").fill("Attempt stale approval")
                        page.once("dialog", lambda dialog: dialog.accept())
                        page.locator("#startBuild").click()
                        expect(page.locator("#buildStatus")).to_contain_text("Build rejected")
                        self.assertEqual(output.read_text(), "world")
                        self.assertEqual(errors, [])
                        print("Graphical Build unsaved edits, cancellation, busy controls and stale approval verified", flush=True)
                        # A second live process must not acquire the same registry.
                        contender = subprocess.run(
                            [binary, "workspace_mode::native_browser_fixture::serve_native_browser_fixture",
                             "--exact", "--ignored", "--nocapture"],
                            env=env, cwd=root, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True, timeout=15)
                        self.assertNotEqual(contender.returncode, 0)
                        self.assertNotIn("Open this private workspace URL", contender.stdout)
                        self.assertTrue((Path(state) / "workspace-projects" / "registry.lock").is_file())
                        print("Concurrent native registry owner rejected without publishing a URL", flush=True)
                        # Terminate the entire native process, not just its page.
                        # Restart against the same persisted project registry.
                        page.close()
                        old_pid = proc.pid
                        proc.terminate()
                        try:
                            proc.wait(timeout=10)
                        except subprocess.TimeoutExpired:
                            proc.kill()
                            proc.wait(timeout=10)
                        proc.stdout.close()
                        self.assertIsNotNone(proc.poll())
                        proc = subprocess.Popen(
                            [binary, "workspace_mode::native_browser_fixture::serve_native_browser_fixture",
                             "--exact", "--ignored", "--nocapture"],
                            env=env, cwd=root, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True)
                        self.assertNotEqual(proc.pid, old_pid)
                        restart_lines = queue.Queue()
                        def read_restart(process, output):
                            for line in process.stdout:
                                print(line.rstrip(), flush=True)
                                output.put(line)
                            output.put(None)
                        threading.Thread(target=read_restart, args=(proc, restart_lines), daemon=True).start()
                        while True:
                            line = restart_lines.get(timeout=30)
                            self.assertIsNotNone(line, "Restarted Rust fixture exited before startup")
                            match = re.search(r"http://127\.0\.0\.1:\d+/#(?:ab){32}", line)
                            if match:
                                url = match.group()
                                break
                        origin = url.split("/#")[0]
                        page = context.new_page()
                        page.on("pageerror", lambda error: errors.append(str(error)))
                        page.goto(url)
                        page.get_by_role("button", name=re.compile("Native project")).click()
                        expect(page.locator("#memoryStatus")).to_have_text("Loaded")
                        page.locator("#viewMemory").click()
                        page.get_by_role("button", name="release-marker-741", exact=True).click()
                        expect(page.locator("#memoryValue")).to_have_value("Preserve offline release acceptance")
                        page.locator("#viewCouncil").click()
                        page.locator("#loadCouncilHistory").click()
                        expect(page.locator("#councilHistory option")).to_have_count(2)
                        page.locator("#councilHistory").select_option(label="Refine release-marker-741")
                        page.locator("#restoreCouncil").click()
                        expect(page.locator("#councilStatus")).to_have_text("Saved Council consultation restored.")
                        expect(page.locator("#councilMessages")).to_contain_text("Independent fixture one")
                        expect(page.locator("#councilMessages")).to_contain_text("Independent fixture two")
                        expect(page.locator("#councilMessages")).to_contain_text("Native Council proposal")
                        page.get_by_role("button", name=re.compile("Isolated project")).click()
                        expect(page.locator("#memoryStatus")).to_have_text("Loaded")
                        page.locator("#viewMemory").click()
                        expect(page.locator("#memoryList")).not_to_contain_text("release-marker-741")
                        page.locator("#viewCouncil").click()
                        page.locator("#loadCouncilHistory").click()
                        expect(page.locator("#councilStatus")).to_have_text("No saved consultations in this project.")
                        expect(page.locator("#councilMessages article")).to_have_count(0)
                        self.assertEqual(errors, [])
                        print("Full native process restart: project memory, Council history, synthesis and project isolation verified", flush=True)
                        page.set_viewport_size({"width": 390, "height": 844})
                        expect(page.locator("#projectToggle")).to_be_visible()
                        page.locator("#projectToggle").click()
                        expect(page.locator("#projectSidebar")).to_be_hidden()
                        expect(page.locator("#projectToggle")).to_have_attribute("aria-expanded", "false")
                        page.locator("#viewChat").click()
                        expect(page.locator("#prompt")).to_be_visible()
                        self.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
                        page.locator("#projectToggle").click()
                        expect(page.locator("#projectSidebar")).to_be_visible()
                        expect(page.locator("#projectToggle")).to_have_attribute("aria-expanded", "true")
                        print("Mobile viewport project navigation and chat layout verified", flush=True)
                    finally:
                        browser.close()
            finally:
                proc.terminate()
                try: proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)
                proc.stdout.close()
                self.assertIsNotNone(proc.poll())

if __name__ == "__main__":
    unittest.main(verbosity=2)
