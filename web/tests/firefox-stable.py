#!/usr/bin/env python3
"""Exercise the production UI on unmodified Firefox via W3C WebDriver."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import time
import urllib.request

parser = argparse.ArgumentParser(description=__doc__)
for name in ("firefox", "driver", "recipe", "output"):
    parser.add_argument("--" + name, required=True, type=Path)
parser.add_argument("--site", help="qualified live Pages base URL")
args = parser.parse_args()
root = Path(__file__).resolve().parents[2]
output = args.output.resolve()
output.mkdir(parents=True, exist_ok=False)
downloads = output / "downloads"
downloads.mkdir()
recipe = args.recipe.resolve()
assert recipe.is_file()

def wait(check, description, timeout=25):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = check()
        if value:
            return value
        time.sleep(0.05)
    raise AssertionError(f"Timed out: {description}")

with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    port = sock.getsockname()[1]
base = f"http://127.0.0.1:{port}"
session = None

def http(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(base + path, data=data, method=method,
                                     headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)["value"]

def command(method, path, body=None):
    return http(method, f"/session/{session}" + path, body)

def js(script, *values):
    return command("POST", "/execute/sync", {"script": script, "args": values})

def element(selector):
    matches = wait(lambda: command("POST", "/elements", {"using": "css selector", "value": selector}), selector)
    return matches[0]["element-6066-11e4-a52e-4f735466cecf"]

def click(selector):
    command("POST", f"/element/{element(selector)}/click", {})

def fill(selector, value):
    handle = element(selector)
    command("POST", f"/element/{handle}/clear", {})
    if value:
        command("POST", f"/element/{handle}/value", {"text": value})

def text(selector):
    return js("return document.querySelector(arguments[0])?.textContent || ''", selector)

def contains(selector, value):
    wait(lambda: value in text(selector), f"{selector} contains {value}")

def ready():
    wait(lambda: js("return document.querySelector('#continue')?.disabled === false"), "debugger ready")

def step(position):
    wait(lambda: text("#step-number") == str(position), f"step {position}")
    ready()

def seek(position):
    fill("#seek", str(position))
    click("#seek-go")
    step(position)

def watch_errors():
    js("window.releaseErrors=[];addEventListener('error',e=>releaseErrors.push(e.message));addEventListener('unhandledrejection',e=>releaseErrors.push(String(e.reason)));")

def check_network(site):
    state = js("return {errors:window.releaseErrors,resources:performance.getEntriesByType('resource').map(x=>x.name),userAgent:navigator.userAgent}")
    assert not state["errors"], state
    assert all(url.startswith(site) or url.startswith("blob:") for url in state["resources"]), state
    return state

with (output / "driver.log").open("w") as driver_log, (output / "server.log").open("w") as server_log:
    server = None
    if not args.site:
        server = subprocess.Popen(
            ["node", str(root / "web/serve.mjs")], stdout=subprocess.PIPE,
            stderr=server_log, text=True, env={**os.environ, "BASE_PATH": "/spoolstep/", "PORT": "0"}
        )
    driver = subprocess.Popen([str(args.driver.resolve()), "--port", str(port)], stdout=driver_log, stderr=driver_log)
    try:
        site = args.site or server.stdout.readline().split("Spoolstep: ", 1)[1].strip()
        def driver_ready():
            try:
                return http("GET", "/status")["ready"]
            except OSError:
                return False
        wait(driver_ready, "geckodriver ready")
        response = http("POST", "/session", {"capabilities": {"alwaysMatch": {
            "browserName": "firefox", "moz:firefoxOptions": {"binary": str(args.firefox.resolve()), "args": ["-headless"],
            "prefs": {"browser.download.folderList": 2, "browser.download.dir": str(downloads),
                      "browser.download.useDownloadDir": True, "browser.helperApps.neverAsk.saveToDisk": "application/json",
                      "browser.download.alwaysOpenPanel": False}}
        }}})
        session = response["sessionId"]
        capabilities = response["capabilities"]
        command("POST", "/window/rect", {"width": 1440, "height": 960})
        command("POST", "/url", {"url": site + "landing.html"})
        watch_errors()
        click("#verify-recipe")
        contains("#verify-state", "Verified match")
        contains("#verified-observation", "Step 10, store line 6, bytecode 9. qualifies = 0")
        landing = check_network(site)
        click('a[href*="shipping-failure"]')
        step(10)
        watch_errors()
        contains("#diagnostic", "Verified match")
        command("POST", f"/element/{element('#local-file')}/value", {"text": str(recipe)})
        step(10)
        contains("#inspector-context", "Last store L6")
        contains("#inspector", "qualifies")
        click("#demo")
        for expected in ("[5, 7, 9]", "[9, 7]", "[7, 9]"):
            contains(".comparison-overview", expected)
        contains(".comparison-callout", "Store at step 27")
        contains(".comparison-callout", "Store at step 29")
        click('[data-compare-jump="current-write"]')
        step(29)
        wait(lambda: "Object @0" in text("#inspector-context"), "object focus")
        click('#inspector [data-write="0:1"]')
        contains("#write-query", "0 → 5 at 29")
        click("#compare-tab")
        click('[data-compare-jump="current-origin"]')
        step(13)
        contains("#current-instruction", "Line 13")
        click("#export")
        wait(lambda: js("return document.querySelector('#download')?.disabled === false"), "download enabled")
        click("#download")
        artifact = downloads / "spoolstep-replay.json"
        def completed_download():
            if list(downloads.glob("*.part")):
                return None
            try:
                return json.loads(artifact.read_text())
            except (FileNotFoundError, json.JSONDecodeError):
                return None
        downloaded = wait(completed_download, "completed JSON recipe download")
        assert downloaded["stop_step"] == "13"
        click("#close-export")
        command("POST", f"/element/{element('#local-file')}/value", {"text": str(artifact)})
        step(13)
        contains("#diagnostic", "Verified match")
        click("#sample-recipe")
        step(14062)
        for position in (3500, 1024, 1023, 14062):
            seek(position)
        fill("#source", "fn main(){while 1 {}}")
        fill("#tape", "")
        click("#compile")
        ready()
        fill("#budget", "1000000")
        click("#continue")
        wait(lambda: int(text("#step-number")) > 0, "execution prefix")
        click("#cancel")
        ready()
        contains("#execution-status", "Cancelled")
        before = int(text("#step-number"))
        assert 0 < before < 1000000
        click("#step")
        step(before + 1)
        fill("#source", "fn main(){return 17;}")
        click("#compile")
        ready()
        click("#continue")
        contains("#result-value", "17")
        ready()
        command("POST", "/actions", {"actions": [{"type": "key", "id": "keyboard", "actions": [{"type": "keyDown", "value": "\ue004"}, {"type": "keyUp", "value": "\ue004"}]}]})
        assert js("return document.activeElement.matches(':focus-visible')")
        command("POST", "/window/rect", {"width": 390, "height": 900})
        assert js("return document.documentElement.scrollWidth <= innerWidth + 1")
        report = {"status": "passed", "browserVersion": capabilities["browserVersion"],
                  "platform": capabilities.get("platformName"), "geckodriverVersion": capabilities.get("moz:geckodriverVersion"),
                  "landing": landing, "final": check_network(site)}
        (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report))
    finally:
        if session:
            command("DELETE", "")
        driver.terminate()
        driver.wait(timeout=10)
        if server:
            server.terminate()
            server.wait(timeout=10)
