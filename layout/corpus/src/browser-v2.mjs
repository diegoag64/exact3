import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

const pin = "Google Chrome for Testing 156.0.8078.4";
const fontDigest = "b719ecb31c5b21fc573c03f6421c74ac63c271a5a3ff841e34f9705fb94b8448";
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));

function prerequisites() {
    const fontPath = join(process.env.EXACT_WPT_DIR ?? join(tmpdir(), "wpt"), "fonts", "Ahem.ttf");
    if (!existsSync(fontPath)) throw new Error("Set EXACT_WPT_DIR to the pinned web-platform-tests checkout");
    const font = readFileSync(fontPath);
    if (createHash("sha256").update(font).digest("hex") !== fontDigest) {
        throw new Error("Use the pinned Ahem.ttf in the web-platform-tests checkout");
    }
    const cache = process.env.PLAYWRIGHT_BROWSERS_PATH
        ?? join(process.env.XDG_CACHE_HOME ?? join(homedir(), ".cache"), "ms-playwright");
    const candidates = process.env.EXACT_CORPUS_CHROME
        ? [process.env.EXACT_CORPUS_CHROME]
        : [
            "chrome-headless-shell",
            "chromium",
            "google-chrome",
            ...(existsSync(cache) ? readdirSync(cache) : [])
                .filter(entry => entry.startsWith("chromium_headless_shell-"))
                .map(entry => join(cache, entry, "chrome-headless-shell-linux64", "chrome-headless-shell")),
        ];
    for (const candidate of candidates) {
        if (!Bun.which(candidate)) continue;
        const version = Bun.spawnSync([candidate, "--version"], { timeout: 5000 });
        if (version.exitCode === 0 && version.stdout.toString().trim() === pin) {
            return { chrome: candidate, font };
        }
    }
    throw new Error(`Set EXACT_CORPUS_CHROME to a headless executable reporting ${pin}`);
}

async function endpoint(profile) {
    const details = join(profile, "DevToolsActivePort");
    for (let i = 0; i < 240; i++) {
        if (existsSync(details)) {
            const [port] = readFileSync(details, "utf8").trim().split("\n");
            const response = await fetch(`http://127.0.0.1:${port}/json/list`, {
                proxy: "",
                signal: AbortSignal.timeout(5000),
            });
            const pages = await response.json();
            if (pages.length === 1 && pages[0].type === "page") return pages[0].webSocketDebuggerUrl;
        }
        await delay(50);
    }
    throw new Error("Pinned browser did not open a DevTools page");
}

async function connect(url) {
    const ws = new WebSocket(url);
    const opened = Promise.withResolvers();
    const pending = new Map();
    let lastId = 0;
    ws.addEventListener("open", opened.resolve, { once: true });
    ws.addEventListener("error", () => opened.reject(new Error("DevTools socket error")), { once: true });
    ws.addEventListener("message", msg => {
        const { id, result, error } = JSON.parse(msg.data);
        const request = pending.get(id);
        if (!request) return;
        pending.delete(id);
        if (error) request.reject(new Error(error.message));
        else request.resolve(result);
    });
    const deadline = (promise, message) => {
        let timer;
        return Promise.race([
            promise,
            new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(message)), 10000); }),
        ]).finally(() => clearTimeout(timer));
    };
    await deadline(opened.promise, "DevTools socket did not open");
    return {
        close: () => ws.close(),
        call(method, params) {
            const id = ++lastId;
            const request = Promise.withResolvers();
            pending.set(id, request);
            ws.send(JSON.stringify({ id, method, params }));
            return deadline(request.promise, `DevTools timed out in ${method}`);
        },
    };
}

// These functions run inside the measured page.
async function loadFont(base64) {
    const style = document.createElement("style");
    style.textContent = `
        @font-face { font-family: Ahem; src: url(data:font/ttf;base64,${base64}); }
        html, body { margin: 0; overflow: hidden; font: 16px Ahem; }
        ::-webkit-scrollbar { display: none; }
    `;
    document.head.append(style);
    const faces = await document.fonts.load("16px Ahem", "X");
    await document.fonts.ready;
    if (faces.length !== 1 || faces[0].status !== "loaded") throw new Error("Ahem did not load");
    if (document.compatMode !== "CSS1Compat" || devicePixelRatio !== 1 ||
        innerWidth !== 800 || innerHeight !== 600 ||
        document.documentElement.clientWidth !== 800 || document.documentElement.clientHeight !== 600) {
        throw new Error("Capture needs a standards-mode 800 × 600 viewport without scrollbars");
    }
    return true;
}

function computed({ documents, names }) {
    return documents.map(html => {
        document.body.innerHTML = html;
        const root = document.body.firstElementChild;
        return Array.from(root.querySelectorAll("[data-box]"), box => {
            const map = box.computedStyleMap();
            return names.map(name => map.has(name) ? map.getAll(name).map(String).join(" ") : null);
        });
    });
}

function capture(documents) {
    const unit = px => {
        const raw = px * 64;
        if (!Number.isSafeInteger(raw)) throw new Error(`Non-layout-unit browser coordinate ${px}`);
        return raw;
    };
    // Rectangles are relative to the page shell, so a subtree moved as a whole
    // moves its root. Every principal box reports its whole-pixel extents.
    return documents.map(html => {
        document.body.innerHTML = html;
        const shell = document.body.firstElementChild;
        const origin = shell.getBoundingClientRect();
        if (origin.x !== 0 || origin.y !== 0) throw new Error("The page shell is not at the origin");
        return Array.from(shell.querySelectorAll("[data-box]"), (box, index) => {
            if (box.dataset.box !== String(index)) throw new Error("Unexpected authored box order");
            if (!box.getClientRects().length) return null;
            const { x, y, width, height } = box.getBoundingClientRect();
            return [...[x, y, width, height].map(unit), box.scrollWidth, box.scrollHeight];
        });
    });
}

async function measure(chrome, font) {
    const profile = mkdtempSync(join(tmpdir(), "layout-corpus-"));
    let child;
    let cdp;
    try {
        child = Bun.spawn([
            chrome, "--headless", "--no-sandbox", "--disable-gpu", "--hide-scrollbars",
            "--disable-background-networking", "--disable-component-update", "--no-first-run",
            "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0",
            `--user-data-dir=${profile}`, `--disk-cache-dir=${profile}`, "about:blank",
        ], { stdout: "ignore", stderr: "ignore" });
        cdp = await connect(await endpoint(profile));
        const evaluate = async (fn, input) => {
            const response = await cdp.call("Runtime.evaluate", {
                expression: `(${fn})(${JSON.stringify(input)})`, awaitPromise: true, returnByValue: true,
            });
            if (response.exceptionDetails) {
                throw new Error(response.exceptionDetails.exception?.description ?? response.exceptionDetails.text);
            }
            return response.result.value;
        };
        await cdp.call("Emulation.setDeviceMetricsOverride", {
            width: 800, height: 600, deviceScaleFactor: 1, mobile: false,
        });
        const markup = `<!doctype html><meta http-equiv="Content-Security-Policy"
            content="default-src 'none'; font-src data:; style-src 'unsafe-inline'">
            <title>Layout corpus</title>`;
        await cdp.call("Page.navigate", { url: `data:text/html,${encodeURIComponent(markup)}` });
        // The navigation response can precede the new execution context. Poll the title through it.
        for (let i = 0; i < 100; i++) {
            try {
                if (await evaluate(() => document.title, null) === "Layout corpus") break;
            } catch (error) {
                if (!/context|navigat/i.test(error.message)) throw error;
            }
            await delay(20);
        }
        await evaluate(loadFont, font.toString("base64"));
        process.stdout.write("ready\n");
        const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
        for await (const line of lines) {
            const { documents, properties, names } = JSON.parse(line);
            const value = properties
                ? await evaluate(rows => rows.map(([name, value]) => CSS.supports(name, value)), properties)
                : names
                ? await evaluate(computed, { documents, names })
                : await evaluate(capture, documents);
            await new Promise((resolve, reject) => {
                process.stdout.write(JSON.stringify(value) + "\n", error => error ? reject(error) : resolve());
            });
        }
    } finally {
        cdp?.close();
        if (child) {
            child.kill();
            await child.exited;
        }
        rmSync(profile, { recursive: true, force: true });
    }
}

try {
    const { chrome, font } = prerequisites();
    if (process.argv.includes("--probe")) console.log(pin);
    else await measure(chrome, font);
} catch (error) {
    console.error(error);
    process.exitCode = 1;
}
