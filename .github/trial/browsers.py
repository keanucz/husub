"""Has the extension ask the installed husub for subtitles, in a real Firefox, Chrome or Edge without windows.

Usage: browsers.py <folder with the built extensions> <firefox|chrome|edge> <video>
"""

import json
import os
import shutil
import sys
import tempfile
import time
from pathlib import Path

from selenium import webdriver

# What an address of the extension begins with. Firefox makes this up for every profile, unless somebody tells it.
FIREFOX_ID = "0f0e0d0c-0b0a-4908-8706-050403020100"
CHROME_ID = "mjdkbkkkfcdpepahginaibhkadgmipob"
# A computer without a graphics chip needs a while.
LONGEST = 900

POPUPS_MENU = "return [...document.querySelectorAll('#translator option')].map((line) => line.textContent)"
ASK_FOR_SUBTITLES = """
    const port = (globalThis.browser ?? globalThis.chrome).runtime.connectNative('local.husub');
    window.port = port;
    window.heard = [];
    port.onMessage.addListener((message) => window.heard.push(message));
    port.onDisconnect.addListener(() => window.heard.push({ type: 'gone', why: String(port.error ?? '') }));
    port.postMessage({ type: 'watch', video: arguments[0], position: 0 });
"""
HOW_IT_ENDED = "return window.heard.find((it) => it.type === 'gone' || it.status === 'done' || it.status === 'failed')"


def firefox(extensions):
    options = webdriver.FirefoxOptions()
    options.add_argument("-headless")
    options.set_preference("extensions.webextensions.uuids", json.dumps({"husub@local": FIREFOX_ID}))
    driver = driver_for("GeckoDriver")
    service = webdriver.FirefoxService(executable_path=driver, service_args=["--allow-system-access"])
    browser = webdriver.Firefox(options=options, service=service)
    browser.install_web_extension(str(extensions / "firefox"), permanent=False)
    # Only Firefox itself may open the pages of an extension.
    with browser.context(browser.CONTEXT_CHROME):
        browser.execute_script(
            """gBrowser.selectedTab = gBrowser.addTab(arguments[0], {
                triggeringPrincipal: Services.scriptSecurityManager.getSystemPrincipal() });""",
            f"moz-extension://{FIREFOX_ID}/popup.html",
        )
    wait_for("the popup's tab", lambda: len(browser.window_handles) > 1)
    browser.switch_to.window(browser.window_handles[-1])
    return browser


def chrome(extensions, kind="Chrome"):
    options = getattr(webdriver, f"{kind}Options")()
    for word in ("--headless=new", "--no-sandbox", "--remote-debugging-pipe", "--enable-unsafe-extension-debugging"):
        options.add_argument(word)
    options.set_capability("webSocketUrl", True)
    if sys.platform != "win32":
        # Chrome lets nobody drive the usual profile, and only that one knows about husub. Windows has it elsewhere.
        profile = Path(tempfile.mkdtemp())
        shutil.copytree(Path.home() / ".config/google-chrome/NativeMessagingHosts", profile / "NativeMessagingHosts")
        options.add_argument(f"--user-data-dir={profile}")
    service = getattr(webdriver, f"{kind}Service")(executable_path=driver_for(f"{kind}Driver"))
    browser = getattr(webdriver, kind)(options=options, service=service)
    browser.install_web_extension(str(extensions / "chrome"))
    browser.get(f"chrome-extension://{CHROME_ID}/popup.html")
    return browser


def driver_for(name):
    """GitHub's machines have one for every browser. Without it, Selenium looks for one on the internet."""
    names = {"GeckoDriver": "geckodriver", "ChromeDriver": "chromedriver", "EdgeDriver": "msedgedriver"}
    folder = {key.lower(): value for key, value in os.environ.items()}.get(name.lower().replace("driver", "webdriver"))
    return shutil.which(names[name], path=folder) if folder else None


def wait_for(what, look, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        found = look()
        if found:
            return found
        time.sleep(0.3)
    sys.exit(f"waited too long for {what}")


def main(extensions, name, video):
    start = {"firefox": firefox, "chrome": chrome, "edge": lambda folder: chrome(folder, "Edge")}[name]
    browser = start(Path(extensions).resolve())
    print(name, browser.capabilities["browserVersion"])
    try:
        try:
            print("the popup's menu:", wait_for("the popup's menu", lambda: browser.execute_script(POPUPS_MENU)))
        finally:
            print("the popup says:", browser.execute_script("return document.getElementById('news').textContent"))
        began = time.time()
        browser.execute_script(ASK_FOR_SUBTITLES, video)
        end = wait_for("the subtitles", lambda: browser.execute_script(HOW_IT_ENDED), LONGEST)
        print(f"after {time.time() - began:.0f} s:", end)
        for message in browser.execute_script("return window.heard.filter((it) => it.type === 'lines')"):
            for line in message["lines"]:
                print(f"{line['s']:6.2f} {line['o']}\n       {line['t']}")
        if end.get("status") != "done":
            sys.exit("no subtitles")
    finally:
        browser.quit()


main(*sys.argv[1:])
