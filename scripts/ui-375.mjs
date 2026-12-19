// Two-player 375px UI check via headless Chrome (CDP, Node 22+, no npm deps).
// Plays a full game in two tabs, prints layout audits (sideways scroll, controls
// under 56px, body font, status text, board order) and console errors, and
// saves screenshots.
// Usage: start Chrome headless on port 9333 (PLAYBOOK "Verifying without the
// Chrome extension"), start the server, then:
//   node scripts/ui-375.mjs [url] [screenshot-dir]
// Note: daisyUI's button-pop animation can make a fresh button read 53px.
import fs from 'node:fs';
const URL = process.argv[2] || 'http://localhost:3000/';
const OUT = process.argv[3] || '.';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function tab(name) {
	const t = await (await fetch('http://127.0.0.1:9333/json/new?about:blank', { method: 'PUT' })).json();
	const ws = new WebSocket(t.webSocketDebuggerUrl);
	await new Promise((r) => (ws.onopen = r));
	let id = 0;
	const pending = new Map();
	const errors = [];
	ws.onmessage = (m) => {
		const d = JSON.parse(m.data);
		if (d.id && pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); }
		if (d.method === 'Runtime.exceptionThrown') errors.push(d.params.exceptionDetails.exception?.description);
		if (d.method === 'Runtime.consoleAPICalled' && d.params.type === 'error') errors.push(JSON.stringify(d.params.args.map((a) => a.value)));
	};
	const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
	await send('Runtime.enable');
	await send('Page.enable');
	await send('Emulation.setDeviceMetricsOverride', { width: 375, height: 812, deviceScaleFactor: 2, mobile: true });
	await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
	const ev = async (expr) => (await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true })).result?.result?.value;
	const shot = async (file) => {
		const r = await send('Page.captureScreenshot', { captureBeyondViewport: true });
		fs.writeFileSync(`${OUT}/${file}`, Buffer.from(r.result.data, 'base64'));
	};
	return { name, send, ev, shot, errors };
}

const audit = `(() => {
  const small = [...document.querySelectorAll('button, input')]
    .filter(e => e.offsetParent && !e.closest('.grid-cols-10'))
    .map(e => { const r = e.getBoundingClientRect(); return {t:(e.innerText||e.placeholder||'').trim().slice(0,20), h:Math.round(r.height), w:Math.round(r.width), right:Math.round(r.right)}; })
    .filter(x => x.h < 56 || x.right > innerWidth);
  const cell = document.querySelector('.grid-cols-10 button')?.getBoundingClientRect();
  return { scrollW: document.documentElement.scrollWidth, innerW: innerWidth,
    bodyFont: getComputedStyle(document.querySelector('main')).fontSize,
    status: document.querySelector('h2')?.innerText, small, cell: cell && Math.round(cell.width),
    boardOrder: [...document.querySelectorAll('h3')].map(h => h.innerText + '@' + Math.round(h.getBoundingClientRect().top)) };
})()`;

const click = (text) => `(() => { const b=[...document.querySelectorAll('button')].find(b=>b.innerText.trim()===${JSON.stringify(text)}); if(!b) return 'missing '+${JSON.stringify(text)}; b.click(); return 'ok'; })()`;

const A = await tab('A'), B = await tab('B');
for (const p of [A, B]) { await p.send('Page.navigate', { url: URL }); }
await sleep(1500);
console.log('A lobby', JSON.stringify(await A.ev(audit)));
await A.shot('01-lobby.png');
console.log(await A.ev(click('Create Room')));
await sleep(800);
const code = await A.ev(`document.querySelector('.tracking-widest.bg-secondary')?.innerText.trim()`);
console.log('code', code);
console.log('A in room', JSON.stringify(await A.ev(audit)));
await A.shot('02-room.png');
await B.ev(`(() => { const i=document.querySelector('input'); i.value=${JSON.stringify(code)}; i.dispatchEvent(new Event('input',{bubbles:true})); })()`);
console.log(await B.ev(click('Join Room')));
await sleep(1500);
console.log('A playing', JSON.stringify(await A.ev(audit)));
console.log('B playing', JSON.stringify(await B.ev(audit)));
await A.shot('03-A-playing.png');
await B.shot('03-B-playing.png');

// Fire: whoever's turn it is taps the opponent board until game over (cap shots).
const fire = (p) => p.ev(`(() => {
  const boards=[...document.querySelectorAll('.grid-cols-10.gap-0\\\\.5')];
  // opponent board is the one under the "Opponent's Board" heading
  const h=[...document.querySelectorAll('h3')].find(h=>h.innerText.startsWith('Opponent'));
  const grid=h.parentElement.querySelector('.grid-cols-10.gap-0\\\\.5');
  const cells=[...grid.querySelectorAll('button')].filter(b=>b.classList.contains('bg-primary'));
  if(!cells.length) return 'none';
  cells[Math.floor(Math.random()*cells.length)].click(); return 'fired';
})()`);
let shots = 0;
for (; shots < 400; shots++) {
	const aTurn = (await A.ev(`document.querySelector('h2').innerText`)).startsWith('Your turn');
	const bTurn = (await B.ev(`document.querySelector('h2').innerText`)).startsWith('Your turn');
	if (!aTurn && !bTurn) {
		const over = await A.ev(`document.body.innerText.includes('Game Over')`);
		if (over) break;
		await sleep(100); continue;
	}
	await fire(aTurn ? A : B);
	await sleep(60);
	if (shots === 6) { await A.shot('04-A-midgame.png'); console.log('A mid', JSON.stringify(await A.ev(audit))); }
}
await sleep(500);
console.log('shots', shots);
console.log('A end', JSON.stringify(await A.ev(audit)));
console.log('B end', JSON.stringify(await B.ev(audit)));
await A.shot('05-A-end.png');
await B.shot('05-B-end.png');
// Leave must be reachable mid/after game
console.log('leave', await A.ev(click('Leave')));
await sleep(500);
console.log('A after leave', JSON.stringify(await A.ev(audit)));
console.log('errors A', A.errors, 'B', B.errors);
process.exit(0);
