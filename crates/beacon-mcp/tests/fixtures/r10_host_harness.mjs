#!/usr/bin/env node
// R10 host harness: drives one embedded MCP App view in headless Chromium
// via a spec-conformant mock host (ui/initialize + tool-result notifications
// + tools/call responses). Asserts: handshake completes, two distinct
// envelopes update the DOM, stale notification dropped, hostile string inert,
// Apply path uses returned data. Exits 0 on PASS, 1 on FAIL, 77 on SKIP
// (no browser binary found).
//
// Usage: node r10_host_harness.mjs <view-html-path> <view-name>
import { createRequire } from "module";
import { execSync } from "child_process";
import fs from "fs";
import path from "path";
import os from "os";

const VIEW_PATH = process.argv[2];
const VIEW = process.argv[3];
if (!VIEW_PATH || !VIEW) { console.error("usage: r10_host_harness.mjs <html> <view>"); process.exit(2); }

let pw;
try {
  const req = createRequire(import.meta.url);
  pw = req("playwright-core");
} catch (e) {
  // Fall back to global npm root locations.
  const roots = [];
  try { roots.push(execSync("npm root -g", { encoding: "utf8" }).trim()); } catch {}
  roots.push("/home/linuxbrew/.linuxbrew/lib/node_modules", "/usr/lib/node_modules", "/usr/local/lib/node_modules");
  let loaded = null;
  for (const r of roots) {
    try {
      const req2 = createRequire(r + "/_probe.js");
      loaded = req2(r + "/playwright-core");
      break;
    } catch {}
  }
  if (!loaded) { console.error("SKIP: playwright-core not found"); process.exit(77); }
  pw = loaded;
}
const { chromium } = pw;

function findChrome() {
  if (process.env.CHROME_PATH && fs.existsSync(process.env.CHROME_PATH)) return process.env.CHROME_PATH;
  const cands = [];
  const home = os.homedir();
  for (const d of ["chromium-1255", "chromium-1243", "chromium-1234"]) {
    cands.push(`${home}/.cache/ms-playwright/${d}/chrome-linux64/chrome`);
    cands.push(`${home}/.cache/ms-playwright/${d}/chrome-linux/chrome`);
  }
  for (const d of ["chromium_headless_shell-1255", "chromium_headless_shell-1243", "chromium_headless_shell-1234"]) {
    cands.push(`${home}/.cache/ms-playwright/${d}/chrome-headless-shell-linux64/chrome-headless-shell`);
  }
  cands.push(`${home}/.cache/puppeteer/chrome/headless_shell`);
  for (const p of ["/usr/bin/chromium", "/usr/bin/google-chrome", "/usr/bin/chromium-browser"]) cands.push(p);
  for (const c of cands) { try { if (fs.existsSync(c)) return c; } catch {} }
  return null;
}

// Distinct envelopes per view. A uses ALPHA values, B uses BETA values plus a
// hostile string that must render inert (as text, never as markup).
function envelopes(view) {
  const hostile = "<script>alert(1)</script><img src=x onerror=alert(2)>";
  switch (view) {
    case "node-dashboard":
      return {
        a: { status: "Complete", coverage: "harness-a", data: { items: [{ id: "aa001122-0000-4000-8000-000000000001", name: "HARNESS-ALPHA", nodeTypeName: "sensor", radio: "915,250,11", iatas: [{ iata: "AAA" }], knownNeighborCount: 3, lastSeen: "2026-11-20 14:02:11" }] } },
        b: { status: "Complete", coverage: "harness-b", data: { items: [{ id: "bb001122-0000-4000-8000-000000000002", name: "HARNESS-BETA " + hostile, nodeTypeName: "repeater", radio: "915,250,11", iatas: [{ iata: "BBB" }], knownNeighborCount: 7, lastSeen: "2026-11-20 13:58:02" }] } },
        c: { status: "Complete", coverage: "harness-c", data: { items: [{ id: "cc001122-0000-4000-8000-000000000003", name: "HARNESS-APPLY", nodeTypeName: "sensor", radio: "915,250,11", iatas: [{ iata: "CCC" }], knownNeighborCount: 1, lastSeen: "2026-11-20 12:00:00" }] } },
        expectA: "HARNESS-ALPHA", expectB: "HARNESS-BETA", expectC: "HARNESS-APPLY",
      };
    case "telemetry-explorer":
      return {
        a: { status: "Complete", coverage: "harness-a", data: { points: [{ bucket: "2026-11-20 14:00", batteryMv: 4100, tempC: 21.5, snr: 9.25, count: 42 }] } },
        b: { status: "Complete", coverage: "harness-b", data: { points: [{ bucket: "2026-11-20 13:00", batteryMv: 3900, tempC: 19.0, snr: 4.1, count: 7 }, { bucket: hostile, batteryMv: null, tempC: null, snr: null, count: null }] } },
        c: { status: "Complete", coverage: "harness-c", data: { points: [{ bucket: "2026-11-20 12:00", batteryMv: 4000, tempC: 20.0, snr: 5.0, count: 9 }] } },
        expectA: "4100", expectB: "3900", expectC: "4000",
      };
    case "network-topology":
      return {
        a: { status: "Complete", coverage: "harness-a", data: { items: [{ id: "AAA", nodes: 11, adverts: 111, top: "HARNESS-ALPHA" }] } },
        b: { status: "Complete", coverage: "harness-b", data: { items: [{ id: "BBB", nodes: 22, adverts: 222, top: "HARNESS-BETA " + hostile }] } },
        c: { status: "Complete", coverage: "harness-c", data: { items: [{ id: "CCC", nodes: 33, adverts: 333, top: "HARNESS-APPLY" }] } },
        expectA: "HARNESS-ALPHA", expectB: "HARNESS-BETA", expectC: "HARNESS-APPLY",
      };
    case "route-inspector":
      return {
        a: { status: "Complete", coverage: "harness-a", data: { items: [{ id: "aabbccdd", iata: "AAA", hops: 2, retained: "2026-11-20 14:00" }] } },
        b: { status: "Complete", coverage: "harness-b", data: { items: [{ id: "eeff0011", iata: "BBB", hops: 3, retained: hostile }] } },
        c: { status: "Complete", coverage: "harness-c", data: { items: [{ id: "ccdd3344", iata: "CCC", hops: 1, retained: "2026-11-20 12:00" }] } },
        expectA: "AAA", expectB: "BBB", expectC: "CCC",
      };
    case "polling-overview":
      return {
        a: { status: "Complete", coverage: "harness-a", data: { items: [{ id: "aa001122-0000-4000-8000-000000000001", "node.polling": { assigned: true, poller: "alpha-poller" }, "node.poller": { claim: "HARNESS-ALPHA", targets: ["t1"], slots: { s: 1 } } }] } },
        b: { status: "Complete", coverage: "harness-b", data: { items: [{ id: "bb001122-0000-4000-8000-000000000002", "node.polling": { assigned: true, poller: "beta-poller" }, "node.poller": { claim: "HARNESS-BETA", targets: [hostile], slots: { s: 2 } } }] } },
        c: { status: "Complete", coverage: "harness-c", data: { items: [{ id: "cc001122-0000-4000-8000-000000000003", "node.polling": { assigned: true, poller: "apply-poller" }, "node.poller": { claim: "HARNESS-APPLY", targets: ["t3"], slots: { s: 3 } } }] } },
        expectA: "HARNESS-ALPHA", expectB: "HARNESS-BETA", expectC: "HARNESS-APPLY",
      };
    default:
      console.error("unknown view " + view);
      process.exit(2);
  }
}

const E = envelopes(VIEW);
const exe = findChrome();
if (!exe) { console.error("SKIP: no chrome binary"); process.exit(77); }

const viewHtml = fs.readFileSync(VIEW_PATH, "utf8");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "r10-"));
fs.writeFileSync(path.join(tmp, "view.html"), viewHtml);

// Host page: iframes view.html, answers ui/initialize + tools/call, sends
// scripted tool-result notifications (A, B, stale-A, then C on Apply call).
const hostHtml = `<!doctype html><html><body>
<iframe id="v" src="view.html"></iframe>
<div id="log"></div>
<script>
"use strict";
var frame = document.getElementById("v");
var E = ${JSON.stringify(E).replace(/</g, "\\u003c")};
var toolsCallSeen = 0;
function send(msg){ frame.contentWindow.postMessage(msg, "*"); }
window.addEventListener("message", function(ev){
  if(ev.source !== frame.contentWindow) return;
  var m = ev.data;
  if(!m || typeof m !== "object" || m.jsonrpc !== "2.0") return;
  if(m.method === "ui/initialize" && m.id !== undefined){
    frame.contentWindow.postMessage({jsonrpc:"2.0", id:m.id, result:{protocolVersion:"2026-01-26", hostCapabilities:{}, hostInfo:{name:"r10-harness", version:"1"}, hostContext:{theme:"dark"}}}, "*");
    // Scripted notifications: A(id 10), B(id 11), stale A(id 5, dropped).
    setTimeout(function(){ send({jsonrpc:"2.0", method:"ui/notifications/tool-result", params:{toolCallId:10, result:{structuredContent:E.a}}}); }, 150);
    setTimeout(function(){ send({jsonrpc:"2.0", method:"ui/notifications/tool-result", params:{toolCallId:11, result:{structuredContent:E.b}}}); }, 450);
    setTimeout(function(){ send({jsonrpc:"2.0", method:"ui/notifications/tool-result", params:{toolCallId:5, result:{structuredContent:E.a}}}); }, 750);
  } else if(m.method === "tools/call" && m.id !== undefined){
    toolsCallSeen++;
    frame.contentWindow.postMessage({jsonrpc:"2.0", id:m.id, result:{structuredContent:E.c}}, "*");
  }
});
window.__toolsCallSeen = function(){ return toolsCallSeen; };
</script></body></html>`;
fs.writeFileSync(path.join(tmp, "host.html"), hostHtml);

const browser = await chromium.launch({ executablePath: exe, args: ["--allow-file-access-from-files", "--no-sandbox"] });
const page = await browser.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
await page.goto("file://" + path.join(tmp, "host.html"));

// Wait for envelope B to render (HARNESS-BETA / 3900 / BBB).
await page.waitForFunction(
  (exp) => {
    const f = document.getElementById("v");
    if (!f || !f.contentDocument) return false;
    const t = f.contentDocument.body ? f.contentDocument.body.innerText : "";
    return t.includes(exp);
  },
  E.expectB,
  { timeout: 15000 }
);
// Stale A must NOT overwrite B: after the stale window the DOM still shows B.
await page.waitForTimeout(900);
const afterStale = await page.evaluate(() => {
  const f = document.getElementById("v");
  const doc = f.contentDocument;
  const t = doc.body.innerText;
  const feed = doc.getElementById("liveLabel") ? doc.getElementById("liveLabel").textContent : "";
  const rows = doc.getElementById("rows") ? doc.getElementById("rows").children.length : -1;
  const scripts = doc.getElementsByTagName("script").length;
  return { text: t, feed, rows, scripts, hostileScripts: doc.querySelectorAll("script").length };
});
function fail(msg) { console.error("FAIL[" + VIEW + "]: " + msg); console.error(JSON.stringify(afterStale).slice(0, 2000)); process.exit(1); }
if (!afterStale.text.includes(E.expectB)) fail("stale overwrote B (missing " + E.expectB + ")");
if (afterStale.text.includes(E.expectA) && VIEW !== "telemetry-explorer" && VIEW !== "route-inspector") fail("stale A resurrected after B");
// Hostile string must be inert text: no new script elements, no <img> created.
const hostileDom = await page.evaluate(() => {
  const f = document.getElementById("v");
  const doc = f.contentDocument;
  return { imgs: doc.getElementsByTagName("img").length, scripts: doc.getElementsByTagName("script").length };
});
// view bundles contain exactly 1 script tag; hostile must not add any.
if (hostileDom.scripts !== 1) fail("hostile markup executed (scripts=" + hostileDom.scripts + ")");
if (hostileDom.imgs !== 0) fail("hostile markup executed (imgs=" + hostileDom.imgs + ")");
// Feed badge must be honest HOST (or HOST · PARTIAL), never LIVE-on-load.
if (!/HOST/.test(afterStale.feed)) fail("feed badge not HOST after host data: " + JSON.stringify(afterStale.feed));
if (afterStale.rows < 1) fail("no rows rendered after host data");

// Apply path: click Apply (or fill q first where required) and expect envelope C.
await page.evaluate((view) => {
  const f = document.getElementById("v");
  const doc = f.contentDocument;
  const q = doc.getElementById("q");
  if (q) {
    if (view === "network-topology") q.value = "CCC";
    else if (view === "route-inspector") q.value = "CCC";
    else if (view === "telemetry-explorer" || view === "polling-overview") q.value = "cc001122-0000-4000-8000-000000000003";
    else q.value = "HARNESS-APPLY";
  }
  doc.getElementById("apply").click();
}, VIEW);
await page.waitForFunction(
  (exp) => {
    const f = document.getElementById("v");
    if (!f || !f.contentDocument) return false;
    return (f.contentDocument.body.innerText || "").includes(exp);
  },
  E.expectC,
  { timeout: 15000 }
);
const seen = await page.evaluate(() => window.__toolsCallSeen());
if (VIEW === "node-dashboard" && !(seen >= 1)) fail("Apply did not issue tools/call");
if (errors.length) fail("console/page errors: " + errors.slice(0, 3).join(" | "));
await browser.close();
console.log("PASS[" + VIEW + "]");
process.exit(0);
