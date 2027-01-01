#!/usr/bin/env python3
"""CI-only browser smoke: serve the generated bundle on loopback and exercise its canvas.
Requires Microsoft Playwright and its Chromium binary. No external URL, account or media.
"""
import functools
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import sys
import threading
from playwright.sync_api import sync_playwright


def main():
    root = Path(sys.argv[1]).resolve(strict=True)
    if not (root / 'index.html').is_file():
        raise SystemExit('expected a generated WebAssembly bundle')
    server = ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(SimpleHTTPRequestHandler, directory=root))
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    origin = f'http://127.0.0.1:{server.server_port}'
    try:
        with sync_playwright() as playwright:
            # Dedicated test browser, software GL on hosted CI runners without a physical GPU.
            browser = playwright.chromium.launch(headless=True, args=['--use-gl=angle', '--use-angle=swiftshader'])
            page = browser.new_page(viewport={'width': 1280, 'height': 720}, device_scale_factor=1)
            page.route('**/*', lambda route: route.continue_() if route.request.url.startswith(origin + '/') else route.abort())
            errors = []
            page.on('pageerror', lambda error: errors.append(str(error)))
            page.on('console', lambda message: errors.append(message.text) if message.type == 'error' and 'favicon.ico' not in message.text and '404' not in message.text else None)
            page.goto(origin + '/', wait_until='domcontentloaded')
            page.locator('#loading').wait_for(state='detached', timeout=90000)
            canvas = page.locator('#picasso_canvas')
            assert canvas.is_visible(), 'canvas is not visible after startup'
            page.mouse.click(781, 551)  # accept the default video layout in this isolated test project
            page.wait_for_timeout(300)
            images = []
            for x in [402, 470, 538, 605, 675, 742, 809, 877]:
                page.mouse.click(x, 701)
                page.wait_for_timeout(300)
                images.append(hashlib.sha256(canvas.screenshot()).hexdigest())
            assert len(set(images)) == 8, 'one or more workspace selections did not change the canvas'
            page.screenshot(path='picasso-web-smoke.png')
            assert not errors, errors
            browser.close()
            print('WebAssembly startup and eight distinct workspace canvases verified')
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=3)

if __name__ == '__main__':
    main()
