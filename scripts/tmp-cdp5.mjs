const list = await (await fetch("http://127.0.0.1:9222/json/list")).json();
const ws = new WebSocket(list[0].webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
let id = 1;
function call(method, params) { const my = id++; return new Promise((resolve) => { const h = (e) => { const m = JSON.parse(e.data); if (m.id === my) { ws.removeEventListener("message", h); resolve(m); } }; ws.addEventListener("message", h); ws.send(JSON.stringify({ id: my, method, params })); }); }
async function ev(expr) { const r = await call("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true }); return r.result?.result?.value ?? r.result?.exceptionDetails; }
await ev("document.querySelector('#connectBtn').click()");
await new Promise(r => setTimeout(r, 4000));
console.log(await ev("fetch('/api/status').then(r=>r.json()).then(p=>JSON.stringify({connected:p.data.connected,core:p.data.core,lastError:p.data.lastError,logs:p.data.logs.slice(-3)}))"));
ws.close();
