"""Run Chromium against the real Rust HTTP server in an isolated test process."""
import os
import queue
import re
import socket
import subprocess
import tempfile
import threading
import unittest
from playwright.sync_api import sync_playwright, expect

class NativeBrowser(unittest.TestCase):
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
            env.update(HOME=root, XDG_CONFIG_HOME=root, XDG_DATA_HOME=root, XDG_CACHE_HOME=root, GOSHCODER_AGENT_DIR=root, AICODER_NATIVE_FIXTURE_ROOT=root)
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
                        page.locator("#planTitle").fill("Native plan")
                        page.locator("#planDescription").fill("Native scope")
                        page.locator("#savePlan").click()
                        expect(page.locator("#planStatus")).to_have_text("Revision 1 • Draft")
                        # Force a fresh document so the private fragment is read again.
                        page.goto("about:blank")
                        page.goto(url)
                        expect(page.locator("#messages")).to_contain_text("Native question")
                        expect(page.locator("#messages")).to_contain_text("Native fixture answer")
                        expect(page.locator("#planList")).to_contain_text("Native plan")
                        page.locator("#newPlanConversation").click()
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
                        self.assertEqual(errors,[])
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
